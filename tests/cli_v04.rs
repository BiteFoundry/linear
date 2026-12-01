use std::process::{Command, Output};

use serde_json::{json, Value};

fn demo(args: &[&str]) -> Output {
    let tmp = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_linear"))
        .arg("--config-dir")
        .arg(tmp.path())
        .arg("--demo")
        .args(args)
        .output()
        .unwrap()
}

fn demo_json(args: &[&str], succeeds: bool) -> Value {
    let output = demo(args);
    assert_eq!(
        output.status.success(),
        succeeds,
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["ok"], succeeds);
    value
}

#[test]
fn agent_session_demo_json_includes_activities_and_honors_limits() {
    let list = demo_json(
        &["agent", "sessions", "list", "--include-archived", "--json"],
        true,
    );
    assert_eq!(list["count"], 1);
    let session = &list["sessions"][0];
    assert_eq!(session["app_user"]["display_name"], "Build Agent");
    assert_eq!(session["issue"]["identifier"], "ENG-3");
    assert_eq!(session["external_links"][0]["label"], "Build log");
    assert!(session.get("activities").is_none());

    let detail = demo_json(
        &["agent", "sessions", "get", "demo-session", "--json"],
        true,
    );
    let activities = &detail["session"]["activities"];
    assert_eq!(activities["nodes"].as_array().unwrap().len(), 2);
    assert_eq!(activities["nodes"][0]["content"]["result"], "Passed");
    assert_eq!(
        activities["nodes"][1]["content"]["__typename"],
        "AgentActivityResponseContent"
    );
    assert_eq!(activities["page_info"]["hasNextPage"], false);

    let limited = demo_json(
        &[
            "agent",
            "sessions",
            "get",
            "demo-agent-session-1",
            "--activities-limit",
            "1",
            "--json",
        ],
        true,
    );
    let activities = &limited["session"]["activities"];
    assert_eq!(activities["nodes"].as_array().unwrap().len(), 1);
    assert_eq!(activities["page_info"]["endCursor"], "demo-activity-1");
    assert_eq!(activities["page_info"]["hasNextPage"], true);

    let empty = demo_json(
        &["agent", "sessions", "list", "--limit", "0", "--json"],
        true,
    );
    assert_eq!(empty["sessions"], json!([]));
    let missing = demo_json(&["agent", "sessions", "get", "missing", "--json"], false);
    assert_eq!(missing["error"]["code"], "not_found");
}

#[test]
fn releases_demo_json_and_print_match_the_read_commands() {
    let pipelines = demo_json(&["releases", "pipelines", "--json"], true);
    assert_eq!(pipelines["count"], 1);
    assert_eq!(pipelines["pipelines"][0]["type"], "scheduled");
    let releases = demo_json(
        &[
            "releases",
            "list",
            "--pipeline",
            "demo-pipeline-1",
            "--include-archived",
            "--json",
        ],
        true,
    );
    assert_eq!(releases["count"], 1);
    assert_eq!(releases["releases"][0]["version"], "0.4.0");
    assert!(releases["releases"][0].get("issues").is_none());

    let release = demo_json(&["releases", "get", "demo-release", "--json"], true);
    assert_eq!(release["release"]["pipeline"]["name"], "CLI Releases");
    assert_eq!(
        release["release"]["issues"]["nodes"][0]["identifier"],
        "ENG-3"
    );
    assert_eq!(release["release"]["stage"]["type"], "completed");

    let notes = demo_json(
        &[
            "releases",
            "notes",
            "--pipeline",
            "demo-pipeline-1",
            "--release",
            "demo-release-1",
            "--json",
        ],
        true,
    );
    assert_eq!(notes["count"], 1);
    assert!(notes["notes"][0].get("document_content").is_none());
    let none = demo_json(
        &["releases", "notes", "--release", "missing", "--json"],
        true,
    );
    assert_eq!(none["notes"], json!([]));
    let none = demo_json(
        &["releases", "list", "--pipeline", "missing", "--json"],
        true,
    );
    assert_eq!(none["releases"], json!([]));

    let note = demo_json(&["releases", "note", "demo-note", "--json"], true);
    let content = "## Changes\n\n- Added agent sessions and release reads.\n";
    assert_eq!(note["note"]["document_content"]["content"], content);
    let printed = demo(&["releases", "note", "demo-note-1", "--print"]);
    assert!(printed.status.success());
    assert_eq!(String::from_utf8(printed.stdout).unwrap(), content);
    let missing = demo_json(&["releases", "note", "missing", "--json"], false);
    assert_eq!(missing["error"]["code"], "not_found");
}
