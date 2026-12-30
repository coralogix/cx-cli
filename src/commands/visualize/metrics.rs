use std::collections::{BTreeMap, HashMap};

use anyhow::{bail, Result};
use chrono::{DateTime, Utc};

use super::autochart::x_labels;
use super::draw::fmt_num;
use super::range::{self, api_time, TimeRange};
use super::view::{Language, QueryInfo, Series, Tone, View, Widget};
use crate::commands::metrics::api::{
    MetricInstantSample, MetricRangeSeries, MetricsApi, PromQueryInstantResponse,
    PromQueryInstantResult, PromQueryRangeResponse,
};
use crate::console_url::metrics_explorer_url;
use crate::execution::ExecutionTarget;

const MAX_SERIES: usize = 8;

/// `step` is the user's `--step`; without it the range picks one.
pub async fn build(
    t: &ExecutionTarget,
    expr: &str,
    range: &TimeRange,
    step: Option<(u64, String)>,
) -> Result<View> {
    let (step_ms, step) = step.unwrap_or_else(|| range::bucket(range));
    let resp = MetricsApi::new(&t.client)
        .query_range(expr, &api_time(range.start), &api_time(range.end), &step)
        .await?;
    if resp.status != "success" {
        bail!("Query returned non-success status: {}", resp.status);
    }
    let widget = widget_at(expr, &resp, range, step_ms);
    let total = resp.data.result.len();
    let mut footer = vec![format!("step {step} · {total} series")];
    if matches!(widget, Widget::Line { .. }) {
        footer.extend(more_series(total));
    }
    let url = t.console_base().await.map(|base| {
        metrics_explorer_url(
            &base,
            expr,
            range.start.timestamp_millis(),
            range.end.timestamp_millis(),
        )
    });
    Ok(View {
        title: "Metrics".into(),
        subtitle: None,
        range: range::to_info(range),
        query: Some(QueryInfo {
            language: Language::PromQL,
            text: expr.into(),
        }),
        widgets: vec![widget.into()],
        footer,
        url,
        warnings: vec![],
    })
}

pub fn to_widget(expr: &str, resp: &PromQueryRangeResponse, range: &TimeRange) -> Widget {
    widget_at(expr, resp, range, range::bucket(range).0)
}

fn widget_at(expr: &str, resp: &PromQueryRangeResponse, range: &TimeRange, step_ms: u64) -> Widget {
    let all = &resp.data.result;
    if all.is_empty() {
        return Widget::Placeholder {
            title: "Value over time".into(),
            reason: "No data in this time range.".into(),
            url: None,
        };
    }
    let step_ms = step_ms.max(1) as i64;
    let start_ms = range.start.timestamp_millis();
    let cols = ((range.end.timestamp_millis() - start_ms) / step_ms + 1).max(1) as usize;
    let grid: Vec<Vec<Option<f64>>> = all
        .iter()
        .map(|s| points(s, start_ms, step_ms, cols))
        .collect();
    let times: Vec<DateTime<Utc>> = (0..cols as i64)
        .filter_map(|i| DateTime::from_timestamp_millis(start_ms + i * step_ms))
        .collect();
    let labels = x_labels(&times, range);

    if all.iter().all(|s| s.metric.contains_key("le")) {
        // Summing across other labels would draw `sum by (le)`, not the query.
        if all
            .iter()
            .any(|s| s.metric.keys().any(|k| k != "le" && k != "__name__"))
        {
            return Widget::Placeholder {
                title: "Buckets over time".into(),
                reason: "Buckets with more labels than le are not drawn; use sum by (le).".into(),
                url: None,
            };
        }
        return heatmap("Buckets over time".into(), labels, all, &grid);
    }
    if let ([_], [p]) = (&grid[..], &grid[0].iter().flatten().collect::<Vec<_>>()[..]) {
        return Widget::Stat {
            title: "Value".into(),
            value: fmt_num(**p),
            tone: Tone::Total,
            sub: None,
        };
    }
    let multi = all.len() > 1;
    // The header shows the query, so the title names only the group labels.
    let keys: std::collections::BTreeSet<&str> = all
        .iter()
        .flat_map(|s| s.metric.keys().map(String::as_str))
        .filter(|k| *k != "__name__")
        .collect();
    let title = match keys.into_iter().collect::<Vec<_>>().join(", ") {
        k if k.is_empty() => "Value over time".to_string(),
        k => format!("Value by {k} over time"),
    };
    Widget::Line {
        title,
        x_labels: labels,
        unit: unit(expr),
        series: all
            .iter()
            .zip(grid)
            .take(MAX_SERIES)
            .enumerate()
            .map(|(i, (s, points))| Series {
                name: series_name(&s.metric, &cut(expr)),
                tone: if multi {
                    Tone::Series(i as u8)
                } else {
                    Tone::Total
                },
                points,
                dashed: false,
            })
            .collect(),
    }
}

/// The samples of an instant query. A chart of it needs one value per series.
pub(super) fn instant_samples(resp: &PromQueryInstantResponse) -> Result<&[MetricInstantSample]> {
    match &resp.data.result {
        PromQueryInstantResult::Vector(samples) => Ok(samples),
        PromQueryInstantResult::Matrix(_) => {
            bail!("The query returns a range vector (raw samples), which cannot be drawn")
        }
    }
}

pub(super) fn more_series(total: usize) -> Option<String> {
    (total > MAX_SERIES).then(|| format!("+{} more series not drawn", total - MAX_SERIES))
}

/// Samples on the step grid; NaN and infinite values become gaps.
fn points(s: &MetricRangeSeries, start_ms: i64, step_ms: i64, cols: usize) -> Vec<Option<f64>> {
    let mut out = vec![None; cols];
    for [ts, v] in &s.values {
        let (Some(ts), Some(v)) = (
            ts.as_f64(),
            v.as_str()
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|v| v.is_finite()),
        ) else {
            continue;
        };
        let i = (((ts * 1000.0) as i64 - start_ms) as f64 / step_ms as f64).round() as i64;
        if (0..cols as i64).contains(&i) {
            out[i as usize] = Some(v);
        }
    }
    out
}

fn heatmap(
    title: String,
    x_labels: Vec<String>,
    all: &[MetricRangeSeries],
    grid: &[Vec<Option<f64>>],
) -> Widget {
    let mut by_le: BTreeMap<(bool, u64), (String, Vec<f64>)> = BTreeMap::new();
    for (s, g) in all.iter().zip(grid) {
        let le = &s.metric["le"];
        let n = le.parse::<f64>().unwrap_or(f64::INFINITY);
        // Non-negative floats order the same as their bits.
        let e = by_le
            .entry((n.is_infinite(), n.max(0.0).to_bits()))
            .or_insert_with(|| (le.clone(), vec![0.0; g.len()]));
        for (a, b) in e.1.iter_mut().zip(g) {
            *a += b.unwrap_or(0.0);
        }
    }
    let mut prev: Option<Vec<f64>> = None;
    let mut rows: Vec<(String, Vec<f64>)> = Vec::new();
    for (_, (label, cum)) in by_le {
        let cells = match &prev {
            Some(p) => cum.iter().zip(p).map(|(c, p)| (c - p).max(0.0)).collect(),
            None => cum.clone(),
        };
        prev = Some(cum);
        rows.push((label, cells));
    }
    rows.reverse();
    Widget::Heatmap {
        title,
        x_labels,
        row_labels: rows.iter().map(|r| r.0.clone()).collect(),
        cells: rows.into_iter().map(|r| r.1).collect(),
    }
}

/// `v` for one label, `k=v,…` for several, `empty` for none.
pub(super) fn series_name(metric: &HashMap<String, String>, empty: &str) -> String {
    let mut labels: Vec<_> = metric.iter().filter(|(k, _)| *k != "__name__").collect();
    labels.sort();
    match labels[..] {
        [] => empty.to_string(),
        [(_, v)] => v.clone(),
        _ => labels
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(","),
    }
}

/// The unit of a quantile or a plain gauge; a rate, increase or count of `x_seconds` is not in seconds.
fn unit(expr: &str) -> Option<String> {
    let unit = if expr.contains("_seconds") {
        "s"
    } else if expr.contains("_bytes") {
        "B"
    } else {
        return None;
    };
    let quantile = expr.trim_start().starts_with("histogram_quantile(");
    let counted = ["rate(", "increase(", "count"]
        .iter()
        .any(|w| expr.contains(w));
    (quantile || !counted).then(|| unit.to_string())
}

fn cut(expr: &str) -> String {
    let one_line = expr.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() > 40 {
        format!("{}…", one_line.chars().take(39).collect::<String>())
    } else {
        one_line
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use serde_json::{json, Value};

    fn range() -> TimeRange {
        let now = Utc.with_ymd_and_hms(2026, 12, 16, 10, 0, 0).unwrap();
        range::resolve("2026-12-16T09:00:00Z", "2026-12-16T10:00:00Z", now).unwrap()
    }

    // 09:00 UTC in seconds.
    const T0: i64 = 1_797_411_600;

    fn resp(series: Vec<Value>) -> PromQueryRangeResponse {
        serde_json::from_value(json!({
            "status": "success",
            "data": {"resultType": "matrix", "result": series}
        }))
        .unwrap()
    }

    fn s(labels: Value, vals: &[(i64, &str)]) -> Value {
        let values: Vec<_> = vals.iter().map(|(t, v)| json!([T0 + t * 60, v])).collect();
        json!({"metric": labels, "values": values})
    }

    #[test]
    fn range_query_is_line_with_names() {
        let r = resp(vec![
            s(json!({"service": "checkout"}), &[(0, "1"), (1, "2")]),
            s(json!({"b": "2", "a": "1"}), &[(0, "3")]),
            s(json!({"__name__": "up"}), &[(0, "3")]),
        ]);
        let Widget::Line {
            series,
            unit,
            title,
            ..
        } = to_widget("rate(x_seconds_count[5m])", &r, &range())
        else {
            panic!("not line")
        };
        let names: Vec<_> = series.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["checkout", "a=1,b=2", "rate(x_seconds_count[5m])"]);
        assert_eq!(series[0].points[..3], [Some(1.0), Some(2.0), None]);
        assert_eq!(unit, None);
        assert_eq!(title, "Value by a, b, service over time");
        let one = resp(vec![s(json!({}), &[(0, "1"), (1, "2")])]);
        let Widget::Line { title, .. } = to_widget("sum(x)", &one, &range()) else {
            panic!("not line")
        };
        assert_eq!(title, "Value over time");
    }

    #[test]
    fn unit_only_for_quantiles_and_plain_gauges() {
        assert_eq!(unit("rate(x_seconds_count[5m])"), None);
        assert_eq!(unit("sum(rate(cpu_seconds_total[5m]))"), None);
        assert_eq!(unit("increase(x_bytes_total[1h])"), None);
        let q = "histogram_quantile(0.9, sum(rate(x_seconds_bucket[5m])) by (le))";
        assert_eq!(unit(q).as_deref(), Some("s"));
        assert_eq!(unit("avg(memory_bytes)").as_deref(), Some("B"));
    }

    #[test]
    fn buckets_with_extra_labels_are_not_a_heatmap() {
        let r = resp(vec![
            s(json!({"le": "1", "pod": "a"}), &[(0, "1")]),
            s(json!({"le": "1", "pod": "b"}), &[(0, "2")]),
        ]);
        assert!(matches!(
            to_widget("x_bucket", &r, &range()),
            Widget::Placeholder { .. }
        ));
    }

    #[test]
    fn single_point_is_stat() {
        let r = resp(vec![s(json!({}), &[(0, "12380")])]);
        let Widget::Stat { value, title, .. } = to_widget("count(up)", &r, &range()) else {
            panic!("not stat")
        };
        assert_eq!(value, "12380");
        assert_eq!(title, "Value");
    }

    #[test]
    fn le_buckets_are_heatmap_decumulated() {
        let r = resp(vec![
            s(json!({"le": "+Inf"}), &[(0, "10"), (1, "10")]),
            s(json!({"le": "0.5"}), &[(0, "4"), (1, "2")]),
            s(json!({"le": "0.1"}), &[(0, "1"), (1, "3")]),
        ]);
        let Widget::Heatmap {
            row_labels,
            cells,
            title,
            ..
        } = to_widget("x_bucket", &r, &range())
        else {
            panic!("not heatmap")
        };
        assert_eq!(row_labels, ["+Inf", "0.5", "0.1"]);
        assert_eq!(title, "Buckets over time");
        assert_eq!(cells[0][..2], [6.0, 8.0]);
        assert_eq!(cells[1][..2], [3.0, 0.0]);
        assert_eq!(cells[2][..2], [1.0, 3.0]);
    }

    #[test]
    fn nan_values_skipped() {
        let r = resp(vec![
            s(
                json!({"a": "1"}),
                &[(0, "NaN"), (1, "+Inf"), (2, "-Inf"), (3, "-2")],
            ),
            s(json!({"a": "2"}), &[(0, "1")]),
        ]);
        let Widget::Line { series, .. } = to_widget("x", &r, &range()) else {
            panic!("not line")
        };
        assert_eq!(series[0].points[..5], [None, None, None, Some(-2.0), None]);
    }

    #[test]
    fn more_than_8_series_are_cut() {
        let all: Vec<_> = (0..10)
            .map(|i| s(json!({"n": i.to_string()}), &[(0, "1"), (1, "2")]))
            .collect();
        let Widget::Line { series, .. } = to_widget("x", &resp(all), &range()) else {
            panic!("not line")
        };
        assert_eq!(series.len(), 8);
    }

    #[test]
    fn empty_result_is_placeholder() {
        let w = to_widget("x", &resp(vec![]), &range());
        assert!(
            matches!(w, Widget::Placeholder { reason, .. } if reason == "No data in this time range.")
        );
    }
    #[test]
    fn le_labels_order_numerically() {
        let r = resp(vec![
            s(json!({"le": "10"}), &[(0, "5")]),
            s(json!({"le": "2"}), &[(0, "1")]),
            s(json!({"le": "+Inf"}), &[(0, "5")]),
        ]);
        let Widget::Heatmap { row_labels, .. } = to_widget("x_bucket", &r, &range()) else {
            panic!("not heatmap")
        };
        assert_eq!(row_labels, ["+Inf", "10", "2"]);
    }

    #[test]
    fn single_nan_point_is_not_stat() {
        let r = resp(vec![s(json!({}), &[(0, "NaN")])]);
        assert!(!matches!(to_widget("x", &r, &range()), Widget::Stat { .. }));
    }

    #[test]
    fn hidden_series_footer() {
        assert_eq!(more_series(10), Some("+2 more series not drawn".into()));
        assert_eq!(more_series(8), None);
    }
}
