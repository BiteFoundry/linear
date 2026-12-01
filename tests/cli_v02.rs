//! CLI contract tests for the v0.2.0 subcommands, run offline against `--demo`:
//! `inbox`, `projects`, `documents`, `initiatives`, `views`, and the newer `issues` actions.
//! Each process gets a fresh demo workspace, so a write is checked through its own output.

use std::process::{Command, Output, Stdio};

use serde_json::{json, Value};

fn run(args: &[&str]) -> Output {
    let tmp = tempfile::tempdir().expect("tempdir");
    Command::new(env!("CARGO_BIN_EXE_linear"))
        .env("LINEAR_DISABLE_KEYRING", "1")
        .env_remove("LINEAR_API_KEY")
        .env_remove("LINEAR_ACCESS_TOKEN")
        .env_remove("LINEAR_TOKEN_FILE")
        .env_remove("LINEAR_TOKEN_REFRESH_CMD")
        .env_remove("LINEAR_OAUTH_CLIENT_ID")
        .arg("--config-dir")
        .arg(tmp.path())
        .arg("--demo")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|e| panic!("run linear {args:?}: {e}"))
}

/// Runs a command that must succeed and returns its JSON output.
fn ok_json(args: &[&str]) -> Value {
    let output = run(args);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "linear {args:?} failed: {stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let parsed: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("linear {args:?} printed invalid JSON ({e}): {stdout}"));
    assert_eq!(parsed["ok"], json!(true), "linear {args:?}: {stdout}");
    parsed
}

/// Runs a command that must fail with exit 1 and returns the error code of its JSON envelope.
fn err_code(args: &[&str]) -> String {
    let output = run(args);
    assert_eq!(output.status.code(), Some(1), "linear {args:?}");
    let parsed: Value = serde_json::from_slice(&output.stdout).expect("error envelope on stdout");
    assert_eq!(parsed["ok"], json!(false));
    parsed["error"]["code"]
        .as_str()
        .expect("error code")
        .to_string()
}

fn text(args: &[&str]) -> String {
    let output = run(args);
    assert!(output.status.success(), "linear {args:?} failed");
    String::from_utf8(output.stdout).expect("utf8 stdout")
}

#[test]
fn remote_search_reports_all_kinds_and_supports_a_scope() {
    let all = ok_json(&["search", "sync", "--remote", "--json"]);
    let issues = all["issues"].as_array().unwrap();
    let projects = all["projects"].as_array().unwrap();
    let documents = all["documents"].as_array().unwrap();
    assert!(!issues.is_empty());
    assert_eq!(projects[0]["name"], "Offline SQLite Sync");
    assert_eq!(documents[0]["title"], "Delta sync design");
    assert_eq!(
        all["count"],
        json!(issues.len() + projects.len() + documents.len())
    );

    let scoped = ok_json(&[
        "search", "sync", "--remote", "--scope", "projects", "--json",
    ]);
    assert_eq!(scoped["projects"], all["projects"]);
    assert_eq!(scoped["issues"], json!([]));
    assert_eq!(scoped["documents"], json!([]));

    let printed = text(&["search", "sync", "--remote", "--print"]);
    for group in ["Issues", "Projects", "Documents"] {
        assert!(printed.lines().any(|line| line == group));
    }
    assert!(!printed.contains('\x1b'));
}

#[test]
fn semantic_and_prompt_search_run_in_demo() {
    let result = ok_json(&[
        "search",
        "sync",
        "--semantic",
        "--types",
        "project,document",
        "--include-archived",
        "--limit",
        "2",
        "--json",
    ]);
    assert_eq!(result["count"], 2);
    assert_eq!(result["hits"][0]["type"], "project");
    assert_eq!(result["hits"][1]["type"], "document");
    let filtered = ok_json(&[
        "search",
        "--filter-prompt",
        "urgent completed issues",
        "--team",
        "ENG",
        "--project",
        "Offline SQLite Sync",
        "--limit",
        "1",
        "--json",
    ]);
    assert_eq!(filtered["count"], 1);
    assert_eq!(filtered["issues"][0]["identifier"], "ENG-1");
    let output = run(&["search", "sync", "--semantic", "--filter-prompt", "urgent"]);
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn inbox_lists_and_changes_notifications() {
    let all = ok_json(&["inbox", "-j"]);
    assert_eq!(all["count"], json!(8));
    assert_eq!(all["unread"], json!(3));

    // The list flags work with and without the `list` subcommand, and `-j` in any position.
    for args in [
        ["inbox", "list", "--unread", "-j"],
        ["inbox", "--unread", "--refresh", "-j"],
        ["-j", "inbox", "list", "--unread"],
    ] {
        assert_eq!(ok_json(&args)["count"], json!(3), "{args:?}");
    }

    let read = ok_json(&["inbox", "-j", "read", "ntf-1"]);
    assert!(read["notification"]["read_at"].is_string());
    let unread_again = ok_json(&["inbox", "unread", "ntf-4", "-j"]);
    assert!(unread_again["notification"]["read_at"].is_null());

    let snoozed = ok_json(&["inbox", "snooze", "ntf-1", "--for", "3h", "-j"]);
    assert!(snoozed["notification"]["snoozed_until_at"].is_string());
    assert_eq!(
        err_code(&["inbox", "snooze", "ntf-1", "--for", "soon", "-j"]),
        "invalid_argument"
    );

    assert_eq!(
        err_code(&["inbox", "archive", "ntf-1", "-j"]),
        "invalid_argument",
        "archive needs --confirm"
    );
    let archived = ok_json(&["inbox", "archive", "ntf-1", "--confirm", "-j"]);
    assert_eq!(archived["archived"], json!(true));
    assert_eq!(err_code(&["inbox", "read", "ntf-404", "-j"]), "not_found");

    assert!(text(&["inbox"]).contains("* ntf-1"));
}

#[test]
fn projects_list_detail_and_writes() {
    // `linear projects` without a subcommand keeps listing, as in v0.1.
    assert_eq!(ok_json(&["projects", "-j"])["count"], json!(3));
    assert_eq!(ok_json(&["projects", "list", "-j"])["count"], json!(3));

    let detail = ok_json(&["projects", "get", "Offline SQLite Sync", "-j"]);
    assert_eq!(detail["project"]["id"], json!("proj-sqlite"));
    assert_eq!(detail["milestones"].as_array().map(Vec::len), Some(3));
    assert_eq!(detail["updates"].as_array().map(Vec::len), Some(2));

    let updates = ok_json(&["projects", "updates", "proj-sqlite", "-j"]);
    assert_eq!(updates["count"], json!(2));

    let posted = ok_json(&[
        "projects",
        "post-update",
        "proj-sqlite",
        "Shipped v2",
        "--health",
        "at-risk",
        "-j",
    ]);
    assert_eq!(posted["update"]["health"], json!("at_risk"));
    assert_eq!(posted["update"]["body"], json!("Shipped v2"));
    assert_eq!(
        err_code(&[
            "projects",
            "post-update",
            "proj-sqlite",
            "x",
            "--health",
            "bad",
            "-j"
        ]),
        "invalid_argument"
    );

    let created = ok_json(&[
        "projects", "create", "--name", "CLI Demo", "--team", "ENG,DES", "--status", "planned",
        "-j",
    ]);
    assert_eq!(created["project"]["name"], json!("CLI Demo"));
    assert_eq!(created["project"]["state"], json!("planned"));

    let updated = ok_json(&[
        "projects",
        "update",
        "proj-sqlite",
        "--target-date",
        "2027-01-31",
        "-j",
    ]);
    assert_eq!(updated["project"]["target_date"], json!("2027-01-31"));
    assert_eq!(
        err_code(&["projects", "update", "proj-sqlite", "-j"]),
        "invalid_argument",
        "an update without fields is rejected"
    );

    let plain = text(&["projects", "get", "proj-sqlite"]);
    assert!(plain.contains("Milestones (3):"));
    assert!(plain.contains("Updates (2):"));
}

#[test]
fn documents_initiatives_and_views() {
    assert_eq!(ok_json(&["documents", "-j"])["count"], json!(3));
    let of_project = ok_json(&[
        "documents",
        "list",
        "--project",
        "Offline SQLite Sync",
        "-j",
    ]);
    assert_eq!(of_project["count"], json!(1));

    let doc = ok_json(&["documents", "get", "sync-design", "-j"]);
    assert!(doc["document"]["content"]
        .as_str()
        .is_some_and(|c| c.contains("Delta sync design")));
    assert!(text(&["documents", "get", "sync-design", "-p"]).starts_with("# Delta sync design"));

    let hits = ok_json(&["documents", "search", "온보딩", "-j"]);
    assert_eq!(hits["count"], json!(1));

    let tmp = tempfile::tempdir().expect("tempdir");
    let body_path = tmp.path().join("body.md");
    std::fs::write(&body_path, "## From a file\n").expect("write body");
    let created = ok_json(&[
        "documents",
        "create",
        "--title",
        "Notes",
        "--project",
        "proj-sqlite",
        "--content-file",
        body_path.to_str().expect("utf8 path"),
        "-j",
    ]);
    assert_eq!(created["document"]["content"], json!("## From a file\n"));
    assert_eq!(created["document"]["project_id"], json!("proj-sqlite"));

    let renamed = ok_json(&[
        "documents",
        "update",
        "sync-design",
        "--title",
        "Sync v2",
        "-j",
    ]);
    assert_eq!(renamed["document"]["title"], json!("Sync v2"));
    assert_eq!(
        err_code(&["documents", "update", "sync-design", "-j"]),
        "invalid_argument"
    );

    assert_eq!(ok_json(&["initiatives", "-j"])["count"], json!(2));
    let initiative = ok_json(&["initiatives", "get", "init-offline", "-j"]);
    assert_eq!(initiative["projects"].as_array().map(Vec::len), Some(2));

    assert_eq!(ok_json(&["views", "-j"])["count"], json!(3));
    let urgent = ok_json(&["views", "issues", "Urgent", "-j"]);
    let issues = urgent["issues"].as_array().expect("issues");
    assert!(!issues.is_empty());
    assert!(issues.iter().all(|i| i["priority"] == json!(1)));
    assert_eq!(err_code(&["views", "issues", "nope", "-j"]), "not_found");
}

#[test]
fn issue_power_subcommands() {
    assert_eq!(text(&["issues", "branch", "ENG-1"]).trim(), "demo/eng-1");
    let branch = ok_json(&["issues", "branch", "ENG-1", "-j"]);
    assert_eq!(branch["branch_name"], json!("demo/eng-1"));

    let subs = ok_json(&["issues", "sub-issues", "ENG-2", "-j"]);
    assert_eq!(subs["parent"], json!("ENG-2"));
    assert_eq!(subs["count"], json!(2));

    let detail = ok_json(&["issues", "get", "ENG-1", "-j"]);
    assert_eq!(detail["relations"][0]["kind"], json!("blocks"));
    assert_eq!(detail["attachments"].as_array().map(Vec::len), Some(2));
    assert!(!detail["reactions"]
        .as_array()
        .expect("reactions")
        .is_empty());
    let plain = text(&["issues", "get", "ENG-1"]);
    assert!(plain.contains("Relations (1):"));
    assert!(plain.contains("branch=demo/eng-1"));

    let link = ok_json(&[
        "issues",
        "link",
        "ENG-3",
        "ENG-4",
        "--kind",
        "blocked-by",
        "-j",
    ]);
    assert_eq!(link["relation"]["kind"], json!("blocked_by"));
    assert_eq!(link["relation"]["other_identifier"], json!("ENG-4"));
    assert_eq!(
        err_code(&["issues", "link", "ENG-3", "ENG-4", "--kind", "nope", "-j"]),
        "invalid_argument"
    );
    assert_eq!(
        ok_json(&["issues", "unlink", "rel-1", "-j"])["removed"],
        json!(true)
    );

    let attached = ok_json(&[
        "issues",
        "attach",
        "ENG-3",
        "https://example.com/spec",
        "--title",
        "Spec",
        "-j",
    ]);
    assert_eq!(attached["attachment"]["title"], json!("Spec"));
    assert_eq!(
        err_code(&["issues", "attach", "ENG-3", "ftp://example.com", "-j"]),
        "invalid_argument"
    );

    let reaction = ok_json(&["issues", "react", "ENG-3", "+1", "-j"]);
    assert_eq!(reaction["reaction"]["emoji"], json!("+1"));

    let restored = ok_json(&["issues", "unarchive", "ENG-5", "-j"]);
    assert_eq!(restored["archived"], json!(false));
}

#[test]
fn issue_create_update_and_batch_take_the_new_fields() {
    let created = ok_json(&[
        "issues",
        "create",
        "--team",
        "ENG",
        "--title",
        "Sub",
        "--parent",
        "ENG-2",
        "--due",
        "2027-03-01",
        "-j",
    ]);
    assert_eq!(created["issue"]["parent_identifier"], json!("ENG-2"));
    assert_eq!(created["issue"]["due_date"], json!("2027-03-01"));

    let updated = ok_json(&[
        "issues",
        "update",
        "ENG-3",
        "--due",
        "2027-04-01",
        "--labels",
        "bug",
        "-j",
    ]);
    assert_eq!(updated["issue"]["due_date"], json!("2027-04-01"));
    assert_eq!(updated["issue"]["label_names"], json!(["bug"]));
    assert_eq!(
        err_code(&["issues", "update", "ENG-3", "--due", "tomorrow", "-j"]),
        "invalid_argument"
    );

    let batch = ok_json(&[
        "issues",
        "batch",
        "ENG-3",
        "ENG-4",
        "--priority",
        "1",
        "--due",
        "2027-02-01",
        "-j",
    ]);
    assert_eq!(batch["count"], json!(2));
    for issue in batch["issues"].as_array().expect("issues") {
        assert_eq!(issue["priority"], json!(1));
        assert_eq!(issue["due_date"], json!("2027-02-01"));
    }
    assert_eq!(
        err_code(&["issues", "batch", "ENG-3", "ENG-4", "-j"]),
        "invalid_argument",
        "a batch without fields is rejected"
    );
}
