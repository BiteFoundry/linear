//! CLI binary contract tests verifying QA #1 & #5 standards:
//! - `--json` / `-j` errors ALWAYS emit `JsonErrorEnvelope` on `stdout` + exit code `1`
//! - Canonical unauthenticated error code is `"not_authenticated"`
//! - Non-TTY / `--json` unauthenticated invocations never block or launch a browser
//! - `--demo` works completely offline across `issues list`, `issues get`, `search`, and metadata commands

use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

use linear_cli::{auth::LinearCredentials, config, storage::Storage};
use serde_json::{json, Value};

fn linear_cmd(config_dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_linear"));
    cmd.env("LINEAR_DISABLE_KEYRING", "1")
        .env("LINEAR_CONFIG_DIR", config_dir)
        .env_remove("LINEAR_API_KEY")
        .env_remove("LINEAR_ACCESS_TOKEN")
        .env_remove("LINEAR_TOKEN_FILE")
        .env_remove("LINEAR_TOKEN_REFRESH_CMD")
        .env_remove("LINEAR_OAUTH_CLIENT_ID")
        .arg("--config-dir")
        .arg(config_dir)
        .stdin(Stdio::null());
    cmd
}

#[test]
fn unauthenticated_json_whoami_emits_not_authenticated_on_stdout_and_exits_1() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let output = linear_cmd(tmp.path())
        .args(["whoami", "--json"])
        .output()
        .expect("run linear whoami --json");

    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    let stderr = String::from_utf8(output.stderr).expect("utf8 stderr");
    assert!(
        stderr.trim().is_empty(),
        "expected empty stderr in --json mode, got: {stderr}"
    );
    let parsed: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("stdout must be valid JSON envelope ({e}): {stdout}"));
    assert_eq!(parsed["ok"], json!(false));
    assert_eq!(parsed["error"]["code"], json!("not_authenticated"));
}

#[test]
fn non_tty_json_login_fails_fast_with_not_authenticated_without_prompting() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let output = linear_cmd(tmp.path())
        .args(["login", "-j"])
        .output()
        .expect("run linear login -j");

    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    let parsed: Value = serde_json::from_str(&stdout).expect("valid json on stdout");
    assert_eq!(parsed["ok"], json!(false));
    assert_eq!(parsed["error"]["code"], json!("not_authenticated"));
}

#[test]
fn demo_issues_list_get_search_and_archive_confirm_guard_work_offline() {
    let tmp = tempfile::tempdir().expect("tempdir");

    // 1. --demo issues list --json
    let list_out = linear_cmd(tmp.path())
        .args(["--demo", "issues", "list", "--team", "ENG", "--json"])
        .output()
        .expect("demo issues list");
    assert!(list_out.status.success());
    let list_json: Value = serde_json::from_slice(&list_out.stdout).expect("list json");
    assert_eq!(list_json["ok"], json!(true));
    assert_eq!(list_json["count"], json!(14));

    // 2. --demo issues get eng-12 -p (clean print output, case-insensitive lookup)
    let get_print = linear_cmd(tmp.path())
        .args(["--demo", "issues", "get", "eng-12", "-p"])
        .output()
        .expect("demo issues get -p");
    assert!(get_print.status.success());
    let text = String::from_utf8(get_print.stdout).expect("utf8");
    assert!(text.contains("# ENG-12"));
    assert!(text.contains("- **Team**: ENG"));

    // 3. --demo search CJK offline FTS5/LIKE fallback
    let search_out = linear_cmd(tmp.path())
        .args(["--demo", "search", "결제 오류", "-j"])
        .output()
        .expect("demo search");
    assert!(search_out.status.success());
    let search_json: Value = serde_json::from_slice(&search_out.stdout).expect("search json");
    assert_eq!(search_json["count"], json!(1));
    assert_eq!(
        search_json["hits"][0]["issue"]["identifier"],
        json!("ENG-3")
    );

    // 4. --demo issues archive without --confirm emits invalid_argument JSON on stdout + exit 1
    let no_confirm = linear_cmd(tmp.path())
        .args(["--demo", "issues", "archive", "ENG-12", "--json"])
        .output()
        .expect("demo archive without confirm");
    assert_eq!(no_confirm.status.code(), Some(1));
    let err_json: Value = serde_json::from_slice(&no_confirm.stdout).expect("error json");
    assert_eq!(err_json["ok"], json!(false));
    assert_eq!(err_json["error"]["code"], json!("invalid_argument"));

    // 5. --demo issues archive WITH --confirm succeeds
    let confirmed = linear_cmd(tmp.path())
        .args(["--demo", "issues", "archive", "ENG-12", "--confirm", "-j"])
        .output()
        .expect("demo archive with confirm");
    assert!(confirmed.status.success());
    let ok_json: Value = serde_json::from_slice(&confirmed.stdout).expect("ok json");
    assert_eq!(ok_json["ok"], json!(true));
    assert_eq!(ok_json["archived"], json!(true));
}

#[test]
fn clap_parse_error_with_json_flag_emits_json_envelope_on_stdout_and_exits_1() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let output = linear_cmd(tmp.path())
        .args(["--json", "issues", "get"])
        .output()
        .expect("run invalid cli args with --json");

    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    let parsed: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("expected JSON envelope on stdout ({e}): {stdout}"));
    assert_eq!(parsed["ok"], json!(false));
    assert_eq!(parsed["error"]["code"], json!("invalid_argument"));
}

#[test]
fn non_tty_unauthenticated_root_tui_fails_fast_with_not_authenticated() {
    let tmp = tempfile::tempdir().expect("tempdir");

    let plain = linear_cmd(tmp.path()).output().expect("run linear non-tty");
    assert_eq!(plain.status.code(), Some(1));
    let stderr = String::from_utf8(plain.stderr).expect("utf8 stderr");
    assert!(
        stderr.to_ascii_lowercase().contains("not authenticated"),
        "expected not_authenticated message on stderr, got: {stderr}"
    );

    let json_out = linear_cmd(tmp.path())
        .arg("--json")
        .output()
        .expect("run linear --json non-tty");
    assert_eq!(json_out.status.code(), Some(1));
    let stdout = String::from_utf8(json_out.stdout).expect("utf8 stdout");
    let parsed: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("expected JSON envelope on stdout ({e}): {stdout}"));
    assert_eq!(parsed["ok"], json!(false));
    assert_eq!(parsed["error"]["code"], json!("not_authenticated"));
}

#[test]
fn help_output_hides_demo_flag() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let output = linear_cmd(tmp.path())
        .arg("--help")
        .output()
        .expect("run linear --help");
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    assert!(
        !stdout.contains("--demo"),
        "--demo should be hidden from public --help output:\n{stdout}"
    );
}

#[test]
fn issues_create_help_shows_required_arguments_and_template_usage() {
    let tmp = tempfile::tempdir().unwrap();
    let output = linear_cmd(tmp.path())
        .args(["issues", "create", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains("Usage: linear issues create --team <TEAM> --title <TITLE>"),
        "{text}"
    );
    assert!(
        text.contains("linear issues create --template <TEMPLATE> [--team <TEAM>]"),
        "{text}"
    );
    assert!(text.contains("Required:"), "{text}");

    let template = linear_cmd(tmp.path())
        .args(["--demo", "issues", "create", "--template", "bug report"])
        .output()
        .unwrap();
    assert!(template.status.success());
}

#[test]
fn daemon_and_live_service_share_the_override_cache_with_workspace_credentials() {
    let tmp = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let mut creds = LinearCredentials::personal_api_key("test-credential");
    creds.org_name = Some("Example Org".into());
    creds.viewer_id = Some("viewer-123".into());
    fs::write(
        config::credentials_path_in(tmp.path()),
        serde_json::to_vec(&creds).unwrap(),
    )
    .unwrap();
    let run = |action: &str| {
        let output = tmp.path().join(format!("{action}.json"));
        let status = linear_cmd(tmp.path())
            .env("LINEAR_CONFIG_DIR", other.path())
            .env("LINEAR_DATA_DIR", other.path())
            .env("LINEAR_API_URL", "http://127.0.0.1:1/graphql")
            .args(["daemon", action, "--json"])
            .stdout(fs::File::create(&output).unwrap())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        (status, fs::read(output).unwrap())
    };
    let (started, output) = run("start");
    let (stopped, stop_output) = run("stop");
    assert!(started.success(), "{}", String::from_utf8_lossy(&output));
    assert!(stopped.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&stop_output).unwrap()["stopped"],
        true
    );
    let daemon_status: Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(daemon_status["scope"], "Example Org");
    let db = config::live_db_path(Some(tmp.path()));
    assert!(db.is_file());
    assert_eq!(fs::read_dir(other.path()).unwrap().count(), 0);
    Storage::open(db)
        .unwrap()
        .set_sync_cursor("shared", "from daemon cache")
        .unwrap();
    let service =
        linear_cli::service::LinearService::live(config::AppConfig::default(), Some(tmp.path()))
            .unwrap();
    assert_eq!(
        service
            .storage()
            .get_sync_cursor("shared")
            .unwrap()
            .as_deref(),
        Some("from daemon cache")
    );
}

#[test]
fn doctor_reports_file_credentials_and_cache_path() {
    let tmp = tempfile::tempdir().unwrap();
    let credentials_path = config::credentials_path_in(tmp.path());
    let credentials = LinearCredentials::personal_api_key("test-credential");
    fs::write(&credentials_path, serde_json::to_vec(&credentials).unwrap()).unwrap();
    let data_dir = config::resolve_data_dir(Some(tmp.path()));
    let cache_path = config::db_path_in(&data_dir, Some("workspace"));
    drop(Storage::open(&cache_path).unwrap());

    let output = linear_cmd(tmp.path())
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let payload: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["auth_source"], "CredentialsFile");
    assert_eq!(payload["credentials_path"], json!(credentials_path));
    assert_eq!(payload["cache_path"], json!(cache_path));
    assert_eq!(payload["ok"], true);
    assert_eq!(payload["db_exists"], true);
    assert_eq!(payload["db_readable"], true);
    assert_eq!(payload["db_error"], Value::Null);
    assert!(payload["db_on_network_fs"].is_boolean());
}

#[test]
fn doctor_probes_corrupt_cache_without_repairing_it() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = config::resolve_data_dir(Some(tmp.path()));
    fs::create_dir_all(&data_dir).unwrap();
    let path = config::db_path_in(&data_dir, None);
    let corrupt = [0; 4096];
    fs::write(&path, corrupt).unwrap();

    let json_output = linear_cmd(tmp.path())
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    assert!(json_output.status.success());
    let payload: Value = serde_json::from_slice(&json_output.stdout).unwrap();
    assert_eq!(payload["ok"], false);
    assert_eq!(payload["db_exists"], true);
    assert_eq!(payload["db_readable"], false);
    assert!(payload["db_error"].as_str().is_some_and(|s| !s.is_empty()));

    let text_output = linear_cmd(tmp.path()).arg("doctor").output().unwrap();
    assert!(text_output.status.success());
    let text = String::from_utf8(text_output.stdout).unwrap();
    assert!(text.contains("unreadable"), "{text}");
    assert!(text.contains("db_on_network_fs"), "{text}");
    assert_eq!(fs::read(&path).unwrap(), corrupt);
    assert_eq!(fs::read_dir(&data_dir).unwrap().count(), 1);
}

#[test]
fn doctor_warns_when_saved_credentials_cannot_be_read() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(config::credentials_path_in(tmp.path()), "not json").unwrap();
    let output = linear_cmd(tmp.path())
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let payload: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["authenticated"], false);
    let warning = payload["warnings"][0].as_str().unwrap_or_default();
    assert!(
        warning.starts_with("credentials could not be read"),
        "{payload}"
    );
}

#[test]
fn comment_body_can_be_piped_through_stdin() {
    let tmp = tempfile::tempdir().unwrap();
    let mut child = linear_cmd(tmp.path())
        .args([
            "--demo",
            "issues",
            "comment",
            "ENG-1",
            "--body-file",
            "-",
            "--json",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all("\u{feff}Notes from stdin".as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let payload: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["comment"]["body"], json!("Notes from stdin"));
}

#[test]
fn doctor_treats_missing_cache_as_healthy() {
    let tmp = tempfile::tempdir().unwrap();
    let output = linear_cmd(tmp.path())
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let payload: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["ok"], true);
    assert_eq!(payload["db_exists"], false);
    assert_eq!(payload["db_readable"], false);
    assert_eq!(payload["db_error"], Value::Null);
}

#[test]
fn storage_quarantines_corrupt_database_and_reopens_it() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("linear.db");
    let corrupt = [0; 4096];
    fs::write(&path, corrupt).unwrap();

    let storage = Storage::open(&path).unwrap();
    assert_eq!(storage.count_issues().unwrap(), 0);
    let backups: Vec<_> = fs::read_dir(tmp.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("linear.db.corrupt-")
        })
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(fs::read(&backups[0]).unwrap(), corrupt);
}

#[test]
fn storage_does_not_quarantine_a_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("linear.db");
    fs::create_dir(&path).unwrap();

    assert!(Storage::open(&path).is_err());
    assert!(path.is_dir());
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
}

#[test]
fn logout_removes_credentials_and_all_cache_files() {
    let tmp = tempfile::tempdir().unwrap();
    let credentials = config::credentials_path_in(tmp.path());
    fs::write(&credentials, "{}").unwrap();
    let data_dir = config::resolve_data_dir(Some(tmp.path()));
    let cache_path = config::db_path_in(&data_dir, None);
    drop(Storage::open(&cache_path).unwrap());
    // SQLite can remove its sidecars at close. Leave fixtures for an interrupted run.
    let sidecars = [
        data_dir.join("linear-default.db-wal"),
        data_dir.join("linear-default.db-shm"),
    ];
    for sidecar in &sidecars {
        fs::write(sidecar, []).unwrap();
    }
    let workspace_cache = config::db_path_in(&data_dir, Some("workspace"));
    drop(Storage::open(&workspace_cache).unwrap());
    let unrelated = data_dir.join("unrelated.db");
    fs::write(&unrelated, []).unwrap();
    let cache_directory = data_dir.join("linear-sample.db");
    fs::create_dir(&cache_directory).unwrap();

    let output = linear_cmd(tmp.path())
        .args(["logout", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let payload: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["logged_out"], true);
    let [wal, shm] = sidecars;
    assert_eq!(
        payload["cache_removed"],
        json!([cache_path, shm, wal, workspace_cache])
    );
    for path in [credentials, cache_path, wal, shm, workspace_cache] {
        assert!(!path.exists(), "{}", path.display());
    }
    assert!(unrelated.exists());
    assert!(cache_directory.is_dir());

    let retry = linear_cmd(tmp.path())
        .args(["logout", "--json"])
        .output()
        .unwrap();
    assert!(retry.status.success());
    let payload: Value = serde_json::from_slice(&retry.stdout).unwrap();
    assert_eq!(payload["cache_removed"], json!([]));
}

fn mcp_call(args: &[&str], name: &str) -> Value {
    let tmp = tempfile::tempdir().unwrap();
    let mut child = linear_cmd(tmp.path())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        child.stdin.take().unwrap(),
        "{}",
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": name, "arguments": {} }
        })
    )
    .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    response["result"].clone()
}

#[test]
fn mcp_issue_list_output_limit_keeps_text_and_structured_json_in_sync() {
    let result = mcp_call(
        &["mcp", "--demo", "--max-output-chars", "5000"],
        "list_issues",
    );
    assert_eq!(result["isError"], false);
    let text = result["content"][0]["text"].as_str().unwrap();
    assert!(text.chars().count() <= 5000);
    let payload: Value = serde_json::from_str(text).unwrap();
    assert_eq!(payload, result["structuredContent"]);
    let omitted = payload["truncated"]["omitted_items"].as_u64().unwrap();
    assert!(omitted > 0);
    assert_eq!(
        payload["issues"].as_array().unwrap().len() as u64 + omitted,
        20
    );
}

#[test]
fn mcp_missing_auth_preserves_the_not_authenticated_code() {
    let result = mcp_call(&["mcp"], "whoami");
    assert_eq!(result["isError"], true);
    assert_eq!(
        result["structuredContent"]["error"]["code"],
        "not_authenticated"
    );
}
