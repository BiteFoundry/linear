use std::{
    io::Write,
    process::{Command, Stdio},
};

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
fn mcp_stdio_lists_tools_and_looks_up_the_current_branch_in_demo() {
    let tmp = tempfile::tempdir().unwrap();
    for args in [
        vec!["init", "-q", "--initial-branch=demo/eng-1"],
        vec![
            "-c",
            "user.name=Linear Test",
            "-c",
            "user.email=test@example.test",
            "commit",
            "--allow-empty",
            "--no-gpg-sign",
            "-qm",
            "Test branch",
        ],
    ] {
        let output = Command::new("git")
            .current_dir(tmp.path())
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let mut child = Command::new(env!("CARGO_BIN_EXE_linear"))
        .current_dir(tmp.path())
        .arg("--config-dir")
        .arg(tmp.path().join("config"))
        .args(["--demo", "mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for request in [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {
            "name": "get_branch_issue", "arguments": {}
        }}),
    ] {
        writeln!(stdin, "{request}").unwrap();
    }
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let responses: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(responses.len(), 3);
    assert_eq!(
        responses[0]["result"]["serverInfo"]["name"],
        "@bitefoundry/linear"
    );
    assert_eq!(
        responses[1]["result"]["tools"].as_array().unwrap().len(),
        61
    );
    let result = &responses[2]["result"];
    assert_eq!(result["isError"], false, "{result}");
    assert_eq!(result["structuredContent"]["issue"]["identifier"], "ENG-1");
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

#[test]
fn personal_issue_filters_and_cycle_histories_in_demo() {
    let assigned = run(&["issues", "list", "--mine"], true);
    let created = run(&["issues", "list", "--created-by-me"], true);
    let subscribed = run(&["issues", "list", "--subscribed"], true);
    assert_ne!(assigned["count"], created["count"]);
    let created = created["issues"].as_array().unwrap();
    assert!(!created.is_empty() && created.iter().all(|i| i["creator_id"] == "usr-alex"));
    let subscribed = subscribed["issues"].as_array().unwrap();
    assert!(
        !subscribed.is_empty()
            && subscribed
                .iter()
                .all(|i| i["subscriber_ids"] == json!(["usr-alex"]))
    );

    let teams = run(&["teams"], true);
    let design = teams["teams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|team| team["key"] == "DES")
        .unwrap();
    assert_eq!(design["triage_enabled"], false);

    let cycles = run(&["cycles", "--team", "ENG"], true);
    let cycle = &cycles["cycles"][0];
    assert_eq!(cycle["scope_history"].as_array().unwrap().len(), 5);
    assert_eq!(
        cycle["completed_scope_history"]
            .as_array()
            .unwrap()
            .last()
            .unwrap(),
        13.0
    );
}

#[test]
fn favorite_and_saved_view_cli_commands_in_demo() {
    let favorites = run(&["favorites"], true);
    assert!(favorites["count"].as_u64().unwrap() >= 2);
    assert_eq!(favorites, run(&["favorites", "list"], true));
    for (flag, target, field, id) in [
        ("--issue", "ENG-1", "issue_id", "iss-eng-1"),
        ("--project", "proj-kanban", "project_id", "proj-kanban"),
        ("--view", "Bugs", "custom_view_id", "view-bugs"),
        (
            "--document",
            "doc-sync-design",
            "document_id",
            "doc-sync-design",
        ),
    ] {
        let result = run(&["favorites", "add", flag, target], true);
        assert_eq!(result["favorite"][field], id);
    }
    assert_eq!(
        run(&["favorites", "remove", "fav-view-bugs"], true)["ok"],
        true
    );

    let created = run(
        &[
            "views",
            "create",
            "--name",
            "Urgent work",
            "--team",
            "ENG",
            "--state",
            "started",
            "--priority",
            "1,2",
            "--assignee",
            "none",
            "--label",
            "bug",
            "--shared",
        ],
        true,
    );
    let view = &created["view"];
    assert_eq!(view["team_id"], "team-eng");
    assert_eq!(view["shared"], true);
    assert_eq!(view["filter_data"]["priority"], json!({"in":[1,2]}));
    assert_eq!(view["filter_data"]["assignee"], json!({"null":true}));
    assert_eq!(
        view["filter_data"]["labels"],
        json!({"some":{"id":{"in":["lbl-bug"]}}})
    );

    let updated = run(
        &[
            "views",
            "update",
            "Bugs",
            "--name",
            "Important bugs",
            "--priority",
            "1",
        ],
        true,
    );
    assert_eq!(updated["view"]["name"], "Important bugs");
    assert_eq!(
        updated["view"]["filter_data"]["priority"],
        json!({"in":[1]})
    );
    assert_eq!(
        updated["view"]["filter_data"]["labels"],
        view["filter_data"]["labels"]
    );
    assert_eq!(
        run(&["views", "delete", "Urgent"], false)["error"]["code"],
        "invalid_argument"
    );
    assert_eq!(
        run(&["views", "delete", "Urgent", "--confirm"], true)["ok"],
        true
    );
}

#[test]
fn stage6_project_and_document_commands_use_the_demo_backend() {
    let detail = run(&["projects", "get", "proj-sqlite"], true);
    assert_eq!(detail["label_names"], json!(["Platform"]));
    assert_eq!(detail["members"][0]["displayName"], "Alex Kim");
    assert_eq!(detail["scope_history"], json!([4.0, 6.0, 6.0, 8.0]));
    assert!(!run(&["projects", "labels"], true)["labels"]
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(
        run(&["projects", "add-label", "proj-sqlite", "Launch"], true)["ok"],
        true
    );
    assert_eq!(
        run(
            &["projects", "remove-label", "proj-sqlite", "Platform"],
            true
        )["ok"],
        true
    );
    assert_eq!(
        run(&["projects", "updates", "proj-sqlite"], true)["count"],
        2
    );
    let milestone = run(
        &[
            "projects",
            "milestones",
            "create",
            "proj-sqlite",
            "--name",
            "Release",
            "--target-date",
            "2027-01-12",
        ],
        true,
    );
    assert_eq!(milestone["milestone"]["name"], "Release");
    let milestone = run(
        &[
            "projects",
            "milestones",
            "update",
            "ms-sqlite-1",
            "--name",
            "Released",
        ],
        true,
    );
    assert_eq!(milestone["milestone"]["name"], "Released");
    let update = run(
        &[
            "projects",
            "updates",
            "edit",
            "pupd-sqlite-2",
            "--body",
            "Ready",
            "--health",
            "at-risk",
        ],
        true,
    );
    assert_eq!(update["update"]["body"], "Ready");
    assert_eq!(update["update"]["health"], "at_risk");
}

#[test]
fn stage6_cli_destructive_actions_require_confirm_and_keep_the_requested_ids() {
    for (args, result_key, expected_id) in [
        (
            vec!["projects", "delete", "proj-sqlite"],
            "project",
            "proj-sqlite",
        ),
        (
            vec!["documents", "delete", "doc-sync-design"],
            "document",
            "doc-sync-design",
        ),
        (
            vec!["projects", "milestones", "delete", "ms-sqlite-1"],
            "milestone_id",
            "ms-sqlite-1",
        ),
        (
            vec!["projects", "updates", "archive", "pupd-sqlite-2"],
            "update_id",
            "pupd-sqlite-2",
        ),
    ] {
        assert_eq!(run(&args, false)["error"]["code"], "invalid_argument");
        let mut confirmed = args;
        confirmed.push("--confirm");
        let result = run(&confirmed, true);
        let value = &result[result_key];
        assert_eq!(value.get("id").unwrap_or(value), expected_id);
    }
}

#[test]
fn issue_reorder_cli_validates_placement_and_reports_rank_and_sla_fields() {
    for (flag, rank) in [("--before", -1.0), ("--after", 1.0)] {
        let response = run(&["issues", "reorder", "ENG-2", flag, "ENG-1"], true);
        assert_eq!(response["issue"]["sort_order"], json!(rank));
        assert!(response["issue"].get("sla_breaches_at").unwrap().is_null());
        assert!(response["issue"].get("sla_status").unwrap().is_null());
    }
    let siblings = run(&["issues", "reorder", "ENG-3", "--before", "ENG-4"], true);
    assert_eq!(siblings["issue"]["sub_issue_sort_order"], json!(-1.0));
    assert_eq!(siblings["issue"]["sort_order"], json!(0.0));
    run(&["issues", "reorder", "ENG-2"], false);
    run(
        &[
            "issues", "reorder", "ENG-2", "--before", "ENG-1", "--after", "ENG-3",
        ],
        false,
    );
}
