//! `-o visualize` e2e (read only).

use crate::harness;

#[test]
#[ignore]
fn visualize_logs_json() {
    if harness::require_creds("visualize_logs_json").is_none() {
        return;
    }
    let v = harness::run_ok_nonempty(&["logs", "limit 5", "-o", "visualize"]);
    assert!(String::from_utf8_lossy(&v).contains("coralogix.com"));
}

#[test]
#[ignore]
fn visualize_spans_json() {
    if harness::require_creds("visualize_spans_json").is_none() {
        return;
    }
    let v = harness::run_ok_nonempty(&["spans", "limit 5", "-o", "visualize"]);
    assert!(String::from_utf8_lossy(&v).contains("coralogix.com"));
}

#[test]
#[ignore]
fn visualize_trace_json() {
    if harness::require_creds("visualize_trace_json").is_none() {
        return;
    }
    let spans = harness::run_ok_json(&["spans", "limit 1", "--start", "now-15m", "-o", "json"]);
    let Some(id) = spans[0]["userData"]["traceID"].as_str() else {
        return;
    };
    let v = harness::run_ok_nonempty(&[
        "spans",
        "--trace",
        id,
        "--start",
        "now-30m",
        "-o",
        "visualize",
    ]);
    assert!(String::from_utf8_lossy(&v).contains("coralogix.com"));
}

#[test]
#[ignore]
fn visualize_metrics_json() {
    if harness::require_creds("visualize_metrics_json").is_none() {
        return;
    }
    let v = harness::run_ok_nonempty(&["metrics", "query", "up", "-o", "visualize"]);
    assert!(String::from_utf8_lossy(&v).contains("coralogix.com"));
}

#[test]
#[ignore]
fn visualize_view_json() {
    if harness::require_creds("visualize_view_json").is_none() {
        return;
    }
    let list = harness::run_ok_json(&["views", "list", "-o", "json"]);
    let Some(id) = list
        .get("views")
        .unwrap_or(&list)
        .as_array()
        .and_then(|a| a.first())
        .and_then(harness::id_from_response)
    else {
        eprintln!("skipping visualize_view_json: no saved views");
        return;
    };
    let v = harness::run_ok_nonempty(&["views", "get", &id, "-o", "visualize"]);
    assert!(String::from_utf8_lossy(&v).contains("coralogix.com"));
}

#[test]
#[ignore]
fn visualize_case_json() {
    if harness::require_creds("visualize_case_json").is_none() {
        return;
    }
    // `cx cases` has no list command, so the id comes from the environment.
    let Ok(id) = std::env::var("CX_E2E_CASE_ID") else {
        eprintln!("skipping visualize_case_json: set CX_E2E_CASE_ID");
        return;
    };
    let v = harness::run_ok_nonempty(&["cases", "get", &id, "-o", "visualize"]);
    assert!(String::from_utf8_lossy(&v).contains("coralogix.com"));
    assert!(String::from_utf8_lossy(&v).contains("coralogix.com"));
}

#[test]
#[ignore]
fn visualize_alert_json() {
    if harness::require_creds("visualize_alert_json").is_none() {
        return;
    }
    let alerts = harness::run_ok_json(&["alerts", "list", "-o", "json"]);
    let Some(id) = alerts[0]["id"].as_str() else {
        return;
    };
    let v = harness::run_ok_nonempty(&["alerts", "get", id, "-o", "visualize"]);
    assert!(String::from_utf8_lossy(&v).contains("coralogix.com"));
}

#[test]
#[ignore]
fn visualize_dashboard_json() {
    if harness::require_creds("visualize_dashboard_json").is_none() {
        return;
    }
    let list = harness::run_ok_json(&["dashboards", "catalog", "-o", "json"]);
    let Some(id) = list
        .as_array()
        .and_then(|a| a.first())
        .and_then(harness::id_from_response)
    else {
        eprintln!("skipping visualize_dashboard_json: no dashboards");
        return;
    };
    let v = harness::run_ok_nonempty(&["dashboards", "get", &id, "-o", "visualize"]);
    assert!(String::from_utf8_lossy(&v).contains("coralogix.com"));
}
