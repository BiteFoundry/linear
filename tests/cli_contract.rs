//! CLI binary contract tests verifying QA #1 & #5 standards:
//! - `--json` / `-j` errors ALWAYS emit `JsonErrorEnvelope` on `stdout` + exit code `1`
//! - Canonical unauthenticated error code is `"not_authenticated"`
//! - Non-TTY / `--json` unauthenticated invocations never block or launch a browser
//! - `--demo` works completely offline across `issues list`, `issues get`, `search`, and metadata commands

use std::process::{Command, Stdio};

use serde_json::{json, Value};

fn linear_cmd(config_dir: &std::path::Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_linear"));
    cmd.env("LINEAR_DISABLE_KEYRING", "1")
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
