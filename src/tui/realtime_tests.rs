use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::{mpsc, oneshot},
    time::timeout,
};
use tokio_tungstenite::{
    accept_hdr_async,
    tungstenite::{
        handshake::server::{Callback, ErrorResponse, Request, Response},
        protocol::{frame::coding::CloseCode, CloseFrame},
        Message,
    },
    WebSocketStream,
};

use super::*;
use crate::{auth::LinearAuthManager, linear::LinearClient, storage::Storage, ui::state::NavItem};

const MOCK_KEY: &str = "lin_api_realtime_fixture";
const PROTOCOL: &str = "graphql-transport-ws";
const OPERATIONS: [&str; 16] = [
    "issueUpdated",
    "commentCreated",
    "notificationCreated",
    "issueArchived",
    "issueCreated",
    "issueUnarchived",
    "commentArchived",
    "commentUpdated",
    "notificationArchived",
    "notificationUpdated",
    "cycleCreated",
    "cycleUpdated",
    "projectCreated",
    "projectUpdated",
    "documentCreated",
    "documentUpdated",
];

fn client(listener: &TcpListener, cfg: &AppConfig) -> LinearClient {
    let auth = LinearAuthManager::new(cfg).with_api_key_override(Some(MOCK_KEY.into()));
    LinearClient::with_endpoint(
        cfg,
        auth,
        format!("http://{}/graphql", listener.local_addr().unwrap()),
    )
    .unwrap()
}

struct CheckHandshake;

impl Callback for CheckHandshake {
    fn on_request(
        self,
        request: &Request,
        mut response: Response,
    ) -> Result<Response, ErrorResponse> {
        assert!(request.headers()["Authorization"] == MOCK_KEY);
        assert_eq!(request.headers()["Sec-WebSocket-Protocol"], PROTOCOL);
        assert_eq!(request.uri().path(), "/graphql");
        response
            .headers_mut()
            .insert("Sec-WebSocket-Protocol", PROTOCOL.parse().unwrap());
        Ok(response)
    }
}

async fn accept(listener: &TcpListener) -> WebSocketStream<TcpStream> {
    let (tcp, _) = listener.accept().await.unwrap();
    accept_hdr_async(tcp, CheckHandshake).await.unwrap()
}

async fn send_json(ws: &mut WebSocketStream<TcpStream>, value: Value) {
    ws.send(Message::text(value.to_string())).await.unwrap();
}

async fn register(ws: &mut WebSocketStream<TcpStream>) {
    let init = ws.next().await.unwrap().unwrap().into_text().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&init).unwrap(),
        json!({
            "type": "connection_init", "payload": {}
        })
    );
    send_json(ws, json!({"type": "connection_ack"})).await;
    send_json(ws, json!({"type": "ping", "payload": {"nonce": 9}})).await;
    ws.send(Message::Ping(vec![1, 2].into())).await.unwrap();
    let mut graphql_pong = false;
    let mut websocket_pong = false;
    let mut registered = Vec::new();
    while registered.len() < OPERATIONS.len() || !graphql_pong || !websocket_pong {
        match ws.next().await.unwrap().unwrap() {
            Message::Text(text) => {
                let frame: Value = serde_json::from_str(&text).unwrap();
                if frame["type"] == "pong" {
                    assert_eq!(frame["payload"], json!({"nonce": 9}));
                    graphql_pong = true;
                } else {
                    let id = frame["id"].as_str().unwrap().to_string();
                    assert_eq!(frame["type"], "subscribe");
                    assert!(frame["payload"]["query"]
                        .as_str()
                        .unwrap()
                        .contains(&format!(" {id} {{")));
                    registered.push(id);
                }
            }
            Message::Pong(data) => {
                assert_eq!(data.as_ref(), &[1, 2]);
                websocket_pong = true;
            }
            other => panic!("Unexpected frame: {other:?}"),
        }
    }
    assert_eq!(registered, OPERATIONS);
}

fn issue(title: &str, state: &str, state_type: &str) -> Value {
    json!({
        "id": "issue-1", "identifier": "RT-1", "title": title,
        "state": {"id": state, "name": state, "type": state_type},
        "team": {"id": "team-1", "key": "RT"}, "updatedAt": "2026-12-01T02:00:00.000Z"
    })
}

async fn serve_backfill_request(tcp: TcpStream) -> String {
    let mut reader = BufReader::new(tcp);
    let mut len = 0;
    loop {
        let mut line = String::new();
        assert!(reader.read_line(&mut line).await.unwrap() > 0);
        if line == "\r\n" {
            break;
        }
        if let Some(val) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            len = val.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; len];
    reader.read_exact(&mut body).await.unwrap();
    let request: Value = serde_json::from_slice(&body).unwrap();
    let query = request["query"].as_str().unwrap();
    let (name, nodes) = if query.contains("query ListIssuesDelta") {
        (
            "issues",
            vec![issue("Backfilled issue", "Done", "completed")],
        )
    } else {
        assert!(query.contains("query Inbox"));
        (
            "notifications",
            vec![json!({"id": "backfilled", "type": "issueAssigned"})],
        )
    };
    let response = json!({"data": { (name): {"nodes": nodes, "pageInfo": {"hasNextPage": false}}}});
    let body = response.to_string();
    let tcp = reader.get_mut();
    tcp.write_all(format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    ).as_bytes()).await.unwrap();
    name.into()
}

async fn next_update(
    state: &mut TuiState,
    service: &mut Option<Arc<LinearService>>,
    term_rx: &mut UnboundedReceiver<Event>,
    async_rx: &mut UnboundedReceiver<AsyncResult>,
) {
    let deadline = compute_loop_deadline(state, false, &FramePacer::default(), Instant::now());
    assert!(deadline.is_none());
    let mut backlog = TermEventBacklog::new();
    let outcome = timeout(
        Duration::from_secs(12),
        wait_into_backlog(
            term_rx,
            async_rx,
            &mut unbounded_channel().1,
            deadline,
            &mut backlog,
        ),
    )
    .await
    .expect("WebSocket event should wake the idle TUI");
    let WaitOutcome::Async(msg) = outcome else {
        panic!("Expected background update");
    };
    assert!(matches!(&*msg, AsyncResult::Realtime(_)));
    apply_async_result(state, service, *msg);
}

fn workspace_events() -> [(&'static str, Value); 16] {
    [
        ("issueCreated", issue("Initial issue", "Todo", "unstarted")),
        ("issueUpdated", issue("Live issue", "Done", "completed")),
        (
            "commentCreated",
            json!({"id":"comment-1","body":"First","issue":{"id":"issue-1"}}),
        ),
        (
            "commentUpdated",
            json!({"id":"comment-1","body":"Edited","issue":{"id":"issue-1"},
            "reactions":[{"id":"reaction-1","emoji":"+1"}]}),
        ),
        (
            "commentArchived",
            json!({"id":"comment-1","issue":{"id":"issue-1"}}),
        ),
        (
            "notificationCreated",
            json!({"id":"notification-1","type":"issueAssigned"}),
        ),
        (
            "notificationUpdated",
            json!({"id":"notification-1","type":"issueAssigned",
            "readAt":"2026-12-01T02:00:00.000Z"}),
        ),
        ("notificationArchived", json!({"id":"notification-1"})),
        (
            "cycleCreated",
            json!({"id":"cycle-1","number":1,"name":"First"}),
        ),
        (
            "cycleUpdated",
            json!({"id":"cycle-1","number":1,"name":"Updated","isActive":true}),
        ),
        ("projectCreated", json!({"id":"project-1","name":"Project"})),
        (
            "projectUpdated",
            json!({"id":"project-1","name":"Updated project"}),
        ),
        (
            "documentCreated",
            json!({"id":"doc-1","title":"Draft","content":"Before"}),
        ),
        (
            "documentUpdated",
            json!({"id":"doc-1","title":"Draft","content":"After"}),
        ),
        (
            "issueArchived",
            json!({"id":"issue-1","identifier":"RT-1","title":"Live issue",
            "archivedAt":"2026-12-01T03:00:00.000Z"}),
        ),
        (
            "issueUnarchived",
            issue("Restored issue", "Done", "completed"),
        ),
    ]
}

fn assert_update(state: &TuiState, storage: &Storage, operation: &str) {
    match operation {
        "issueCreated" => assert_eq!(state.visible_issues()[0].title, "Initial issue"),
        "issueUpdated" => {
            assert_eq!(
                storage.get_issue("RT-1").unwrap().unwrap().title,
                "Live issue"
            );
            assert_eq!(
                state.selected_issue_detail().unwrap().issue.title,
                "Live issue"
            );
            let done = state
                .board_columns()
                .into_iter()
                .find(|col| col.title == "Done")
                .unwrap();
            assert_eq!(done.issues[0].id, "issue-1");
        }
        "commentCreated" => assert_eq!(
            state.selected_issue_detail().unwrap().comments[0].body,
            "First"
        ),
        "commentUpdated" => {
            let detail = state.selected_issue_detail().unwrap();
            assert_eq!(detail.comments[0].body, "Edited");
            assert_eq!(detail.reactions[0].emoji, "+1");
            assert_eq!(
                storage.get_comment("comment-1").unwrap().unwrap().body,
                "Edited"
            );
        }
        "commentArchived" => {
            assert!(state.selected_issue_detail().unwrap().comments.is_empty())
        }
        "notificationCreated" => {
            assert_eq!(state.count_for_nav(&NavItem::Inbox), 1);
            assert!(storage
                .get_notification("notification-1")
                .unwrap()
                .is_some());
        }
        "notificationUpdated" => assert_eq!(state.count_for_nav(&NavItem::Inbox), 0),
        "notificationArchived" => assert!(state.notifications.is_empty()),
        "cycleCreated" => assert_eq!(state.cycles[0].name.as_deref(), Some("First")),
        "cycleUpdated" => {
            assert!(state.cycles[0].is_active);
            assert_eq!(
                storage.list_cycles(None).unwrap()[0].name.as_deref(),
                Some("Updated")
            );
        }
        "projectCreated" => assert_eq!(state.projects[0].name, "Project"),
        "projectUpdated" => {
            assert_eq!(state.projects[0].name, "Updated project");
            assert_eq!(storage.list_projects().unwrap()[0].name, "Updated project");
        }
        "documentCreated" => assert_eq!(state.documents[0].content.as_deref(), Some("Before")),
        "documentUpdated" => {
            assert_eq!(state.documents[0].content.as_deref(), Some("After"));
            assert_eq!(
                storage
                    .get_document("doc-1")
                    .unwrap()
                    .unwrap()
                    .content
                    .as_deref(),
                Some("After")
            );
        }
        "issueArchived" => {
            assert!(state.visible_issues().is_empty());
            assert!(storage.get_issue("RT-1").unwrap().unwrap().archived);
        }
        "issueUnarchived" => assert_eq!(state.visible_issues()[0].title, "Restored issue"),
        _ => unreachable!(),
    }
}

#[tokio::test]
async fn subscriptions_update_idle_tui_and_backfill_on_reconnect() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cfg = AppConfig::default();
    let client = client(&listener, &cfg);
    let storage = Storage::open_in_memory().unwrap();
    storage
        .set_sync_cursor(
            crate::sync::ISSUES_UPDATED_AT_CURSOR_KEY,
            "2026-12-01T00:00:00.000Z",
        )
        .unwrap();
    let mut service = Some(Arc::new(LinearService::live_with(client, storage.clone())));
    let (frames, mut server_rx) = mpsc::unbounded_channel::<(&str, Value)>();
    let (backfilled, backfill_done) = oneshot::channel();
    let server = tokio::spawn(async move {
        let mut first = accept(&listener).await;
        register(&mut first).await;
        send_json(
            &mut first,
            json!({"type":"error","id":"unknown","payload":[{"message":"rejected"}]}),
        )
        .await;
        send_json(&mut first, json!({"type":"complete","id":"unknown"})).await;
        while let Some((operation, node)) = server_rx.recv().await {
            send_json(
                &mut first,
                json!({
                    "id":operation, "type":"next", "payload":{"data":{(operation):node}}
                }),
            )
            .await;
        }
        first.close(None).await.unwrap();
        drop(first);
        let mut second = accept(&listener).await;
        register(&mut second).await;
        let (first, _) = listener.accept().await.unwrap();
        let (second_http, _) = listener.accept().await.unwrap();
        let (x, y) = tokio::join!(
            serve_backfill_request(first),
            serve_backfill_request(second_http)
        );
        backfilled.send([x, y]).unwrap();
        second.close(None).await.unwrap();
    });

    let (_term_tx, mut term_rx) = unbounded_channel();
    let (async_tx, mut async_rx) = unbounded_channel();
    let mut state = TuiState::new_unauthenticated("default", false, true, true);
    state.load_from_storage(service.as_deref().unwrap(), None);
    state.jump_to_nav(|nav| matches!(nav, NavItem::AllIssues));
    let _subscription = start_realtime(service.as_ref(), &cfg, &async_tx).unwrap();

    for (operation, node) in workspace_events() {
        frames.send((operation, node)).unwrap();
        next_update(&mut state, &mut service, &mut term_rx, &mut async_rx).await;
        assert_update(&state, &storage, operation);
    }

    drop(frames);
    next_update(&mut state, &mut service, &mut term_rx, &mut async_rx).await;
    let mut names = backfill_done.await.unwrap();
    names.sort();
    assert_eq!(names, ["issues", "notifications"]);
    assert_eq!(state.visible_issues()[0].title, "Backfilled issue");
    assert_eq!(state.notifications[0].id, "backfilled");
    assert_eq!(state.count_for_nav(&NavItem::Inbox), 1);
    server.await.unwrap();
}

#[tokio::test]
async fn authentication_close_stops_the_subscription_loop() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cfg = AppConfig::default();
    let client = client(&listener, &cfg);
    let server = tokio::spawn(async move {
        let mut ws = accept(&listener).await;
        ws.next().await.unwrap().unwrap();
        ws.close(Some(CloseFrame {
            code: CloseCode::Library(4002),
            reason: "".into(),
        }))
        .await
        .unwrap();
    });
    let (tx, _rx) = unbounded_channel();
    let err = timeout(Duration::from_secs(5), client.subscribe(&cfg, &tx))
        .await
        .expect("Authentication rejection terminates the task")
        .unwrap_err();
    assert!(matches!(
        err.downcast_ref::<crate::models::CodedError>(),
        Some(crate::models::CodedError::NotAuthenticated { .. })
    ));
    server.await.unwrap();
}
