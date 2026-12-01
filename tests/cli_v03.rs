use std::process::{Command, Stdio};

use serde_json::{json, Value};

fn run(args: &[&str], succeeds: bool) -> Value {
    let tmp = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_linear"))
        .arg("--config-dir")
        .arg(tmp.path())
        .args(["--demo", "--json"])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(
        output.status.success(),
        succeeds,
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn stage3_commands_work_in_demo() {
    let history = run(&["issues", "history", "ENG-1", "--limit", "1"], true);
    assert_eq!(history["history"][0]["changes"], json!(["Created issue"]));
    assert_eq!(
        run(&["issues", "history", "ENG-1", "--limit", "0"], true)["history"],
        json!([])
    );
    let templates = run(&["templates", "--team", "ENG"], true);
    assert_eq!(templates["templates"][0]["id"], "tpl-bug");
    assert_eq!(
        run(&["templates", "--team", "DES"], true)["templates"],
        json!([])
    );
    let issue = run(&["issues", "create", "--template", "bug report"], true);
    assert_eq!(issue["issue"]["title"], "Report a bug");
    assert_eq!(issue["issue"]["label_names"], json!(["bug"]));
    let issue = run(
        &[
            "issues",
            "create",
            "--template",
            "tpl-bug",
            "--title",
            "Custom",
        ],
        true,
    );
    assert_eq!(issue["issue"]["title"], "Custom");
    let branch = run(&["issues", "current", "--branch", "demo/eng-1"], true);
    assert_eq!(branch["issue"]["identifier"], "ENG-1");
    let resolved = run(&["issues", "comments", "resolve", "cmt-1"], true);
    assert_eq!(resolved["comment"]["resolving_user_name"], "Alex Kim");
    let reopened = run(&["issues", "comments", "unresolve", "cmt-1"], true);
    assert!(reopened["comment"]["resolved_at"].is_null());
}

#[test]
fn stage3_file_and_url_are_alternative_attachment_inputs() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("fixture.txt");
    std::fs::write(&path, "test").unwrap();
    let path = path.to_str().unwrap();
    let file = run(&["issues", "attach", "ENG-1", "--file", path], true);
    assert_eq!(file["attachment"]["title"], "fixture.txt");
    assert!(file["attachment"]["url"]
        .as_str()
        .unwrap()
        .starts_with("file:"));
    let url = "https://example.test/attachment";
    assert_eq!(
        run(&["issues", "attach", "ENG-1", url], true)["attachment"]["url"],
        url
    );
    for args in [
        vec!["issues", "attach", "ENG-1"],
        vec!["issues", "attach", "ENG-1", url, "--file", path],
    ] {
        assert_eq!(run(&args, false)["error"]["code"], "invalid_argument");
    }
}

#[test]
fn issue_write_commands_support_names_and_identifiers() {
    let subscribed = run(&["issues", "subscribe", "ENG-1"], true);
    assert_eq!(subscribed["issue"]["subscriber_names"], json!(["Alex Kim"]));
    let unsubscribed = run(&["issues", "unsubscribe", "iss-eng-1"], true);
    assert_eq!(unsubscribed["issue"]["subscriber_ids"], json!([]));
    let error = run(&["issues", "delete", "ENG-1"], false);
    assert_eq!(error["error"]["code"], "invalid_argument");
    assert_eq!(
        run(&["issues", "delete", "ENG-1", "--confirm"], true)["deleted"],
        true
    );
    assert_eq!(
        run(&["issues", "restore", "ENG-1"], true)["archived"],
        false
    );
    for when in ["1h", "tomorrow-9am", "2026-12-25T09:00:00Z"] {
        let result = run(&["issues", "remind", "ENG-1", "--at", when], true);
        assert!(
            chrono::DateTime::parse_from_rfc3339(result["reminder_at"].as_str().unwrap()).is_ok()
        );
    }
}

#[test]
fn label_cli_and_issue_move_and_milestone() {
    let labels = run(&["labels", "--team", "ENG"], true);
    let label = labels["labels"][0]["name"].as_str().unwrap();
    let issue = run(&["issues", "add-label", "ENG-1", label], true);
    assert!(issue["issue"]["label_names"]
        .as_array()
        .unwrap()
        .contains(&json!(label)));
    let issue = run(&["issues", "remove-label", "ENG-1", label], true);
    assert!(!issue["issue"]["label_names"]
        .as_array()
        .unwrap()
        .contains(&json!(label)));
    let label = run(
        &[
            "labels",
            "create",
            "--name",
            "For review",
            "--team",
            "ENG",
            "--color",
            "#123abc",
        ],
        true,
    );
    assert_eq!(label["label"]["team_id"], "team-eng");
    assert_eq!(label["label"]["color"], "#123abc");

    let proj = run(&["projects", "get", "Offline SQLite Sync"], true);
    let name = proj["milestones"][0]["name"].as_str().unwrap();
    let updated = run(&["issues", "update", "ENG-1", "--milestone", name], true);
    assert_eq!(updated["issue"]["project_milestone_name"], name);
    let moved = run(
        &[
            "issues",
            "update",
            "ENG-1",
            "--milestone",
            "none",
            "--team",
            "DES",
        ],
        true,
    );
    assert_eq!(moved["issue"]["team_key"], "DES");
    assert!(moved["issue"]["project_milestone_id"].is_null());
    let moved = run(&["issues", "move", "ENG-1", "--team", "team-des"], true);
    assert!(moved["issue"]["identifier"]
        .as_str()
        .unwrap()
        .starts_with("DES-"));
    assert_eq!(moved["issue"]["id"], "iss-eng-1");
    let sized = run(
        &[
            "issues",
            "update",
            "ENG-1",
            "--team",
            "DES",
            "--estimate",
            "XL",
        ],
        true,
    );
    assert_eq!(sized["issue"]["estimate"], 8.0);
    let cleared = run(&["issues", "update", "ENG-1", "--estimate", "none"], true);
    assert!(cleared["issue"]["estimate"].is_null());
}

#[test]
fn triage_cli_accepts_declines_links_and_snoozes() {
    for (verb, state) in [("accept", "backlog"), ("decline", "canceled")] {
        let result = run(&["issues", "triage", verb, "ENG-10"], true);
        assert_eq!(result["issue"]["state_type"], state);
    }
    let duplicate = run(
        &["issues", "triage", "duplicate", "ENG-10", "--of", "ENG-1"],
        true,
    );
    assert_eq!(duplicate["issue"]["state_type"], "canceled");

    for duration in ["3h", "1d", "2w"] {
        let snoozed = run(
            &["issues", "triage", "snooze", "ENG-10", "--for", duration],
            true,
        );
        assert_eq!(snoozed["issue"]["state_type"], "triage");
        let timestamp = snoozed["issue"]["snoozed_until_at"].as_str().unwrap();
        assert!(chrono::DateTime::parse_from_rfc3339(timestamp).unwrap() > chrono::Utc::now());
    }
}

#[test]
fn inbox_cli_reads_archives_and_restores() {
    assert_eq!(run(&["inbox", "read-all"], true)["ok"], true);
    let refused = run(&["inbox", "archive-all"], false);
    assert_eq!(refused["error"]["code"], "invalid_argument");
    assert_eq!(
        run(&["inbox", "archive-all", "--confirm"], true)["ok"],
        true
    );
    let restored = run(&["inbox", "unarchive", "ntf-archived"], true);
    assert_eq!(restored["notification"]["id"], "ntf-archived");
}
