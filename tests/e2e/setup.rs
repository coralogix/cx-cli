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
    let Some(listed) = list_or_skip("setup_lifecycle") else {
        return;
    };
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
        "--feedback",
        "e2e lifecycle",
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

/// Start a named run, rename it, clear the name, and delete it. Each step is
/// read back through `get` and `list`. The rename goes through the hidden
/// `cx integrations run` name, which deployed agent instructions still call.
#[test]
#[ignore]
fn setup_run_names() {
    if harness::require_write_creds("setup_run_names").is_none() {
        return;
    }
    if list_or_skip("setup_run_names").is_none() {
        return;
    }

    // start with a name
    let first = harness::unique_name("setup-run");
    let output = harness::run_raw(&[
        "setup", "start", SETUP_TYPE, "--name", &first, "-o", "json", "--yes",
    ]);
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("unknown field `name`") {
            eprintln!(
                "[e2e] skipping setup_run_names: the setup service in this region has no run names yet"
            );
            return;
        }
        panic!("cx setup start {SETUP_TYPE} --name failed: {stderr}");
    }
    let started: Value = serde_json::from_slice(&output.stdout).expect("start prints JSON");
    let run = started["integration_id"]
        .as_str()
        .expect("start returns the run's integration_id")
        .to_string();
    let mut cleanup = harness::Cleanup::new(&["setup", "reset", SETUP_TYPE, &run]);
    assert_eq!(started["name"].as_str(), Some(first.as_str()), "{started}");
    assert_name(&run, Some(&first));

    // rename, through the hidden old name
    let second = harness::unique_name("setup-run");
    let renamed = harness::run_write_json(&[
        "integrations",
        "run",
        "name",
        SETUP_TYPE,
        &run,
        &second,
        "-o",
        "json",
    ]);
    assert_eq!(renamed["name"].as_str(), Some(second.as_str()), "{renamed}");
    assert_name(&run, Some(&second));

    // clear
    let cleared =
        harness::run_write_json(&["setup", "name", SETUP_TYPE, &run, "--clear", "-o", "json"]);
    assert!(cleared["name"].is_null(), "{cleared}");
    assert_name(&run, None);

    harness::run_write_ok(&["setup", "reset", SETUP_TYPE, &run]);
    cleanup.disarm();
}

/// `cx setup list` as JSON, or `None` with a skip notice where the service
/// is not deployed and answers 404.
fn list_or_skip(test_name: &str) -> Option<Value> {
    let listed = harness::run_raw(&["setup", "list", SETUP_TYPE, "-o", "json"]);
    if !listed.status.success() {
        let stderr = String::from_utf8_lossy(&listed.stderr);
        if stderr.contains("(404)") {
            eprintln!(
                "[e2e] skipping {test_name}: the setup service is not deployed in this region"
            );
            return None;
        }
        panic!("cx setup list {SETUP_TYPE} failed: {stderr}");
    }
    Some(serde_json::from_slice(&listed.stdout).expect("list prints JSON"))
}

/// The run's name, as both `get` and the `list` entry return it.
fn assert_name(run: &str, expected: Option<&str>) {
    let got = harness::run_ok_json(&["setup", "get", SETUP_TYPE, run, "-o", "json"]);
    assert_eq!(got["name"].as_str(), expected, "get: {got}");
    let listed = harness::run_ok_json(&["setup", "list", SETUP_TYPE, "-o", "json"]);
    let entry = harness::assert_array(&listed["runs"])
        .iter()
        .find(|r| r["integration_id"].as_str() == Some(run))
        .unwrap_or_else(|| panic!("list should include run {run}: {listed}"));
    assert_eq!(entry["name"].as_str(), expected, "list entry: {entry}");
}
