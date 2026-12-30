use serde_json::json;

use super::*;

// ── helpers ───────────────────────────────────────────────────────────────────

/// Build a tagged JSON row that instant_samples_to_toon_rows expects.
fn make_instant_row(metric: &[(&str, &str)], value: &str, profile: Option<&str>) -> Value {
    let metric_obj: serde_json::Map<String, Value> = metric
        .iter()
        .map(|(k, v)| (k.to_string(), json!(v)))
        .collect();
    let mut row = json!({
        "metric": metric_obj,
        "value": [json!(1_700_000_000u64), json!(value)],
    });
    if let Some(p) = profile {
        if let Value::Object(ref mut m) = row {
            m.insert("profile".to_string(), json!(p));
        }
    }
    row
}

// ── get-labels text table ─────────────────────────────────────────────────────

/// `render::format_table` treats the first cell of every row as the profile
/// and drops it in single-profile mode. One-cell rows therefore rendered an
/// empty table for `metrics get-labels -o text`: every label was skipped.
#[test]
fn labels_text_rows_keep_the_label_after_the_profile_cell() {
    let labels = vec![
        ("default".to_string(), "__name__".to_string()),
        ("default".to_string(), "job".to_string()),
    ];
    let rows = labels_text_rows(&labels);
    assert_eq!(rows[0], vec!["default", "__name__"]);

    let single = render::format_table(&["Label"], rows.clone(), false);
    assert!(
        single.contains("__name__") && single.contains("job"),
        "{single}"
    );
    assert!(!single.contains("Profile"), "{single}");

    let multi = render::format_table(&["Label"], rows, true);
    assert!(multi.contains("Profile") && multi.contains("default") && multi.contains("job"));
}

// ── instant_samples_to_toon_rows (multi-profile) ──────────────────────────────

#[test]
fn empty_input_returns_empty_vec() {
    let rows = instant_samples_to_toon_rows(&[], true);
    assert!(rows.is_empty());
}

#[test]
fn single_sample_single_label_with_profile() {
    let sample = make_instant_row(&[("job", "prometheus")], "1", Some("default"));
    let rows = instant_samples_to_toon_rows(&[sample], true);

    assert_eq!(rows.len(), 1);
    let obj = rows[0].as_object().unwrap();
    assert_eq!(obj["job"], json!("prometheus"));
    assert_eq!(obj["value"], json!("1"));
    assert_eq!(obj["profile"], json!("default"));
    assert!(!obj.contains_key("timestamp"));
}

#[test]
fn single_sample_multiple_labels_with_profile() {
    let sample = make_instant_row(
        &[("job", "node"), ("instance", "host:9100")],
        "42",
        Some("p1"),
    );
    let rows = instant_samples_to_toon_rows(&[sample], true);

    let obj = rows[0].as_object().unwrap();
    // Metric label keys come first sorted alphabetically, then "profile", then "value".
    let keys: Vec<&str> = obj.keys().map(String::as_str).collect();
    assert_eq!(keys, vec!["instance", "job", "profile", "value"]);
    assert_eq!(obj["instance"], json!("host:9100"));
    assert_eq!(obj["job"], json!("node"));
    assert_eq!(obj["value"], json!("42"));
}

#[test]
fn multiple_samples_same_labels_produce_uniform_rows_with_profile() {
    let samples = vec![
        make_instant_row(&[("job", "a"), ("instance", "h1")], "1", Some("default")),
        make_instant_row(&[("job", "b"), ("instance", "h2")], "2", Some("default")),
    ];
    let rows = instant_samples_to_toon_rows(&samples, true);

    assert_eq!(rows.len(), 2);
    for row in &rows {
        let keys: Vec<&str> = row
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        // instance, job, profile, value
        assert_eq!(keys.len(), 4);
    }
    assert_eq!(rows[0].as_object().unwrap()["value"], json!("1"));
    assert_eq!(rows[1].as_object().unwrap()["value"], json!("2"));
}

#[test]
fn multiple_samples_differing_labels_padded_with_empty_string_with_profile() {
    // One sample has an extra label "pod" that the other lacks.
    let samples = vec![
        make_instant_row(&[("job", "a")], "1", Some("default")),
        make_instant_row(&[("job", "b"), ("pod", "p1")], "2", Some("default")),
    ];
    let rows = instant_samples_to_toon_rows(&samples, true);

    assert_eq!(rows.len(), 2);

    let r0 = rows[0].as_object().unwrap();
    let r1 = rows[1].as_object().unwrap();

    // Both rows must carry the full key set: job, pod (metric labels sorted), then profile, value.
    assert_eq!(
        r0.keys().map(String::as_str).collect::<Vec<_>>(),
        vec!["job", "pod", "profile", "value"]
    );
    assert_eq!(
        r1.keys().map(String::as_str).collect::<Vec<_>>(),
        vec!["job", "pod", "profile", "value"]
    );

    // Missing label is filled with an empty string so toon can render a table.
    assert_eq!(r0["pod"], json!(""));
    assert_eq!(r1["pod"], json!("p1"));
}

#[test]
fn label_keys_are_sorted_alphabetically_before_profile_and_value() {
    let sample = make_instant_row(
        &[("zzz", "z"), ("aaa", "a"), ("mmm", "m")],
        "0",
        Some("default"),
    );
    let rows = instant_samples_to_toon_rows(&[sample], true);

    let keys: Vec<&str> = rows[0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    // Metric label keys sorted first, then "profile", then "value" last.
    assert_eq!(keys, vec!["aaa", "mmm", "zzz", "profile", "value"]);
}

#[test]
fn value_column_is_always_last_with_profile() {
    let sample = make_instant_row(&[("a", "1"), ("z", "2")], "99", Some("default"));
    let rows = instant_samples_to_toon_rows(&[sample], true);
    let keys: Vec<&str> = rows[0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys.last(), Some(&"value"));
}

#[test]
fn multi_profile_samples_carry_distinct_profile_values() {
    let samples = vec![
        make_instant_row(&[("job", "api")], "1", Some("prod")),
        make_instant_row(&[("job", "api")], "2", Some("staging")),
    ];
    let rows = instant_samples_to_toon_rows(&samples, true);

    assert_eq!(rows[0].as_object().unwrap()["profile"], json!("prod"));
    assert_eq!(rows[1].as_object().unwrap()["profile"], json!("staging"));
}

// ── instant_samples_to_toon_rows (single-profile, no profile column) ──────────

#[test]
fn single_profile_sample_omits_profile_column() {
    let sample = make_instant_row(&[("job", "prometheus")], "1", None);
    let rows = instant_samples_to_toon_rows(&[sample], false);

    assert_eq!(rows.len(), 1);
    let obj = rows[0].as_object().unwrap();
    assert_eq!(obj["job"], json!("prometheus"));
    assert_eq!(obj["value"], json!("1"));
    assert!(!obj.contains_key("profile"));
}

#[test]
fn single_profile_multiple_labels_omits_profile_column() {
    let sample = make_instant_row(&[("job", "node"), ("instance", "host:9100")], "42", None);
    let rows = instant_samples_to_toon_rows(&[sample], false);

    let obj = rows[0].as_object().unwrap();
    // Metric label keys sorted alphabetically, then "value". No "profile".
    let keys: Vec<&str> = obj.keys().map(String::as_str).collect();
    assert_eq!(keys, vec!["instance", "job", "value"]);
    assert!(!obj.contains_key("profile"));
}

#[test]
fn single_profile_value_column_is_always_last() {
    let sample = make_instant_row(&[("a", "1"), ("z", "2")], "99", None);
    let rows = instant_samples_to_toon_rows(&[sample], false);
    let keys: Vec<&str> = rows[0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys.last(), Some(&"value"));
    assert!(!keys.contains(&"profile"));
}

// ── range_samples_to_toon_rows ────────────────────────────────────────────────

/// Build a tagged JSON row that range_samples_to_toon_rows expects.
fn make_range_row(metric: &[(&str, &str)], values: &[(u64, &str)], profile: Option<&str>) -> Value {
    let metric_obj: serde_json::Map<String, Value> = metric
        .iter()
        .map(|(k, v)| (k.to_string(), json!(v)))
        .collect();
    let values_arr: Vec<Value> = values.iter().map(|(ts, val)| json!([ts, val])).collect();
    let mut row = json!({
        "metric": metric_obj,
        "values": values_arr,
    });
    if let Some(p) = profile {
        if let Value::Object(ref mut m) = row {
            m.insert("profile".to_string(), json!(p));
        }
    }
    row
}

#[test]
fn range_empty_input_returns_empty_vec() {
    let rows = range_samples_to_toon_rows(&[], false);
    assert!(rows.is_empty());
}

#[test]
fn range_single_series_single_point() {
    // 1 series, 1 point → 1 row; timestamp becomes a column header containing the value.
    let sample = make_range_row(&[("job", "api")], &[(1_719_014_400, "42")], None);
    let rows = range_samples_to_toon_rows(&[sample], false);

    assert_eq!(rows.len(), 1);
    let obj = rows[0].as_object().unwrap();
    assert_eq!(obj["job"], json!("api"));
    // The timestamp column key is the ISO string.
    assert_eq!(obj["2024-06-22T00:00:00Z"], json!("42"));
    // No separate "timestamp" or "value" columns.
    assert!(!obj.contains_key("timestamp"));
    assert!(!obj.contains_key("value"));
}

#[test]
fn range_single_series_multiple_points() {
    // 1 series, 3 points → 1 row with 3 timestamp columns.
    let sample = make_range_row(
        &[("job", "api")],
        &[
            (1_719_014_400, "1"),
            (1_719_014_460, "2"),
            (1_719_014_520, "3"),
        ],
        None,
    );
    let rows = range_samples_to_toon_rows(&[sample], false);

    assert_eq!(rows.len(), 1);
    let obj = rows[0].as_object().unwrap();
    assert_eq!(obj["job"], json!("api"));
    assert_eq!(obj["2024-06-22T00:00:00Z"], json!("1"));
    assert_eq!(obj["2024-06-22T00:01:00Z"], json!("2"));
    assert_eq!(obj["2024-06-22T00:02:00Z"], json!("3"));
}

#[test]
fn range_multiple_series_same_timestamps() {
    // 2 series sharing the same timestamps → 2 rows with shared timestamp columns.
    let samples = vec![
        make_range_row(
            &[("job", "a")],
            &[(1_719_014_400, "10"), (1_719_014_460, "20")],
            None,
        ),
        make_range_row(
            &[("job", "b")],
            &[(1_719_014_400, "30"), (1_719_014_460, "40")],
            None,
        ),
    ];
    let rows = range_samples_to_toon_rows(&samples, false);

    assert_eq!(rows.len(), 2);
    let r0 = rows[0].as_object().unwrap();
    let r1 = rows[1].as_object().unwrap();
    assert_eq!(r0["job"], json!("a"));
    assert_eq!(r0["2024-06-22T00:00:00Z"], json!("10"));
    assert_eq!(r0["2024-06-22T00:01:00Z"], json!("20"));
    assert_eq!(r1["job"], json!("b"));
    assert_eq!(r1["2024-06-22T00:00:00Z"], json!("30"));
    assert_eq!(r1["2024-06-22T00:01:00Z"], json!("40"));
}

#[test]
fn range_multiple_series_differing_labels_padded() {
    let samples = vec![
        make_range_row(&[("job", "a")], &[(1_719_014_400, "1")], None),
        make_range_row(
            &[("job", "b"), ("pod", "p1")],
            &[(1_719_014_400, "2")],
            None,
        ),
    ];
    let rows = range_samples_to_toon_rows(&samples, false);

    assert_eq!(rows.len(), 2);
    // Missing label padded with empty string.
    assert_eq!(rows[0].as_object().unwrap()["pod"], json!(""));
    assert_eq!(rows[1].as_object().unwrap()["pod"], json!("p1"));
}

#[test]
fn range_sparse_timestamps_padded() {
    // Series 0 has T1+T2; Series 1 has only T1 → T2 padded with "" for series 1.
    let samples = vec![
        make_range_row(
            &[("job", "a")],
            &[(1_719_014_400, "1"), (1_719_014_460, "2")],
            None,
        ),
        make_range_row(&[("job", "b")], &[(1_719_014_400, "3")], None),
    ];
    let rows = range_samples_to_toon_rows(&samples, false);

    assert_eq!(rows.len(), 2);
    // Series b is missing the second timestamp.
    assert_eq!(
        rows[1].as_object().unwrap()["2024-06-22T00:01:00Z"],
        json!("")
    );
}

#[test]
fn range_label_keys_sorted_alphabetically() {
    let sample = make_range_row(
        &[("zzz", "z"), ("aaa", "a"), ("mmm", "m")],
        &[(1_719_014_400, "0")],
        None,
    );
    let rows = range_samples_to_toon_rows(&[sample], false);
    let keys: Vec<&str> = rows[0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    // Sorted label keys first, then the timestamp column.
    assert_eq!(keys, vec!["aaa", "mmm", "zzz", "2024-06-22T00:00:00Z"]);
}

#[test]
fn range_timestamp_is_iso8601() {
    // 1719014400 == 2024-06-22T00:00:00Z — verifies epoch→ISO conversion.
    let sample = make_range_row(&[("job", "x")], &[(1_719_014_400, "1")], None);
    let rows = range_samples_to_toon_rows(&[sample], false);
    let keys: Vec<&str> = rows[0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert!(keys.contains(&"2024-06-22T00:00:00Z"));
}

#[test]
fn range_with_profile_column() {
    let sample = make_range_row(&[("job", "api")], &[(1_719_014_400, "1")], Some("prod"));
    let rows = range_samples_to_toon_rows(&[sample], true);
    let obj = rows[0].as_object().unwrap();
    assert_eq!(obj["profile"], json!("prod"));
    // profile appears between label keys and timestamp columns.
    let keys: Vec<&str> = obj.keys().map(String::as_str).collect();
    assert_eq!(keys, vec!["job", "profile", "2024-06-22T00:00:00Z"]);
}

#[test]
fn range_without_profile_column() {
    let sample = make_range_row(&[("job", "api")], &[(1_719_014_400, "1")], None);
    let rows = range_samples_to_toon_rows(&[sample], false);
    let obj = rows[0].as_object().unwrap();
    assert!(!obj.contains_key("profile"));
}

#[test]
fn range_column_order() {
    // Full column order: sorted labels → profile → timestamps.
    let sample = make_range_row(
        &[("job", "api"), ("instance", "h1")],
        &[(1_719_014_400, "1"), (1_719_014_460, "2")],
        Some("prod"),
    );
    let rows = range_samples_to_toon_rows(&[sample], true);
    let keys: Vec<&str> = rows[0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        vec![
            "instance",
            "job",
            "profile",
            "2024-06-22T00:00:00Z",
            "2024-06-22T00:01:00Z"
        ]
    );
}

// ── join guard ────────────────────────────────────────────────────────────────

fn or_branches(n: usize) -> String {
    (0..n)
        .map(|i| format!("label_replace(count(count by (l{i}) (x{{job=\"a\"}})), \"label\", \"l{i}\", \"\", \"\")"))
        .collect::<Vec<_>>()
        .join("\nor ")
}

#[test]
fn count_joins_counts_or_outside_filters_strings_and_comments() {
    for (expr, joins) in [
        ("a or b", 1),
        ("a OR b Or c", 2),
        ("(a)or(b)", 1),
        ("sum by (job) (a or (b or c)) > 0", 2),
        ("a # one or two\nor b", 1),
        ("or_something + x{a=\"b or c\"}", 0),
        ("x{a=\"b\" or c=\"d\" or e=\"f\"}", 0),
        ("x{route=\"/a/{id}\" or b=\"}\"} or y", 1),
        ("label_replace(x, \"l\", 'a or b', \"s\", `c or d`)", 0),
    ] {
        assert_eq!(count_joins(expr), joins, "{expr}");
    }
    assert_eq!(count_joins(&or_branches(40)), 39);
}

#[test]
fn an_or_right_after_a_label_filter_is_counted() {
    let expr = (0..40)
        .map(|i| format!("metric_{i}{{}}"))
        .collect::<Vec<_>>()
        .join("or ");
    assert_eq!(count_joins(&expr), 39);
    assert!(refuse_many_joins(&expr, false, true).is_err());
    assert_eq!(count_joins("a{}or{}b"), 1);
}

#[test]
fn refuse_many_joins_only_above_the_limit() {
    assert!(refuse_many_joins("sum(rate(e[5m])) or vector(0)", false, true).is_ok());
    assert!(refuse_many_joins(&or_branches(MAX_JOINS + 1), false, true).is_ok());
    let expr = or_branches(MAX_JOINS + 2);
    let agent = refuse_many_joins(&expr, false, true)
        .unwrap_err()
        .to_string();
    assert!(
        agent.contains("joins 12 sub-queries") && !agent.contains("--yes"),
        "{agent}"
    );
    let person = refuse_many_joins(&expr, false, false)
        .unwrap_err()
        .to_string();
    assert!(person.contains("--yes"), "{person}");
    assert!(refuse_many_joins(&expr, true, true).is_ok());
}

// ── raw_samples_to_toon_rows (instant query of a range selector) ──────────────

#[test]
fn raw_samples_give_one_row_per_sample_with_milliseconds() {
    // Two samples of series "a" lie within the same second.
    let mut a = make_range_row(&[("job", "a")], &[], Some("prod"));
    a["values"] = json!([[1_719_014_400.123, "1"], [1_719_014_400.623, "2"]]);
    let b = make_range_row(
        &[("job", "b"), ("pod", "p1")],
        &[(1_719_014_401, "3")],
        Some("staging"),
    );

    let rows = raw_samples_to_toon_rows(&[a, b], true);

    assert_eq!(
        rows,
        vec![
            json!({"job": "a", "pod": "", "profile": "prod", "timestamp": "2024-06-22T00:00:00.123Z", "value": "1"}),
            json!({"job": "a", "pod": "", "profile": "prod", "timestamp": "2024-06-22T00:00:00.623Z", "value": "2"}),
            json!({"job": "b", "pod": "p1", "profile": "staging", "timestamp": "2024-06-22T00:00:01Z", "value": "3"}),
        ]
    );
    let keys: Vec<&String> = rows[0].as_object().unwrap().keys().collect();
    assert_eq!(keys, vec!["job", "pod", "profile", "timestamp", "value"]);
}

#[test]
fn raw_samples_preserve_labels_that_collide_with_output_columns() {
    let a = make_range_row(
        &[("timestamp", "a"), ("value", "v"), ("profile", "p")],
        &[(0, "1")],
        Some("prod"),
    );
    let b = make_range_row(
        &[("timestamp", "b"), ("label_timestamp", "existing")],
        &[(0, "1")],
        Some("prod"),
    );

    let rows = raw_samples_to_toon_rows(&[a, b], true);
    assert_eq!(rows[0]["label_label_timestamp"], "a");
    assert_eq!(rows[1]["label_label_timestamp"], "b");
    assert_eq!(rows[0]["label_timestamp"], "");
    assert_eq!(rows[1]["label_timestamp"], "existing");
    assert_eq!(rows[0]["label_profile"], "p");
    assert_eq!(rows[0]["profile"], "prod");
    assert_eq!(rows[0]["label_value"], "v");
    assert_eq!(rows[0]["value"], "1");
    assert_eq!(rows[0]["timestamp"], "1970-01-01T00:00:00Z");
}

#[test]
fn raw_samples_omit_profile_column_for_a_single_profile() {
    let series = make_range_row(&[("job", "a")], &[(1_719_014_400, "1")], None);
    let rows = raw_samples_to_toon_rows(&[series], false);
    assert_eq!(
        rows,
        vec![json!({"job": "a", "timestamp": "2024-06-22T00:00:00Z", "value": "1"})]
    );
}
