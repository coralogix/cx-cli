use anyhow::Result;
use chrono::DateTime;
use serde_json::Value;

use super::autochart::{auto_widget, parse_time};
use super::draw::fmt_us;
use super::range::{self, api_time, TimeRange};
use super::view::{
    too_many_rows, truncated, Cell, Column, Language, QueryInfo, Tone, View, Widget,
};
use crate::commands::dataprime::api::{extract_field, is_aggregation_query, DataprimeApi};
use crate::console_url::explore_query_url;
use crate::execution::ExecutionTarget;
use crate::Tier;

const ROW_LIMIT: u32 = 100;
const AGG_LIMIT: u32 = 2000;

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
        format!("source spans | {query}")
    };
    let shown = QueryInfo {
        language: Language::DataPrime,
        text,
    };
    build_with(t, query, shown, "Spans", tier, range, strict).await
}

/// Runs `query` (DataPrime, default source spans) and draws it; `shown` is the header query.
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
    let (widgets, footer, warnings) = if is_aggregation_query(query) {
        let res = api
            .query_generic(query, &start, &end, AGG_LIMIT, tier, "spans")
            .await?;
        let (widget, note) = match truncated(&res.raw_results, &res.warnings, AGG_LIMIT) {
            true => (too_many_rows("Results"), None),
            false => auto_widget(query, &res.raw_results, range),
        };
        (
            vec![widget.into()],
            note.into_iter().collect(),
            res.warnings,
        )
    } else {
        // Without an order the API returns the oldest rows first.
        let rows_query = format!("{query} | orderby $m.timestamp desc");
        let res = api
            .query_generic(&rows_query, &start, &end, ROW_LIMIT, tier, "spans")
            .await?;
        let footer = footer(&res.raw_results);
        (vec![table(&res.raw_results).into()], footer, res.warnings)
    };
    let url = t.console_base().await.map(|base| {
        explore_query_url(
            &base,
            &shown.text,
            "dataprime",
            "default/spans",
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

fn footer(rows: &[Value]) -> Vec<String> {
    let Some(first) = rows.first() else {
        return vec![];
    };
    let n = rows.len();
    let count = if n as u32 >= ROW_LIMIT {
        format!("latest {n} spans")
    } else {
        format!("{n} span{}", if n == 1 { "" } else { "s" })
    };
    let mut lines = vec![format!("{count} · newest first")];
    if let Some(id) = trace_id(first) {
        lines.push(format!(
            "Waterfall of a trace  cx spans --trace {} -o visualize",
            prefix(&id)
        ));
    }
    lines
}

fn prefix(id: &str) -> String {
    id.chars().take(12).collect()
}

fn trace_id(r: &Value) -> Option<String> {
    extract_field(r, &["userData.traceID", "userData.trace_id"])
}

fn table(rows: &[Value]) -> Widget {
    if rows.is_empty() {
        return Widget::Placeholder {
            title: "Spans".into(),
            reason: "No data in this time range.".into(),
            url: None,
        };
    }
    let col = |name: &str, width, right, min_total_width| Column {
        name: name.into(),
        width,
        right,
        min_total_width,
        grow: matches!(name, "Service" | "Operation"),
    };
    Widget::Table {
        title: "Spans".into(),
        columns: vec![
            col("Trace ID", 12, false, 0),
            col("Timestamp", 12, false, 0),
            col("Service", 8, false, 0),
            col("Operation", 8, false, 0),
            col("Span kind", 10, false, 0),
            col("Duration", 8, true, 0),
            col("Status", 6, false, 0),
            col("Resource", 16, false, 100),
        ],
        rows: rows.iter().map(row_cells).collect(),
        total: Some(rows.len() as u64),
    }
}

/// Span tag keys contain dots, so `extract_field` cannot reach them.
fn tag(r: &Value, key: &str) -> Option<String> {
    let v = r.pointer("/userData/tags")?.get(key)?;
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

pub(crate) fn span_kind(kind: &str) -> String {
    let arrow = match kind.to_ascii_lowercase().as_str() {
        "server" => "Server ←",
        "client" => "Client →",
        "producer" => "Producer →",
        "consumer" => "Consumer ←",
        "internal" => "Internal ·",
        _ => return kind.to_string(),
    };
    arrow.into()
}

fn badge(text: &str, tone: Tone) -> Cell {
    Cell {
        text: text.into(),
        tone: Some(tone),
        badge: true,
    }
}

/// HTTP code first, then gRPC code, then the OTel status. Unknown values stay dim.
pub(crate) fn status(http: Option<&str>, grpc: Option<&str>, otel: Option<&str>) -> Cell {
    if let Some(c) = http {
        return match c.trim().chars().next() {
            Some('2') => badge(c, Tone::Ok),
            Some('4' | '5') => badge(c, Tone::Error),
            _ => Cell::new(c, Some(Tone::Dim)),
        };
    }
    if let Some(g) = grpc {
        return match g.trim() {
            "0" => badge("OK", Tone::Ok),
            n => badge(n, Tone::Error),
        };
    }
    match otel {
        Some(o) if o.eq_ignore_ascii_case("ok") => badge("OK", Tone::Ok),
        Some(o) if o.eq_ignore_ascii_case("error") => badge("ERR", Tone::Error),
        Some(o) => Cell::new(o, Some(Tone::Dim)),
        None => Cell::new("-", None),
    }
}

fn row_cells(r: &Value) -> Vec<Cell> {
    let ts = r
        .pointer("/metadata/timestampMillis")
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<i64>().ok())
        .and_then(DateTime::from_timestamp_millis)
        .or_else(|| r.pointer("/metadata/timestamp").and_then(parse_time))
        .map(|t| t.format("%H:%M:%S%.3f").to_string())
        .unwrap_or_default();
    let dash = |v: Option<String>| Cell::new(v.unwrap_or_else(|| "-".into()), None);
    let kind = tag(r, "span.kind").or_else(|| extract_field(r, &["userData.spanKind"]));
    let us = extract_field(r, &["userData.duration", "metadata.duration"])
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|f| f.is_finite() && *f >= 0.0)
        .map(|f| f as u64);
    let resource =
        tag_in_process(r, "cloud.platform").or_else(|| tag_in_process(r, "telemetry.sdk.name"));
    let st = tag(r, "http.status_code").or_else(|| tag(r, "http.response.status_code"));
    vec![
        dash(trace_id(r).map(|id| prefix(&id))),
        Cell::new(ts, None),
        dash(extract_field(
            r,
            &["labels.serviceName", "userData.process.serviceName"],
        )),
        dash(extract_field(
            r,
            &["labels.operationName", "userData.operationName"],
        )),
        dash(kind.map(|k| span_kind(&k))),
        dash(us.map(fmt_us)),
        status(
            st.as_deref(),
            tag(r, "rpc.grpc.status_code").as_deref(),
            tag(r, "otel.status_code").as_deref(),
        ),
        dash(resource),
    ]
}

fn tag_in_process(r: &Value, key: &str) -> Option<String> {
    r.pointer("/userData/process/tags")?
        .get(key)?
        .as_str()
        .map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row() -> Value {
        json!({
            "metadata": {"timestampMillis": "1797418809987", "duration": "59850"},
            "labels": {"serviceName": "cart", "operationName": "GET /cart"},
            "userData": {
                "traceID": "112291a540c0d345", "duration": 59850,
                "process": {"tags": {"telemetry.sdk.name": "opentelemetry"}},
                "tags": {"span.kind": "server", "http.status_code": "202"}
            }
        })
    }

    #[test]
    fn spans_table_has_trace_id_first() {
        let Widget::Table { columns, rows, .. } = table(&[row()]) else {
            panic!("table")
        };
        let names: Vec<&str> = columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Trace ID",
                "Timestamp",
                "Service",
                "Operation",
                "Span kind",
                "Duration",
                "Status",
                "Resource"
            ]
        );
        let texts: Vec<&str> = rows[0].iter().map(|c| c.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "112291a540c0",
                "11:00:09.987",
                "cart",
                "GET /cart",
                "Server ←",
                "59.85ms",
                "202",
                "opentelemetry"
            ]
        );
        assert_eq!(columns[7].min_total_width, 100);
        assert!(columns[5].right);
    }

    #[test]
    fn span_kind_arrows() {
        for (k, want) in [
            ("server", "Server ←"),
            ("CLIENT", "Client →"),
            ("producer", "Producer →"),
            ("consumer", "Consumer ←"),
            ("internal", "Internal ·"),
        ] {
            assert_eq!(span_kind(k), want);
        }
    }

    #[test]
    fn float_duration_strings_are_accepted() {
        let mut r = row();
        r["userData"]["duration"] = json!("59850.0");
        assert_eq!(row_cells(&r)[5].text, "59.85ms");
    }

    #[test]
    fn status_badges() {
        let tone = |h, g, o| status(h, g, o).tone;
        assert_eq!(tone(Some("202"), None, None), Some(Tone::Ok));
        assert_eq!(tone(Some("500"), None, None), Some(Tone::Error));
        assert_eq!(tone(Some("404"), None, None), Some(Tone::Error));
        assert_eq!(tone(Some("302"), None, None), Some(Tone::Dim));
        assert_eq!(tone(Some("101"), None, None), Some(Tone::Dim));
        assert_eq!(status(None, None, Some("ERROR")).text, "ERR");
        assert_eq!(tone(None, None, Some("ERROR")), Some(Tone::Error));
        assert_eq!(tone(None, None, Some("OK")), Some(Tone::Ok));
        let unset = status(None, None, Some("UNSET"));
        assert_eq!(
            (unset.text.as_str(), unset.tone, unset.badge),
            ("UNSET", Some(Tone::Dim), false)
        );
        assert_eq!(tone(None, None, Some("whatever")), Some(Tone::Dim));
        let ok = status(None, Some("0"), None);
        assert_eq!((ok.text.as_str(), ok.tone), ("OK", Some(Tone::Ok)));
        let bad = status(None, Some("14"), None);
        assert_eq!((bad.text.as_str(), bad.tone), ("14", Some(Tone::Error)));
        let none = status(None, None, None);
        assert_eq!(
            (none.text.as_str(), none.tone, none.badge),
            ("-", None, false)
        );
    }

    #[test]
    fn trace_id_cell_is_a_12_char_prefix_without_ellipsis() {
        let mut r = row();
        r["userData"]["traceID"] = json!("112291a540c0d34541e5d5af381a606a");
        let id = &row_cells(&r)[0].text;
        assert_eq!(id, "112291a540c0");
        assert!(!id.contains('…'));
        assert_eq!(
            footer(&[r])[1],
            "Waterfall of a trace  cx spans --trace 112291a540c0 -o visualize"
        );
    }

    #[test]
    fn footer_hints_first_trace_and_is_empty_without_rows() {
        assert_eq!(
            footer(&[row()]),
            [
                "1 span · newest first",
                "Waterfall of a trace  cx spans --trace 112291a540c0 -o visualize"
            ]
        );
        assert!(footer(&[]).is_empty());
    }
}
