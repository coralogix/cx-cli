//! `-o visualize` e2e (read only). Charts run DataPrime queries, so they use the 429-retrying runners.

use crate::harness;
use crate::logs::{query_json, query_stdout};
use serde_json::Value;

/// The first item no e2e run made: those are deleted while other tests run.
fn stable(items: Option<&Vec<Value>>) -> Option<&Value> {
    items?
        .iter()
        .find(|item| !item.to_string().contains(harness::E2E_NAME_PREFIX))
}

#[test]
#[ignore]
fn visualize_logs_json() {
    if harness::require_creds("visualize_logs_json").is_none() {
        return;
    }
    let v = query_stdout(&["logs", "limit 5", "-o", "visualize"]);
    assert!(v.contains("coralogix.com"));
}

#[test]
#[ignore]
fn visualize_spans_json() {
    if harness::require_creds("visualize_spans_json").is_none() {
        return;
    }
    let v = query_stdout(&["spans", "limit 5", "-o", "visualize"]);
    assert!(v.contains("coralogix.com"));
}

#[test]
#[ignore]
fn visualize_trace_json() {
    if harness::require_creds("visualize_trace_json").is_none() {
        return;
    }
    let spans = query_json(&["spans", "limit 1", "--start", "now-15m", "-o", "json"]);
    let Some(id) = spans[0]["userData"]["traceID"].as_str() else {
        return;
    };
    let v = query_stdout(&[
        "spans",
        "--trace",
        id,
        "--start",
        "now-30m",
        "-o",
        "visualize",
    ]);
    assert!(v.contains("coralogix.com"));
}

#[test]
#[ignore]
fn visualize_metrics_json() {
    if harness::require_creds("visualize_metrics_json").is_none() {
        return;
    }
    let v = query_stdout(&["metrics", "query", "up", "-o", "visualize"]);
    assert!(v.contains("coralogix.com"));
}

#[test]
#[ignore]
fn visualize_metrics_range_uses_step() {
    if harness::require_creds("visualize_metrics_range_uses_step").is_none() {
        return;
    }
    let v = query_stdout(&[
        "metrics",
        "query-range",
        "up",
        "--start",
        "now-6h",
        "--step",
        "1h",
        "-o",
        "visualize",
    ]);
    assert!(v.contains("step 1h"), "{v}");
}

#[test]
#[ignore]
fn visualize_view_json() {
    if harness::require_creds("visualize_view_json").is_none() {
        return;
    }
    let list = harness::run_ok_json(&["views", "list", "-o", "json"]);
    let Some(id) =
        stable(list.get("views").unwrap_or(&list).as_array()).and_then(harness::id_from_response)
    else {
        eprintln!("skipping visualize_view_json: no saved views");
        return;
    };
    let v = query_stdout(&["views", "get", &id, "-o", "visualize"]);
    assert!(v.contains("coralogix.com"));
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
    let v = query_stdout(&["cases", "get", &id, "-o", "visualize"]);
    assert!(v.contains("coralogix.com"));
}

#[test]
#[ignore]
fn visualize_alert_json() {
    if harness::require_creds("visualize_alert_json").is_none() {
        return;
    }
    let alerts = harness::run_ok_json(&["alerts", "list", "-o", "json"]);
    let Some(id) = stable(alerts.as_array()).and_then(|a| a["id"].as_str()) else {
        return;
    };
    let v = query_stdout(&["alerts", "get", id, "-o", "visualize"]);
    assert!(v.contains("coralogix.com"));
}

#[test]
#[ignore]
fn visualize_dashboard_json() {
    if harness::require_creds("visualize_dashboard_json").is_none() {
        return;
    }
    let list = harness::run_ok_json(&["dashboards", "catalog", "-o", "json"]);
    let Some(id) = stable(list.as_array()).and_then(harness::id_from_response) else {
        eprintln!("skipping visualize_dashboard_json: no dashboards");
        return;
    };
    let v = query_stdout(&["dashboards", "get", &id, "-o", "visualize"]);
    assert!(v.contains("coralogix.com"));
}
