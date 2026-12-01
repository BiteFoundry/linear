//! End-to-end mock GraphQL, SQLite FTS5, sync, demo, and daemon integration tests for Wave L-1.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use bitefoundry_auth::{ExternalTokenBroker, ExternalTokenConfig, MemoryTokenStore, TokenStore};
use linear_cli::{
    auth::{LinearAuthManager, LinearCredentials},
    config::AppConfig,
    daemon::{self, DaemonPaths},
    demo,
    linear::LinearClient,
    models::{CodedError, CreateIssueInput, IssueFilter, UpdateIssueInput, WorkflowStateType},
    storage::Storage,
    sync::{
        bootstrap_workspace, delta_sync_issues, SyncCommand, SyncEvent,
        ISSUES_UPDATED_AT_CURSOR_KEY,
    },
};
use serde_json::{json, Value};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

#[derive(Debug, Clone)]
struct RecordedRequest {
    auth_header: Option<String>,
    body: Value,
    raw_body: String,
}

#[derive(Debug, Clone)]
struct MockResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Value,
}

impl MockResponse {
    fn ok(body: Value) -> Self {
        Self {
            status: 200,
            headers: vec![
                ("X-RateLimit-Requests-Limit".into(), "2500".into()),
                ("X-RateLimit-Requests-Remaining".into(), "2491".into()),
                ("X-RateLimit-Requests-Reset".into(), "1764510000000".into()),
                ("X-RateLimit-Complexity-Limit".into(), "250000".into()),
                ("X-RateLimit-Complexity-Remaining".into(), "248900".into()),
            ],
            body,
        }
    }
}

type MockHandler = Arc<dyn Fn(&RecordedRequest) -> MockResponse + Send + Sync>;

struct MockGraphQlServer {
    endpoint: String,
    recorded: Arc<Mutex<Vec<RecordedRequest>>>,
    handle: tokio::task::JoinHandle<()>,
}

impl MockGraphQlServer {
    async fn start(handler: MockHandler) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock server");
        let addr = listener.local_addr().expect("local_addr");
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let recorded_clone = Arc::clone(&recorded);

        let handle = tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else {
                    break;
                };
                let handler = Arc::clone(&handler);
                let recorded = Arc::clone(&recorded_clone);
                tokio::spawn(async move {
                    let _ = handle_http_conn(socket, handler, recorded).await;
                });
            }
        });

        Self {
            endpoint: format!("http://{addr}/graphql"),
            recorded,
            handle,
        }
    }

    fn requests(&self) -> Vec<RecordedRequest> {
        self.recorded.lock().expect("lock recorded").clone()
    }
}

impl Drop for MockGraphQlServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

async fn handle_http_conn(
    mut socket: TcpStream,
    handler: MockHandler,
    recorded: Arc<Mutex<Vec<RecordedRequest>>>,
) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(4096);
    let mut header_end = None;
    let mut chunk = [0u8; 2048];

    while header_end.is_none() {
        let n = socket.read(&mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        header_end = buf.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4);
    }

    let header_end = header_end.expect("header_end");
    let header_text = String::from_utf8_lossy(&buf[..header_end]);
    let mut headers: HashMap<String, String> = HashMap::new();
    for line in header_text.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let content_len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);

    while buf.len() < header_end + content_len {
        let n = socket.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }

    let body_bytes = &buf[header_end..(header_end + content_len).min(buf.len())];
    let body_json: Value = serde_json::from_slice(body_bytes).unwrap_or(Value::Null);
    let req = RecordedRequest {
        auth_header: headers.get("authorization").cloned(),
        body: body_json,
        raw_body: String::from_utf8_lossy(body_bytes).into_owned(),
    };
    recorded.lock().expect("lock recorded").push(req.clone());

    let resp = handler(&req);
    let payload = serde_json::to_vec(&resp.body).expect("serialize mock response");
    let status_text = match resp.status {
        200 => "200 OK",
        400 => "400 Bad Request",
        401 => "401 Unauthorized",
        403 => "403 Forbidden",
        429 => "429 Too Many Requests",
        _ => "500 Internal Server Error",
    };

    let mut raw = format!(
        "HTTP/1.1 {status_text}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        payload.len()
    );
    for (k, v) in &resp.headers {
        raw.push_str(&format!("{k}: {v}\r\n"));
    }
    raw.push_str("\r\n");

    socket.write_all(raw.as_bytes()).await?;
    socket.write_all(&payload).await?;
    socket.shutdown().await?;
    Ok(())
}

fn client_with_credentials(endpoint: &str, creds: LinearCredentials) -> LinearClient {
    let store = Arc::new(MemoryTokenStore::with_value(creds));
    let broker = ExternalTokenBroker::new(ExternalTokenConfig::from_prefix("LINEAR_E2E_UNUSED"));
    let auth = LinearAuthManager::with_store(store, broker, false);
    LinearClient::with_endpoint(&AppConfig::default(), auth, endpoint).expect("build client")
}

fn wire_issue_json(id: &str, identifier: &str, title: &str, updated_at: &str) -> Value {
    json!({
        "id": id,
        "identifier": identifier,
        "title": title,
        "description": format!("Detailed markdown for {identifier}"),
        "priority": 2,
        "estimate": 3.0,
        "url": format!("https://linear.app/acme/issue/{identifier}"),
        "archivedAt": null,
        "createdAt": "2026-11-20T10:00:00Z",
        "updatedAt": updated_at,
        "state": { "id": "st-prog", "name": "In Progress", "type": "started" },
        "team": { "id": "team-eng", "key": "ENG" },
        "assignee": { "id": "usr-1", "name": "Alex Kim", "displayName": "Alex Kim" },
        "cycle": { "id": "cyc-14", "number": 14, "name": "Cycle 14" },
        "project": { "id": "proj-1", "name": "Offline Sync" },
        "parent": null,
        "labels": { "nodes": [{ "id": "lbl-1", "name": "perf" }] }
    })
}

#[tokio::test]
async fn auth_headers_personal_api_key_raw_vs_oauth_bearer_and_rate_limits() {
    let server = MockGraphQlServer::start(Arc::new(|_req| {
        MockResponse::ok(json!({
            "data": {
                "viewer": {
                    "id": "usr-1",
                    "name": "Alex Kim",
                    "displayName": "Alex Kim",
                    "email": "alex@bitefoundry.dev",
                    "admin": true,
                    "active": true
                },
                "organization": {
                    "id": "org-1",
                    "name": "BiteFoundry",
                    "urlKey": "bitefoundry"
                }
            }
        }))
    }))
    .await;

    // 1. Personal API key MUST send raw `lin_api_...` with NO `Bearer ` prefix.
    let api_key_client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("lin_api_test_raw_key_999"),
    );
    let ctx = api_key_client
        .viewer_and_org()
        .await
        .expect("viewer_and_org");
    assert_eq!(ctx.viewer.display_name, "Alex Kim");
    assert_eq!(ctx.organization.url_key, "bitefoundry");

    let snap = api_key_client.rate_limit_snapshot();
    assert_eq!(snap.requests_limit, Some(2500));
    assert_eq!(snap.requests_remaining, Some(2491));
    assert_eq!(snap.requests_reset_ms, Some(1764510000000));
    assert_eq!(snap.complexity_limit, Some(250000));
    assert_eq!(snap.complexity_remaining, Some(248900));

    // 2. OAuth token MUST send `Bearer <token>`.
    let oauth_client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::oauth_bearer("oauth_tok_abc123", None, None),
    );
    let _ = oauth_client.viewer_and_org().await.expect("oauth viewer");

    let reqs = server.requests();
    assert_eq!(reqs.len(), 2);
    assert_eq!(
        reqs[0].auth_header.as_deref(),
        Some("lin_api_test_raw_key_999")
    );
    assert_eq!(
        reqs[1].auth_header.as_deref(),
        Some("Bearer oauth_tok_abc123")
    );
}

#[tokio::test]
async fn http_401_and_429_map_to_canonical_errors_and_trigger_backoff() {
    let server = MockGraphQlServer::start(Arc::new(|req| {
        let auth = req.auth_header.as_deref().unwrap_or("");
        if auth == "lin_api_unauthorized" {
            return MockResponse {
                status: 401,
                headers: vec![],
                body: json!({ "error": "Unauthorized" }),
            };
        }
        MockResponse {
            status: 429,
            headers: vec![("Retry-After".into(), "42".into())],
            body: json!({ "error": "Rate limit exceeded" }),
        }
    }))
    .await;

    let unauth_client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("lin_api_unauthorized"),
    );
    let err401 = unauth_client
        .viewer_and_org()
        .await
        .expect_err("expected 401");
    let coded401 = err401.downcast_ref::<CodedError>().expect("CodedError");
    assert_eq!(coded401.code(), "not_authenticated");
    assert_eq!(coded401.http_status(), Some(401));

    let rl_client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("lin_api_rate_limited"),
    );
    assert!(!rl_client.is_backed_off());
    let err429 = rl_client.viewer_and_org().await.expect_err("expected 429");
    let coded429 = err429.downcast_ref::<CodedError>().expect("CodedError");
    assert_eq!(coded429.code(), "rate_limited");
    assert_eq!(coded429.http_status(), Some(429));
    assert_eq!(coded429.retry_after_secs(), Some(42));
    assert!(rl_client.is_backed_off());
    assert_eq!(rl_client.consecutive_backoff_failures(), 1);
}

#[tokio::test]
async fn bootstrap_and_incremental_relay_delta_sync_into_storage() {
    let server = MockGraphQlServer::start(Arc::new(|req| {
        let query = req.body["query"].as_str().unwrap_or("");
        if query.contains("WorkspaceMetadata") {
            return MockResponse::ok(json!({
                "data": {
                    "teams": { "nodes": [{ "id": "team-eng", "key": "ENG", "name": "Engineering", "description": null, "color": "#5E6AD2" }] },
                    "workflowStates": { "nodes": [{ "id": "st-prog", "name": "In Progress", "type": "started", "color": "#F2C94C", "position": 1.0, "team": { "id": "team-eng" } }] },
                    "cycles": { "nodes": [{ "id": "cyc-14", "number": 14, "name": "Cycle 14", "startsAt": "2026-11-23T00:00:00Z", "endsAt": "2026-12-07T00:00:00Z", "progress": 0.6, "isActive": true, "team": { "id": "team-eng" } }] },
                    "projects": { "nodes": [{ "id": "proj-1", "name": "Offline Sync", "state": "started", "progress": 0.5, "targetDate": "2026-12-15", "description": "Sync engine", "lead": { "name": "Alex", "displayName": "Alex Kim" } }] },
                    "issueLabels": { "nodes": [{ "id": "lbl-1", "name": "perf", "color": "#F2C94C", "team": { "id": "team-eng" } }] },
                    "users": { "nodes": [{ "id": "usr-1", "name": "Alex Kim", "displayName": "Alex Kim", "email": "alex@bitefoundry.dev", "active": true }] }
                }
            }));
        }

        let updated_after = req.body["variables"]["updatedAfter"].as_str();
        let after = req.body["variables"]["after"].as_str();

        if let Some(ts) = updated_after {
            assert_eq!(ts, "2026-11-30T10:05:00Z");
            return MockResponse::ok(json!({
                "data": {
                    "issues": {
                        "nodes": [
                            wire_issue_json("iss-3", "ENG-3", "Delta synced issue", "2026-11-30T11:00:00Z")
                        ],
                        "pageInfo": { "hasNextPage": false, "endCursor": null }
                    }
                }
            }));
        }

        if after.is_none() {
            MockResponse::ok(json!({
                "data": {
                    "issues": {
                        "nodes": [
                            wire_issue_json("iss-1", "ENG-1", "First paged issue", "2026-11-30T10:00:00Z")
                        ],
                        "pageInfo": { "hasNextPage": true, "endCursor": "cursor-page-2" }
                    }
                }
            }))
        } else {
            assert_eq!(after, Some("cursor-page-2"));
            MockResponse::ok(json!({
                "data": {
                    "issues": {
                        "nodes": [
                            wire_issue_json("iss-2", "ENG-2", "Second paged issue", "2026-11-30T10:05:00Z")
                        ],
                        "pageInfo": { "hasNextPage": false, "endCursor": null }
                    }
                }
            }))
        }
    }))
    .await;

    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("lin_api_sync_test"),
    );
    let storage = Storage::open_in_memory().expect("in-memory storage");

    let meta = bootstrap_workspace(&client, &storage)
        .await
        .expect("bootstrap");
    assert_eq!(meta.teams.len(), 1);
    assert_eq!(storage.list_teams().expect("teams").len(), 1);
    assert_eq!(storage.list_cycles(None).expect("cycles").len(), 1);
    assert_eq!(storage.list_projects().expect("projects").len(), 1);

    // Initial full paginated sync (2 pages)
    let r1 = delta_sync_issues(&client, &storage)
        .await
        .expect("initial sync");
    assert_eq!(r1.pages_fetched, 2);
    assert_eq!(r1.issues_upserted, 2);
    assert_eq!(r1.new_cursor.as_deref(), Some("2026-11-30T10:05:00Z"));
    assert_eq!(
        storage
            .get_sync_cursor(ISSUES_UPDATED_AT_CURSOR_KEY)
            .expect("cursor")
            .as_deref(),
        Some("2026-11-30T10:05:00Z")
    );

    // Incremental delta sync using saved watermark
    let r2 = delta_sync_issues(&client, &storage)
        .await
        .expect("delta sync");
    assert_eq!(r2.pages_fetched, 1);
    assert_eq!(r2.issues_upserted, 1);
    assert_eq!(r2.previous_cursor.as_deref(), Some("2026-11-30T10:05:00Z"));
    assert_eq!(r2.new_cursor.as_deref(), Some("2026-11-30T11:00:00Z"));
    assert_eq!(storage.count_issues().expect("count"), 3);
}

#[tokio::test]
async fn mutations_and_issue_detail_round_trip_cleanly() {
    let server = MockGraphQlServer::start(Arc::new(|req| {
        let query = req.body["query"].as_str().unwrap_or("");
        if query.contains("CreateIssue") {
            let title = req.body["variables"]["input"]["title"]
                .as_str()
                .unwrap_or("Untitled");
            return MockResponse::ok(json!({
                "data": {
                    "issueCreate": {
                        "success": true,
                        "issue": wire_issue_json("iss-new", "ENG-42", title, "2026-11-30T12:00:00Z")
                    }
                }
            }));
        }
        if query.contains("UpdateIssue") {
            assert_eq!(req.body["variables"]["input"]["stateId"], json!("st-done"));
            assert_eq!(req.body["variables"]["input"]["cycleId"], json!("cyc-14"));
            assert_eq!(req.body["variables"]["input"]["projectId"], json!("proj-1"));
            assert_eq!(req.body["variables"]["input"]["priority"], json!(1));
            let mut updated =
                wire_issue_json("iss-new", "ENG-42", "Updated title", "2026-11-30T12:05:00Z");
            updated["priority"] = json!(1);
            updated["state"] = json!({ "id": "st-done", "name": "Done", "type": "completed" });
            return MockResponse::ok(json!({
                "data": {
                    "issueUpdate": {
                        "success": true,
                        "issue": updated
                    }
                }
            }));
        }
        if query.contains("AddComment") {
            let body = req.body["variables"]["input"]["body"]
                .as_str()
                .unwrap_or("");
            return MockResponse::ok(json!({
                "data": {
                    "commentCreate": {
                        "success": true,
                        "comment": {
                            "id": "cmt-99",
                            "body": body,
                            "createdAt": "2026-11-30T12:06:00Z",
                            "updatedAt": "2026-11-30T12:06:00Z",
                            "user": { "id": "usr-1", "name": "Alex Kim", "displayName": "Alex Kim" }
                        }
                    }
                }
            }));
        }
        if query.contains("ArchiveIssue") {
            return MockResponse::ok(json!({
                "data": { "issueArchive": { "success": true } }
            }));
        }
        // IssueDetail
        let mut detail =
            wire_issue_json("iss-new", "ENG-42", "Updated title", "2026-11-30T12:05:00Z");
        detail["comments"] = json!({
            "nodes": [{
                "id": "cmt-99",
                "body": "Looks great!",
                "createdAt": "2026-11-30T12:06:00Z",
                "updatedAt": "2026-11-30T12:06:00Z",
                "user": { "id": "usr-1", "name": "Alex Kim", "displayName": "Alex Kim" }
            }]
        });
        detail["children"] = json!({
            "nodes": [wire_issue_json("iss-sub", "ENG-43", "Child task", "2026-11-30T12:07:00Z")]
        });
        MockResponse::ok(json!({ "data": { "issue": detail } }))
    }))
    .await;

    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("lin_api_mutations_test"),
    );

    let created = client
        .create_issue(&CreateIssueInput {
            team_id: "team-eng".into(),
            title: "Ship Wave L-1".into(),
            priority: Some(2),
            ..Default::default()
        })
        .await
        .expect("create_issue");
    assert_eq!(created.identifier, "ENG-42");

    let updated = client
        .update_issue(
            &created.id,
            &UpdateIssueInput {
                title: Some("Updated title".into()),
                state_id: Some("st-done".into()),
                cycle_id: Some("cyc-14".into()),
                project_id: Some("proj-1".into()),
                priority: Some(1),
                ..Default::default()
            },
        )
        .await
        .expect("update_issue");
    assert_eq!(updated.priority, 1);
    assert_eq!(updated.state_type, WorkflowStateType::Completed);

    let comment = client
        .add_comment(&created.id, "Looks great!")
        .await
        .expect("add_comment");
    assert_eq!(comment.id, "cmt-99");
    assert_eq!(comment.body, "Looks great!");

    let detail = client.get_issue_detail("ENG-42").await.expect("detail");
    assert_eq!(detail.comments.len(), 1);
    assert_eq!(detail.sub_issues.len(), 1);
    assert_eq!(detail.sub_issues[0].identifier, "ENG-43");

    let archived = client.archive_issue(&created.id).await.expect("archive");
    assert!(archived);
}

#[test]
fn demo_fixture_and_offline_sqlite_fts5_cjk_and_identifier_search() {
    let storage = demo::load_demo_storage().expect("load demo");
    let summary = demo::demo_summary(&storage).expect("summary");

    assert_eq!(summary.teams, 2);
    assert_eq!(summary.projects, 3);
    assert_eq!(summary.issues, 20);
    assert!(storage
        .list_cycles(None)
        .expect("cycles")
        .iter()
        .any(|c| c.number == 14 && c.is_active));

    // Case-insensitive identifier lookup (`eng-12` -> `ENG-12`).
    let by_lower = storage
        .get_issue("eng-12")
        .expect("lookup")
        .expect("ENG-12 exists");
    assert_eq!(by_lower.identifier, "ENG-12");

    let search_id = storage
        .search_issues("eng-12", None, 10)
        .expect("search id");
    assert!(!search_id.is_empty());
    assert_eq!(search_id[0].issue.identifier, "ENG-12");

    // Korean/CJK compound query (2-char tokens trigger LIKE fallback cleanly).
    let ko_hits = storage
        .search_issues("결제 오류", None, 10)
        .expect("korean compound search");
    assert_eq!(ko_hits.len(), 1);
    assert_eq!(ko_hits[0].issue.identifier, "ENG-3");
    assert!(ko_hits[0].snippet.contains("결제") || ko_hits[0].snippet.contains("오류"));

    // Comment-indexed CJK compound query.
    let ko_comment_hits = storage
        .search_issues("오프라인 동기화", None, 10)
        .expect("korean comment search");
    assert_eq!(ko_comment_hits.len(), 1);
    assert_eq!(ko_comment_hits[0].issue.identifier, "ENG-3");

    // Filtered listing by team & state_type.
    let triage = storage
        .list_issues_filtered(&IssueFilter {
            state_type: Some(WorkflowStateType::Triage),
            ..Default::default()
        })
        .expect("triage list");
    assert_eq!(triage.len(), 2);

    // Sub-issues & comments loaded via get_issue_detail.
    let eng2 = storage
        .get_issue_detail("ENG-2")
        .expect("detail")
        .expect("ENG-2 exists");
    assert_eq!(eng2.comments.len(), 2);
    assert_eq!(eng2.sub_issues.len(), 2);
}

#[tokio::test]
async fn daemon_host_and_client_ipc_round_trip() {
    let server = MockGraphQlServer::start(Arc::new(|req| {
        let query = req.body["query"].as_str().unwrap_or("");
        if query.contains("WorkspaceMetadata") {
            return MockResponse::ok(json!({
                "data": {
                    "teams": { "nodes": [] },
                    "workflowStates": { "nodes": [] },
                    "cycles": { "nodes": [] },
                    "projects": { "nodes": [] },
                    "issueLabels": { "nodes": [] },
                    "users": { "nodes": [] }
                }
            }));
        }
        MockResponse::ok(json!({
            "data": {
                "issues": {
                    "nodes": [],
                    "pageInfo": { "hasNextPage": false, "endCursor": null }
                }
            }
        }))
    }))
    .await;

    let tmp = tempfile::tempdir().expect("tempdir");
    let paths = DaemonPaths::prefixed(tmp.path().to_path_buf(), "linear-test");
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("lin_api_daemon_test"),
    );
    let storage = Storage::open_in_memory().expect("mem storage");

    let host_paths = paths.clone();
    let host_task = tokio::spawn(async move {
        daemon::run_daemon_at(
            AppConfig::default(),
            host_paths,
            client,
            storage,
            Some("test-org".to_string()),
            false,
            false,
        )
        .await
    });

    // Wait briefly for the daemon IPC listener & state file to become ready.
    let mut ready = false;
    for _ in 0..40 {
        if let Ok(status) = daemon::query_daemon_status_at(&paths).await {
            if status.running {
                assert_eq!(status.scope.as_deref(), Some("test-org"));
                ready = true;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(ready, "daemon did not become ready in time");

    // Attach streaming TUI client, send DeltaSync command, and observe SyncEvent broadcast.
    let mut tui_conn = daemon::connect_tui_at(&paths, Some("test-org"))
        .await
        .expect("attach tui client");
    assert!(tui_conn.status.running);

    tui_conn.sync_ctrl.request(SyncCommand::DeltaSync);
    let mut saw_synced = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout(Duration::from_millis(500), tui_conn.events_rx.recv()).await {
            Ok(Some(SyncEvent::IssuesDeltaSynced { .. })) => {
                saw_synced = true;
                break;
            }
            Ok(Some(_)) => continue,
            _ => break,
        }
    }
    assert!(
        saw_synced,
        "expected IssuesDeltaSynced event over daemon IPC"
    );

    drop(tui_conn);
    let stopped = daemon::stop_daemon_at(&paths, &daemon::ipc_config())
        .await
        .expect("stop daemon");
    assert!(stopped);

    let host_res = tokio::time::timeout(Duration::from_secs(5), host_task)
        .await
        .expect("daemon shutdown timeout")
        .expect("daemon join");
    host_res.expect("daemon exited cleanly");
}

fn oauth_auth_with_stored(
    token_url: &str,
    creds: LinearCredentials,
) -> (LinearAuthManager, Arc<MemoryTokenStore<LinearCredentials>>) {
    let store = Arc::new(MemoryTokenStore::with_value(creds));
    let broker = ExternalTokenBroker::new(ExternalTokenConfig::from_prefix("LINEAR_E2E_UNUSED"));
    let auth =
        LinearAuthManager::with_store(store.clone(), broker, false).with_oauth_token_url(token_url);
    (auth, store)
}

#[tokio::test]
async fn expired_oauth_token_is_refreshed_rotated_and_persisted() {
    let server = MockGraphQlServer::start(Arc::new(|_req| {
        MockResponse::ok(json!({
            "access_token": "new_access",
            "token_type": "Bearer",
            "expires_in": 86399,
            "scope": "read write",
            "refresh_token": "new_refresh",
        }))
    }))
    .await;

    let now = chrono::Utc::now().timestamp();
    let mut stored = LinearCredentials::oauth_bearer(
        "old_access",
        Some("old_refresh".to_string()),
        Some(now - 10),
    )
    .with_oauth_client_id("client-abc");
    stored.viewer_email = Some("alex@acme.dev".to_string());
    let (auth, store) = oauth_auth_with_stored(&server.endpoint, stored);

    let resolved = auth.resolve_credentials().await.expect("refreshed creds");
    assert_eq!(
        resolved.credentials.authorization_header(),
        "Bearer new_access"
    );

    let saved = store.load().expect("load store").expect("saved creds");
    assert_eq!(saved.token, "new_access");
    assert_eq!(saved.refresh_token.as_deref(), Some("new_refresh"));
    assert_eq!(saved.oauth_client_id.as_deref(), Some("client-abc"));
    assert_eq!(saved.viewer_email.as_deref(), Some("alex@acme.dev"));
    assert!(saved.expires_at.is_some_and(|at| at > now + 80_000));

    // The fresh token is reused: resolving again must not hit the token endpoint.
    auth.resolve_credentials().await.expect("cached creds");
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].auth_header.is_none());
    for pair in [
        "grant_type=refresh_token",
        "client_id=client-abc",
        "refresh_token=old_refresh",
    ] {
        assert!(requests[0].raw_body.contains(pair), "missing {pair}");
    }
}

#[tokio::test]
async fn rejected_oauth_refresh_demands_sign_in_only_once_the_token_has_expired() {
    let server = MockGraphQlServer::start(Arc::new(|_req| MockResponse {
        status: 400,
        headers: Vec::new(),
        body: json!({ "error": "invalid_grant" }),
    }))
    .await;
    let now = chrono::Utc::now().timestamp();
    let oauth_creds = |expires_at| {
        LinearCredentials::oauth_bearer("old_access", Some("dead_refresh".to_string()), expires_at)
            .with_oauth_client_id("client-abc")
    };

    let (expired, _) = oauth_auth_with_stored(&server.endpoint, oauth_creds(Some(now - 10)));
    let err = expired
        .resolve_credentials()
        .await
        .expect_err("expired session must fail");
    assert_eq!(
        err.downcast_ref::<CodedError>().expect("CodedError").code(),
        "not_authenticated"
    );

    // Still valid for a minute: keep using the current token instead of failing early.
    let (expiring, _) = oauth_auth_with_stored(&server.endpoint, oauth_creds(Some(now + 60)));
    let resolved = expiring.resolve_credentials().await.expect("current creds");
    assert_eq!(
        resolved.credentials.authorization_header(),
        "Bearer old_access"
    );

    // Tokens without an expiry (external or legacy) are never refreshed.
    let (no_expiry, _) = oauth_auth_with_stored(&server.endpoint, oauth_creds(None));
    no_expiry.resolve_credentials().await.expect("stored creds");
    assert_eq!(server.requests().len(), 2);
}
