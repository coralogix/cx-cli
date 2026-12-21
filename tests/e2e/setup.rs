use crate::harness;
use serde_json::Value;

/// The guided setup every region that runs the service serves.
const SETUP_TYPE: &str = "claude-code";

/// Start a run, choose its flow, report its first node, read it back, and
/// delete it. Each run has its own ID, so parallel runs never share state.
///
/// The service runs only on some regions. Where `list` answers 404, the
/// test skips instead of failing.
#[test]
#[ignore]
fn setup_lifecycle() {
    if harness::require_write_creds("setup_lifecycle").is_none() {
        return;
    }
    let listed = harness::run_raw(&["setup", "list", SETUP_TYPE, "-o", "json"]);
    if !listed.status.success() {
        let stderr = String::from_utf8_lossy(&listed.stderr);
        if stderr.contains("(404)") {
            eprintln!(
                "[e2e] skipping setup_lifecycle: the setup service is not deployed in this region"
            );
            return;
        }
        panic!("cx setup list {SETUP_TYPE} failed: {stderr}");
    }
    let listed: Value = serde_json::from_slice(&listed.stdout).expect("list prints JSON");
    harness::assert_object_with_keys(&listed, &["graph", "instructions", "runs"]);
    let flow = listed
        .pointer("/graph/flows")
        .and_then(Value::as_object)
        .and_then(|flows| flows.keys().next().cloned())
        .expect("the graph has at least one flow");

    // start
    let started = harness::run_write_json(&["setup", "start", SETUP_TYPE, "-o", "json"]);
    let run = started["integration_id"]
        .as_str()
        .expect("start returns the run's integration_id")
        .to_string();
    let mut cleanup = harness::Cleanup::new(&["setup", "reset", SETUP_TYPE, &run]);

    // list and get see the new run
    let listed = harness::run_ok_json(&["setup", "list", SETUP_TYPE, "-o", "json"]);
    assert!(
        harness::assert_array(&listed["runs"])
            .iter()
            .any(|r| r["integration_id"].as_str() == Some(run.as_str())),
        "list should include run {run}: {listed}"
    );
    let got = harness::run_ok_json(&["setup", "get", SETUP_TYPE, &run, "-o", "json"]);
    assert_eq!(got["integration_id"].as_str(), Some(run.as_str()), "{got}");

    // flow
    let with_flow =
        harness::run_write_json(&["setup", "flow", SETUP_TYPE, &run, &flow, "-o", "json"]);
    assert_eq!(
        with_flow.pointer("/state/flow").and_then(Value::as_str),
        Some(flow.as_str()),
        "{with_flow}"
    );
    let node = with_flow
        .pointer("/state/next_node")
        .and_then(Value::as_str)
        .expect("a run with a flow has a next node")
        .to_string();

    // update a node
    let details = "e2e=lifecycle";
    harness::run_write_json(&[
        "setup",
        "update",
        SETUP_TYPE,
        &run,
        &node,
        "--status",
        "started",
        "--details",
        details,
        "-o",
        "json",
    ]);

    // The state persisted: a fresh get returns the flow and the node update.
    let got = harness::run_ok_json(&["setup", "get", SETUP_TYPE, &run, "-o", "json"]);
    assert_eq!(
        got.pointer("/state/flow").and_then(Value::as_str),
        Some(flow.as_str()),
        "{got}"
    );
    let saved = &got["state"]["nodes"][&node];
    assert_eq!(saved["status"].as_str(), Some("started"), "{got}");
    assert_eq!(saved["details"].as_str(), Some(details), "{got}");

    // reset, then the run is gone
    harness::run_write_ok(&["setup", "reset", SETUP_TYPE, &run]);
    cleanup.disarm();
    let stderr = harness::run_fail(&["setup", "get", SETUP_TYPE, &run, "-o", "json"]);
    assert!(stderr.contains("(404)"), "get after reset: {stderr}");
}
