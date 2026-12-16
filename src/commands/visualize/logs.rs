use anyhow::Result;
use serde_json::Value;

use super::autochart::{auto_widget, parse_time, x_labels};
use super::draw::grouped;
use super::range::{self, api_time, Grid, TimeRange};
use super::view::{
    push_unique, too_many_rows, truncated, Cell, Column, Language, QueryInfo, Tone, View, Widget,
};
use crate::commands::dataprime::api::{extract_field, is_aggregation_query, DataprimeApi};
use crate::console_url::explore_query_url;
use crate::execution::ExecutionTarget;
use crate::Tier;

const HIST_TITLE: &str = "Logs over time by severity";
const TABLE_TITLE: &str = "Latest logs";
const ROW_LIMIT: u32 = 100;
const AGG_LIMIT: u32 = 2000;
const SEVERITIES: [(&str, Tone); 6] = [
    ("Debug", Tone::Debug),
    ("Verbose", Tone::Debug),
    ("Info", Tone::Info),
    ("Warning", Tone::Warning),
    ("Error", Tone::Error),
    ("Critical", Tone::Critical),
];

pub async fn build(
    t: &ExecutionTarget,
    query: &str,
    tier: Option<Tier>,
    range: &TimeRange,
    strict: bool,
) -> Result<View> {
    let text = if query.trim_start().starts_with("source ") {
        query.trim().to_string()
    } else {
        format!("source logs | {query}")
    };
    let shown = QueryInfo {
        language: Language::DataPrime,
        text,
    };
    build_with(t, query, shown, "Logs", tier, range, strict).await
}

/// Runs `query` (DataPrime, default source logs) and draws it; `shown` is the header query.
pub async fn build_with(
    t: &ExecutionTarget,
    query: &str,
    shown: QueryInfo,
    title: &str,
    tier: Option<Tier>,
    range: &TimeRange,
    strict: bool,
) -> Result<View> {
    let tier = tier.unwrap_or(t.cfg.default_tier);
    let (start, end) = (api_time(range.start), api_time(range.end));
    let api = DataprimeApi::new(&t.client)
        .with_silent_warnings()
        .with_strict_fields_validation(strict);
    let mut warnings = Vec::new();
    let (widgets, footer) = if is_aggregation_query(query) {
        let res = api
            .query_generic(query, &start, &end, AGG_LIMIT, tier, "logs")
            .await?;
        let (widget, note) = match truncated(&res.raw_results, &res.warnings, AGG_LIMIT) {
            true => (too_many_rows("Results"), None),
            false => auto_widget(query, &res.raw_results, range),
        };
        warnings = res.warnings;
        (vec![widget.into()], note.into_iter().collect())
    } else {
        let (bucket_ms, interval) = range::bucket(range);
        let hist_query = format!(
            "{query} | groupby roundTime($m.timestamp, {interval}) as t, $m.severity as s aggregate count() as n"
        );
        // Without an order the API returns the oldest rows first.
        let rows_query = format!("{query} | orderby $m.timestamp desc");
        let (hist, rows) = futures::try_join!(
            api.query_generic(&hist_query, &start, &end, AGG_LIMIT, tier, "logs"),
            api.query_generic(&rows_query, &start, &end, ROW_LIMIT, tier, "logs"),
        )?;
        let (histogram, total) = match truncated(&hist.raw_results, &hist.warnings, AGG_LIMIT) {
            true => (too_many_rows(HIST_TITLE), 0),
            false => histogram(&hist.raw_results, range, bucket_ms),
        };
        push_unique(
            &mut warnings,
            hist.warnings.into_iter().chain(rows.warnings),
        );
        let footer = if total > 0 {
            vec![format!("{} matches", grouped(&total.to_string()))]
        } else {
            vec![]
        };
        (
            vec![histogram.into(), table(&rows.raw_results).into()],
            footer,
        )
    };
    let url = t.console_base().await.map(|base| {
        explore_query_url(
            &base,
            &shown.text,
            "dataprime",
            "default/logs",
            range.start.timestamp_millis(),
            range.end.timestamp_millis(),
        )
    });
    Ok(View {
        title: title.into(),
        subtitle: None,
        range: range::to_info(range),
        query: Some(shown),
        widgets,
        footer,
        url,
        warnings,
    })
}

fn no_data(title: &str) -> Widget {
    Widget::Placeholder {
        title: title.into(),
        reason: "No data in this time range.".into(),
        url: None,
    }
}

/// Index into `SEVERITIES` from a name or a 1-6 code, given as a string or a number.
fn severity(v: &Value) -> Option<usize> {
    let s = match v {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    match s.parse::<f64>() {
        Ok(n) => (n.fract() == 0.0 && (1.0..=6.0).contains(&n)).then(|| n as usize - 1),
        Err(_) => SEVERITIES
            .iter()
            .position(|(name, _)| name.eq_ignore_ascii_case(&s)),
    }
}

fn histogram(rows: &[Value], range: &TimeRange, bucket_ms: u64) -> (Widget, u64) {
    let grid = Grid::new(range, bucket_ms);
    let mut cols = vec![[0.0f64; SEVERITIES.len()]; grid.count];
    let mut total = 0.0;
    for r in rows {
        let (Some(t), Some(s), Some(n)) = (
            r.get("t").and_then(parse_time),
            r.get("s").and_then(severity),
            r.get("n").and_then(Value::as_f64),
        ) else {
            continue;
        };
        cols[grid.index(t)][s] += n;
        total += n;
    }
    if total <= 0.0 {
        return (no_data(HIST_TITLE), 0);
    }
    let present: Vec<usize> = (0..SEVERITIES.len())
        .filter(|&s| cols.iter().any(|c| c[s] > 0.0))
        .collect();
    let widget = Widget::Histogram {
        title: HIST_TITLE.into(),
        x_labels: x_labels(&grid.times(), range),
        series: present
            .iter()
            .map(|&s| (SEVERITIES[s].0.to_string(), SEVERITIES[s].1))
            .collect(),
        columns: cols
            .iter()
            .map(|c| present.iter().map(|&s| c[s]).collect())
            .collect(),
    };
    (widget, total as u64)
}

fn table(rows: &[Value]) -> Widget {
    if rows.is_empty() {
        return no_data(TABLE_TITLE);
    }
    let col = |name: &str, width, grow| Column {
        name: name.into(),
        width,
        right: false,
        min_total_width: 0,
        grow,
    };
    Widget::Table {
        title: TABLE_TITLE.into(),
        columns: vec![
            col("Time", 8, false),
            col("Severity", 8, false),
            col("Subsystem", 20, false),
            col("Message", 0, true),
        ],
        rows: rows.iter().map(row_cells).collect(),
        total: Some(rows.len() as u64),
    }
}

fn plain(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn row_cells(r: &Value) -> Vec<Cell> {
    let time = r
        .pointer("/metadata/timestamp")
        .map_or_else(String::new, |v| {
            parse_time(v).map_or_else(
                || {
                    let s = plain(v);
                    s.get(11..19).unwrap_or(&s).to_string()
                },
                |t| t.format("%H:%M:%S").to_string(),
            )
        });
    let raw_sev = r.pointer("/metadata/severity");
    let sev = match raw_sev.and_then(severity) {
        Some(i) => Cell::new(SEVERITIES[i].0, Some(SEVERITIES[i].1)),
        None => Cell::new(raw_sev.map(plain).unwrap_or_default(), None),
    };
    let data = r.get("userData").unwrap_or(&Value::Null);
    let message = extract_field(data, &["message", "log", "body"]).unwrap_or_else(|| plain(data));
    vec![
        Cell::new(time, None),
        sev,
        Cell::new(
            extract_field(r, &["labels.subsystemname"]).unwrap_or_default(),
            None,
        ),
        Cell::new(message.replace(['\n', '\r'], " "), None),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn severity_accepts_names_and_codes() {
        assert_eq!(severity(&json!("WARNING")), Some(3));
        assert_eq!(severity(&json!("Error")), Some(4));
        assert_eq!(severity(&json!(6)), Some(5));
        assert_eq!(severity(&json!(3.0)), Some(2));
        assert_eq!(severity(&json!("3.0")), Some(2));
        assert_eq!(severity(&json!(3.5)), None);
        assert_eq!(severity(&json!("1")), Some(0));
        assert_eq!(severity(&json!(7)), None);
        assert_eq!(severity(&json!("nope")), None);
    }

    #[test]
    fn row_cells_use_otel_body_and_fall_back_to_json() {
        let row = |data: Value| {
            json!({"metadata": {"severity": "4", "timestamp": "2026-12-16T05:21:44.478123"},
                   "labels": {"subsystemname": "cart"}, "userData": data})
        };
        let c = row_cells(&row(json!({"body": "a\nb", "attributes": {}})));
        let texts: Vec<&str> = c.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["05:21:44", "Warning", "cart", "a b"]);
        assert_eq!(c[1].tone, Some(Tone::Warning));
        assert_eq!(row_cells(&row(json!({"x": 1})))[3].text, r#"{"x":1}"#);
    }
}
