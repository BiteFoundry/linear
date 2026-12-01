use axum::http::{header, StatusCode};
use serde_json::{json, Value};

use super::*;

pub(super) struct TestServer {
    pub(super) base_url: String,
    pub(super) client: reqwest::Client,
    handle: tokio::task::JoinHandle<()>,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

pub(super) async fn spawn_demo_server(token: Option<&str>, policy: ServePolicy) -> TestServer {
    let service = LinearService::demo().expect("demo service");
    let state = Arc::new(ApiState {
        service,
        token: token.map(str::to_string),
    });
    let app = build_router_with(state, policy);
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("reqwest client");
    TestServer {
        base_url: format!("http://{addr}"),
        client,
        handle,
    }
}

#[test]
fn remote_bind_rejects_missing_token_and_allow_keyless() {
    for keyless in [false, true] {
        let err = resolve_serve_config("0.0.0.0", 8794, None, None, keyless, &[]).unwrap_err();
        assert!(
            err.to_string()
                .to_ascii_lowercase()
                .contains("non-loopback"),
            "unexpected error for keyless={keyless}: {err}"
        );
    }

    let (_, explicit) =
        resolve_serve_config("0.0.0.0", 8794, Some("secret-token"), None, false, &[]).unwrap();
    assert_eq!(explicit, ServeAuth::Token("secret-token".into()));

    // Loopback without token generates a 64-hex random token.
    let (_, gen1) = resolve_serve_config("127.0.0.1", 8794, None, None, false, &[]).unwrap();
    let (_, gen2) = resolve_serve_config("127.0.0.1", 8794, None, None, false, &[]).unwrap();
    assert!(gen1.is_generated());
    let tok1 = gen1.token().expect("generated token");
    assert_eq!(tok1.len(), 64);
    assert!(tok1.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_ne!(gen1.token(), gen2.token());

    // Loopback with --allow-keyless succeeds.
    let (_, keyless) = resolve_serve_config("127.0.0.1", 8794, None, None, true, &[]).unwrap();
    assert!(keyless.is_keyless());
}

#[tokio::test]
async fn health_exempt_while_api_enforces_constant_time_bearer_auth() {
    let srv = spawn_demo_server(Some("top-secret-token"), ServePolicy::default()).await;

    // /health does not require Bearer auth.
    let health = srv
        .client
        .get(format!("{}/health", srv.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(health.status(), StatusCode::OK);
    let hbody: Value = health.json().await.unwrap();
    assert_eq!(hbody["ok"], json!(true));
    assert_eq!(hbody["service"], json!("linear-cli"));
    assert_eq!(hbody["demo"], json!(true));

    let teams_url = format!("{}/api/v1/teams", srv.base_url);

    // Missing auth -> 401
    let missing = srv.client.get(&teams_url).send().await.unwrap();
    assert_eq!(missing.status(), StatusCode::UNAUTHORIZED);

    // Wrong Bearer token -> 401
    let wrong = srv
        .client
        .get(&teams_url)
        .header(header::AUTHORIZATION, "Bearer wrong-token")
        .send()
        .await
        .unwrap();
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);

    // Raw token without Bearer prefix -> 401
    let raw = srv
        .client
        .get(&teams_url)
        .header(header::AUTHORIZATION, "top-secret-token")
        .send()
        .await
        .unwrap();
    assert_eq!(raw.status(), StatusCode::UNAUTHORIZED);

    // Valid Bearer token -> 200
    let ok = srv
        .client
        .get(&teams_url)
        .header(header::AUTHORIZATION, "Bearer top-secret-token")
        .send()
        .await
        .unwrap();
    assert_eq!(ok.status(), StatusCode::OK);
    let body: Value = ok.json().await.unwrap();
    assert_eq!(body["ok"], json!(true));
    assert_eq!(body["count"], json!(2));
}

#[tokio::test]
async fn dns_rebinding_host_and_csrf_cross_site_requests_are_rejected() {
    let srv = spawn_demo_server(None, ServePolicy::default()).await;

    // Foreign Host header (DNS rebinding) -> 403
    let bad_host = srv
        .client
        .get(format!("{}/health", srv.base_url))
        .header(header::HOST, "evil.example:8794")
        .send()
        .await
        .unwrap();
    assert_eq!(bad_host.status(), StatusCode::FORBIDDEN);
    let body: Value = bad_host.json().await.unwrap();
    assert_eq!(body["error"]["code"], json!("forbidden_host"));

    // Lookalike Host header -> 403
    let lookalike = srv
        .client
        .get(format!("{}/api/v1/teams", srv.base_url))
        .header(header::HOST, "127.0.0.1.evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(lookalike.status(), StatusCode::FORBIDDEN);

    // Sec-Fetch-Site: cross-site CSRF -> 403
    let csrf = srv
        .client
        .get(format!("{}/api/v1/teams", srv.base_url))
        .header("sec-fetch-site", "cross-site")
        .send()
        .await
        .unwrap();
    assert_eq!(csrf.status(), StatusCode::FORBIDDEN);
    let csrf_body: Value = csrf.json().await.unwrap();
    assert_eq!(csrf_body["error"]["code"], json!("cross_site_forbidden"));

    // Unlisted Origin -> 403
    let bad_origin = srv
        .client
        .get(format!("{}/health", srv.base_url))
        .header(header::ORIGIN, "https://attacker.example")
        .send()
        .await
        .unwrap();
    assert_eq!(bad_origin.status(), StatusCode::FORBIDDEN);
    let origin_body: Value = bad_origin.json().await.unwrap();
    assert_eq!(origin_body["error"]["code"], json!("forbidden_origin"));

    // Explicit --allowed-host and --allow-origin work.
    let custom_srv = spawn_demo_server(
        None,
        ServePolicy {
            allowed_hosts: vec!["linear.internal".into()],
            allow_origins: vec!["https://app.example.com".into()],
            enforce_host: true,
        },
    )
    .await;
    let allowed = custom_srv
        .client
        .get(format!("{}/health", custom_srv.base_url))
        .header(header::HOST, "linear.internal:8794")
        .header(header::ORIGIN, "https://app.example.com")
        .send()
        .await
        .unwrap();
    assert_eq!(allowed.status(), StatusCode::OK);
    assert_eq!(
        allowed
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .and_then(|v| v.to_str().ok()),
        Some("https://app.example.com")
    );
}

#[tokio::test]
async fn demo_api_metadata_and_full_issues_crud_round_trip() {
    let srv = spawn_demo_server(Some("demo-tok"), ServePolicy::default()).await;
    let auth = "Bearer demo-tok";

    // Metadata read endpoints
    for (path, key) in [
        ("/api/v1/whoami", "viewer"),
        ("/api/v1/teams", "teams"),
        ("/api/v1/states?team=ENG", "states"),
        ("/api/v1/cycles?team=ENG", "cycles"),
        ("/api/v1/projects", "projects"),
        ("/api/v1/labels", "labels"),
        ("/api/v1/rate-limit", "rate_limit"),
    ] {
        let resp = srv
            .client
            .get(format!("{}{path}", srv.base_url))
            .header(header::AUTHORIZATION, auth)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "GET {path} failed");
        let body: Value = resp.json().await.unwrap();
        assert_eq!(body["ok"], json!(true));
        assert!(!body[key].is_null(), "GET {path} missing key `{key}`");
    }

    // Filtered list + FTS5 query search
    let list_resp = srv
        .client
        .get(format!(
            "{}/api/v1/issues?team=ENG&priority=1&limit=10",
            srv.base_url
        ))
        .header(header::AUTHORIZATION, auth)
        .send()
        .await
        .unwrap();
    assert_eq!(list_resp.status(), StatusCode::OK);
    let list_body: Value = list_resp.json().await.unwrap();
    assert!(list_body["count"].as_u64().unwrap() >= 2);

    let search_resp = srv
        .client
        .get(format!("{}/api/v1/issues?q=ENG-12", srv.base_url))
        .header(header::AUTHORIZATION, auth)
        .send()
        .await
        .unwrap();
    assert_eq!(search_resp.status(), StatusCode::OK);
    let search_body: Value = search_resp.json().await.unwrap();
    assert_eq!(search_body["issues"][0]["identifier"], json!("ENG-12"));

    // Create -> Get -> Patch -> Comment -> Archive -> Sync
    let create_resp = srv
        .client
        .post(format!("{}/api/v1/issues", srv.base_url))
        .header(header::AUTHORIZATION, auth)
        .json(&json!({
            "team": "ENG",
            "title": "HTTP API round-trip issue",
            "description": "Created via POST /api/v1/issues",
            "priority": 2,
            "state": "Todo",
            "labels": ["feature", "perf"]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::CREATED);
    let created: Value = create_resp.json().await.unwrap();
    let identifier = created["issue"]["identifier"].as_str().unwrap().to_string();
    assert!(identifier.starts_with("ENG-"));

    let patch_resp = srv
        .client
        .patch(format!("{}/api/v1/issues/{identifier}", srv.base_url))
        .header(header::AUTHORIZATION, auth)
        .json(&json!({
            "state": "In Progress",
            "priority": 1,
            "assignee": "Alex Kim"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(patch_resp.status(), StatusCode::OK);
    let patched: Value = patch_resp.json().await.unwrap();
    assert_eq!(patched["issue"]["state_name"], json!("In Progress"));
    assert_eq!(patched["issue"]["priority"], json!(1));
    assert_eq!(patched["issue"]["assignee_name"], json!("Alex Kim"));

    let comment_resp = srv
        .client
        .post(format!(
            "{}/api/v1/issues/{identifier}/comments",
            srv.base_url
        ))
        .header(header::AUTHORIZATION, auth)
        .json(&json!({ "body": "Shipped and verified over HTTP." }))
        .send()
        .await
        .unwrap();
    assert_eq!(comment_resp.status(), StatusCode::CREATED);

    let detail_resp = srv
        .client
        .get(format!("{}/api/v1/issues/{identifier}", srv.base_url))
        .header(header::AUTHORIZATION, auth)
        .send()
        .await
        .unwrap();
    assert_eq!(detail_resp.status(), StatusCode::OK);
    let detail: Value = detail_resp.json().await.unwrap();
    assert_eq!(detail["comments"].as_array().unwrap().len(), 1);

    let archive_resp = srv
        .client
        .post(format!(
            "{}/api/v1/issues/{identifier}/archive",
            srv.base_url
        ))
        .header(header::AUTHORIZATION, auth)
        .send()
        .await
        .unwrap();
    assert_eq!(archive_resp.status(), StatusCode::OK);
    let archived: Value = archive_resp.json().await.unwrap();
    assert_eq!(archived["archived"], json!(true));

    let sync_resp = srv
        .client
        .post(format!("{}/api/v1/sync", srv.base_url))
        .header(header::AUTHORIZATION, auth)
        .send()
        .await
        .unwrap();
    assert_eq!(sync_resp.status(), StatusCode::OK);
    let sync_body: Value = sync_resp.json().await.unwrap();
    assert_eq!(sync_body["sync"]["demo"], json!(true));
}
