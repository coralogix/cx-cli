use crate::harness;

/// Builds the event against the real binary with the test team's region.
/// Nothing is sent.
#[test]
#[ignore]
fn deployments_event_dry_run() {
    if harness::require_creds("deployments_event_dry_run").is_none() {
        return;
    }
    let v = harness::run_ok_json(&[
        "deployments",
        "event",
        "--phase",
        "finished",
        "--status",
        "success",
        "--service",
        &harness::unique_name("deploy"),
        "--environment",
        "e2e",
        "--revision",
        "0000000",
        "--system",
        "argocd",
        "--pipeline",
        "e2e",
        "--dry-run",
    ]);
    assert_eq!(v["opsEvent"]["cdEvent"]["system"], "CD_SYSTEM_ARGOCD");
    assert_eq!(
        v["opsEvent"]["cdEvent"]["pipeline"]["result"]["status"],
        "PIPELINE_RESULT_STATUS_SUCCESS"
    );
}

// Not covered: sending. An ops event is append-only (no delete to clean up
// after a run), it needs a separate Send-Your-Data key with
// ops-events:AppendData, and the experimental fields are refused until the new
// ops-events gateway runs in every region. The send path is covered by the
// wiremock tests in tests/deployments/main.rs.
#[test]
#[ignore]
fn deployments_event_send_not_covered() {
    eprintln!(
        "[e2e] not covered: deployments event (send) - append-only, needs a Send-Your-Data \
         key with ops-events:AppendData; covered by tests/deployments (wiremock)"
    );
}
