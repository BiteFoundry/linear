//! Minimal HTTP mock of the Linear GraphQL endpoint shared by the e2e test modules.

use std::{
    collections::HashMap,
    future::{ready, Future},
    sync::{Arc, Mutex},
};

use bitefoundry_auth::{ExternalTokenBroker, ExternalTokenConfig, MemoryTokenStore};
use linear_cli::{
    auth::{LinearAuthManager, LinearCredentials},
    config::AppConfig,
    linear::LinearClient,
};
use serde_json::{json, Value};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

#[derive(Debug, Clone)]
pub(crate) struct RecordedRequest {
    pub(crate) request_line: String,
    pub(crate) headers: HashMap<String, String>,
    pub(crate) auth_header: Option<String>,
    pub(crate) body: Value,
    pub(crate) raw_body: String,
}

#[derive(Debug, Clone)]
pub(crate) struct MockResponse {
    pub(crate) status: u16,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Value,
}

impl MockResponse {
    pub(crate) fn ok(body: Value) -> Self {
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

pub(crate) type MockHandler = Arc<dyn Fn(&RecordedRequest) -> MockResponse + Send + Sync>;

pub(crate) struct MockGraphQlServer {
    pub(crate) endpoint: String,
    pub(crate) recorded: Arc<Mutex<Vec<RecordedRequest>>>,
    pub(crate) handle: tokio::task::JoinHandle<()>,
}

impl MockGraphQlServer {
    pub(crate) async fn start(handler: MockHandler) -> Self {
        Self::start_async(move |request| ready(handler(&request))).await
    }

    pub(crate) async fn start_async<F, Fut>(handler: F) -> Self
    where
        F: Fn(RecordedRequest) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = MockResponse> + Send + 'static,
    {
        let handler = Arc::new(handler);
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
                    let _ = handle_http_conn(socket, handler.as_ref(), recorded).await;
                });
            }
        });

        Self {
            endpoint: format!("http://{addr}/graphql"),
            recorded,
            handle,
        }
    }

    pub(crate) fn requests(&self) -> Vec<RecordedRequest> {
        self.recorded.lock().expect("lock recorded").clone()
    }
}

impl Drop for MockGraphQlServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

async fn handle_http_conn<F, Fut>(
    mut socket: TcpStream,
    handler: &F,
    recorded: Arc<Mutex<Vec<RecordedRequest>>>,
) -> std::io::Result<()>
where
    F: Fn(RecordedRequest) -> Fut,
    Fut: Future<Output = MockResponse>,
{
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
    let request_line = header_text.lines().next().unwrap_or_default().to_owned();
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
        request_line,
        auth_header: headers.get("authorization").cloned(),
        headers,
        body: body_json,
        raw_body: String::from_utf8_lossy(body_bytes).into_owned(),
    };
    recorded.lock().expect("lock recorded").push(req.clone());

    let resp = handler(req).await;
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

/// Empty answers to every list a full sync asks for, for mock servers that only care about
/// a few of them.
pub(crate) fn empty_sync_data() -> Value {
    let empty = json!({ "nodes": [], "pageInfo": { "hasNextPage": false, "endCursor": null } });
    json!({
        "issues": empty,
        "notifications": empty,
        "documents": empty,
        "initiatives": empty,
        "customViews": empty,
        "favorites": empty
    })
}

pub(crate) fn client_with_credentials(endpoint: &str, creds: LinearCredentials) -> LinearClient {
    let store = Arc::new(MemoryTokenStore::with_value(creds));
    let broker = ExternalTokenBroker::new(ExternalTokenConfig::from_prefix("LINEAR_E2E_UNUSED"));
    let auth = LinearAuthManager::with_store(store, broker, false);
    LinearClient::with_endpoint(&AppConfig::default(), auth, endpoint).expect("build client")
}

pub(crate) fn wire_issue_json(id: &str, identifier: &str, title: &str, updated_at: &str) -> Value {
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
