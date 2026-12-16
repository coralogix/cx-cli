use anyhow::{bail, Result};
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde_json::Value;

use super::autochart::{parse_time, x_labels};
use super::case::priority_tone;
use super::draw::compact;
use super::metrics;
use super::range::{self, api_time, Grid, TimeRange};
use super::saved_view::{dp_escape, lucene_query};
use super::view::{
    too_many_rows, truncated, Item, Language, QueryInfo, Series, Span, Tone, View, Widget,
};
use crate::commands::alerts::api::AlertsApi;
use crate::commands::dataprime::api::DataprimeApi;
use crate::commands::metrics::api::MetricsApi;
use crate::console_url::alert_url;
use crate::error::CxError;
use crate::execution::ExecutionTarget;

const TYPE_PREFIX: &str = "ALERT_DEF_TYPE_";
const ROW_LIMIT: u32 = 2000;
const PATH_SEGMENT: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_');

/// The `alertDef` object by alert id, or by alert version id (case deep links carry one).
pub async fn fetch_def(t: &ExecutionTarget, id: &str) -> Result<Value> {
    let api = AlertsApi::new(&t.client);
    // The ID can come from a case deep link, so it is encoded for the URL path.
    let path_id = utf8_percent_encode(id, PATH_SEGMENT).to_string();
    let raw = match api.get(&path_id).await {
        Err(CxError::Api { status: 404, .. }) => api.get_by_version_id(&path_id).await?,
        other => other?,
    };
    match raw.get("alertDef") {
        Some(def) if def.is_object() => Ok(def.clone()),
        _ => bail!("alert '{id}' not found"),
    }
}

pub async fn build(t: &ExecutionTarget, id: &str, range: &TimeRange) -> Result<View> {
    let def = &fetch_def(t, id).await?;
    let url = t.console_base().await.map(|base| alert_url(&base, id));
    let (chart, warnings) = chart_inner(t, def, range, url.clone()).await?;
    let query = chart.query.clone();
    Ok(View {
        title: "Alert".into(),
        subtitle: None,
        range: range::to_info(range),
        query,
        widgets: vec![card(def, range).into(), chart],
        footer: vec![],
        url,
        warnings,
    })
}

fn props(def: &Value) -> &Value {
    def.get("alertDefProperties").unwrap_or(def)
}

fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// Most group lines drawn; the alert compares each group with the threshold.
const MAX_GROUPS: usize = 8;

/// The language, the query to run, the threshold and the DataPrime group fields, for alerts with
/// one query and one rule. Metric alerts with groups and several rules give None: one line would mislead.
pub fn alert_chart(def: &Value) -> Option<(Language, String, Option<f64>, Vec<String>)> {
    let p = props(def);
    let (key, kind) = match text(p, "type")? {
        "ALERT_DEF_TYPE_METRIC_THRESHOLD" => ("metricThreshold", Language::PromQL),
        "ALERT_DEF_TYPE_LOGS_THRESHOLD" | "ALERT_DEF_TYPE_LOGS_IMMEDIATE_OR_UNSPECIFIED" => {
            let key = if p.get("logsThreshold").is_some() {
                "logsThreshold"
            } else {
                "logsImmediate"
            };
            (key, Language::Lucene)
        }
        _ => return None,
    };
    let keys = group_keys(def);
    let cfg = p.get(key)?;
    let rules = cfg
        .get("rules")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    if rules > 1 || (kind == Language::PromQL && !keys.is_empty()) {
        return None;
    }
    let groups = keys
        .iter()
        .map(|k| group_field(k))
        .collect::<Option<Vec<_>>>()?;
    let run = if kind == Language::PromQL {
        text(cfg.get("metricFilter")?, "promql")?.to_string()
    } else {
        let simple = cfg.pointer("/logsFilter/simpleFilter")?;
        let q = text(simple, "luceneQuery")?;
        let filters = label_filters(simple.get("labelFilters"))?;
        format!("source logs | {}{filters}", lucene_query(q))
    };
    let threshold = cfg
        .pointer("/rules/0/condition/threshold")
        .and_then(Value::as_f64);
    Some((kind, run, threshold, groups))
}

/// The DataPrime field of an alert group key; None for a key we cannot map.
fn group_field(key: &str) -> Option<String> {
    match key.strip_prefix("coralogix.metadata.") {
        Some("applicationName") => Some("$l.applicationname".into()),
        Some("subsystemName") => Some("$l.subsystemname".into()),
        Some(_) => None,
        None => key
            .split('.')
            .all(|part| {
                !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            })
            .then(|| format!("$d.{key}")),
    }
}

fn group_keys(def: &Value) -> Vec<&str> {
    props(def)
        .get("groupByKeys")
        .and_then(Value::as_array)
        .map_or(vec![], |keys| {
            keys.iter().filter_map(Value::as_str).collect()
        })
}

/// ` | filter ...` for the label filters; None when a filter has a form we cannot map.
fn label_filters(filters: Option<&Value>) -> Option<String> {
    let mut parts = Vec::new();
    for (key, field) in [
        ("applicationName", "$l.applicationname"),
        ("subsystemName", "$l.subsystemname"),
        ("severities", "$m.severity"),
    ] {
        let Some(list) = filters.and_then(|f| f.get(key)).and_then(Value::as_array) else {
            continue;
        };
        let mut checks = Vec::new();
        for v in list {
            let v = v.as_str()?;
            checks.push(if key == "severities" {
                let name = v
                    .strip_prefix("LOG_SEVERITY_")
                    .or_else(|| v.strip_prefix("LOGS_SEVERITY_"))
                    .unwrap_or(v)
                    .to_uppercase();
                let name = if name == "VERBOSE_UNSPECIFIED" {
                    "VERBOSE".to_string()
                } else {
                    name
                };
                const KNOWN: [&str; 6] =
                    ["DEBUG", "VERBOSE", "INFO", "WARNING", "ERROR", "CRITICAL"];
                if !KNOWN.contains(&name.as_str()) {
                    return None;
                }
                format!("{field} == {name}")
            } else {
                format!("{field} == '{}'", dp_escape(v))
            });
        }
        if !checks.is_empty() {
            parts.push(format!("({})", checks.join(" || ")));
        }
    }
    Some(if parts.is_empty() {
        String::new()
    } else {
        format!(" | filter {}", parts.join(" && "))
    })
}

/// The alert's evaluation window as (milliseconds, DataPrime interval), for logs alerts.
fn logs_window(def: &Value) -> Option<(u64, String)> {
    let v = props(def)
        .pointer("/logsThreshold/rules/0/condition/timeWindow/logsTimeWindowSpecificValue")?
        .as_str()?
        .strip_prefix("LOGS_TIME_WINDOW_VALUE_")?;
    let mut parts = v.split('_');
    let unit = parts.next()?;
    let n: u64 = parts.next()?.parse().ok()?;
    let (ms, suffix) = match unit {
        "MINUTES" | "MINUTE" => (60_000, "m"),
        "HOURS" | "HOUR" => (3_600_000, "h"),
        "DAYS" | "DAY" => (86_400_000, "d"),
        _ => return None,
    };
    Some((n * ms, format!("{n}{suffix}")))
}

fn condition(def: &Value) -> Option<String> {
    let p = props(def);
    let rule = ["logsThreshold", "metricThreshold"]
        .iter()
        .find_map(|k| p.pointer(&format!("/{k}/rules/0/condition")))?;
    let threshold = rule.get("threshold")?.as_f64()?;
    let kind = rule.get("conditionType")?.as_str()?;
    let word = if kind.contains("LESS_THAN_OR_EQUALS") {
        "at most"
    } else if kind.contains("MORE_THAN_OR_EQUALS") {
        "at least"
    } else if kind.contains("LESS_THAN") {
        "less than"
    } else if kind.contains("MORE_THAN") {
        "more than"
    } else {
        return None;
    };
    let mut out = format!("{word} {}", compact(threshold));
    if let Some((_, w)) = logs_window(def) {
        out.push_str(&format!(" in {w}"));
    }
    Some(out)
}

pub async fn chart_widget(t: &ExecutionTarget, def: &Value, range: &TimeRange) -> Result<Item> {
    let url = match def.get("id").and_then(Value::as_str) {
        Some(id) => t.console_base().await.map(|b| alert_url(&b, id)),
        None => None,
    };
    Ok(chart_inner(t, def, range, url).await?.0)
}

async fn chart_inner(
    t: &ExecutionTarget,
    def: &Value,
    range: &TimeRange,
    url: Option<String>,
) -> Result<(Item, Vec<Value>)> {
    let Some((language, run, threshold, groups)) = alert_chart(def) else {
        let reason = match group_keys(def)[..] {
            [] => format!("{} alert: chart not drawn here", type_label(def)),
            ref keys => format!(
                "Grouped by {}: these groups cannot be drawn here.",
                keys.join(", ")
            ),
        };
        let widget = Widget::Placeholder {
            title: format!("Last {}", range_name(range)),
            reason,
            url,
        };
        return Ok((widget.into(), vec![]));
    };
    let (start, end) = (api_time(range.start), api_time(range.end));
    let (mut widget, warnings, shown) = if language == Language::PromQL {
        let step = range::bucket(range).1;
        let resp = MetricsApi::new(&t.client)
            .query_range(&run, &start, &end, &step)
            .await?;
        if resp.status != "success" {
            bail!("Query returned non-success status: {}", resp.status);
        }
        (metrics::to_widget(&run, &resp, range), vec![], run)
    } else {
        // The alert compares a count over its own window, so the chart counts per that window.
        let (bucket_ms, interval) = logs_window(def).unwrap_or_else(|| range::bucket(range));
        let by: String = groups
            .iter()
            .enumerate()
            .map(|(i, g)| format!(", {g} as g{i}"))
            .collect();
        let query = format!(
            "{run} | groupby roundTime($m.timestamp, {interval}) as t{by} aggregate count() as n"
        );
        let res = DataprimeApi::new(&t.client)
            .with_silent_warnings()
            .query_generic(&query, &start, &end, ROW_LIMIT, t.cfg.default_tier, "logs")
            .await?;
        let widget = match truncated(&res.raw_results, &res.warnings, ROW_LIMIT) {
            true => too_many_rows("Value over time"),
            false => count_line(&res.raw_results, range, bucket_ms, &interval, groups.len()),
        };
        (widget, res.warnings, query)
    };
    let shown = QueryInfo {
        language: match language {
            Language::Lucene => Language::DataPrime,
            other => other,
        },
        text: shown,
    };
    if let Widget::Line { title, series, .. } = &mut widget {
        if title.is_empty() {
            *title = "Value over time".into();
        }
        style_only_series(series, !groups.is_empty());
        if let (Some(th), Some(len)) = (threshold, series.first().map(|s| s.points.len())) {
            series.push(Series {
                name: format!("threshold {}", compact(th)),
                tone: Tone::Warning,
                points: vec![Some(th); len],
                dashed: true,
            });
        }
    }
    let item = Item {
        widget,
        query: Some(shown),
    };
    Ok((item, warnings))
}

/// One count line, or one line per group (columns `g0`..) for the groups with the highest window.
/// A lone series is the alert value; a lone group keeps its name.
fn style_only_series(series: &mut [Series], grouped: bool) {
    if let [only] = series {
        if !grouped && !only.name.starts_with("count per ") {
            only.name = "value".into();
        }
        only.tone = Tone::Error;
    }
}

fn count_line(
    rows: &[Value],
    range: &TimeRange,
    bucket_ms: u64,
    interval: &str,
    group_count: usize,
) -> Widget {
    let grid = Grid::new(range, bucket_ms);
    let mut lines: Vec<(String, Vec<f64>)> = vec![];
    for r in rows {
        let (Some(t), Some(n)) = (
            r.get("t").and_then(parse_time),
            r.get("n").and_then(Value::as_f64),
        ) else {
            continue;
        };
        let name = if group_count == 0 {
            format!("count per {interval}")
        } else {
            (0..group_count)
                .map(|i| match r.get(format!("g{i}")) {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Null) | None => "-".into(),
                    Some(other) => other.to_string(),
                })
                .collect::<Vec<_>>()
                .join(" / ")
        };
        let at = match lines.iter().position(|(n, _)| *n == name) {
            Some(at) => at,
            None => {
                lines.push((name, vec![0.0; grid.count]));
                lines.len() - 1
            }
        };
        lines[at].1[grid.index(t)] += n;
    }
    if lines.is_empty() && group_count == 0 {
        lines.push((format!("count per {interval}"), vec![0.0; grid.count]));
    }
    let peak = |v: &[f64]| v.iter().copied().fold(0.0, f64::max);
    lines.sort_by(|a, b| peak(&b.1).total_cmp(&peak(&a.1)));
    let total = lines.len();
    lines.truncate(MAX_GROUPS);
    let title = match total {
        _ if group_count == 0 => String::new(),
        n if n > MAX_GROUPS => format!("Count per {interval} by group (top {MAX_GROUPS} of {n})"),
        _ => format!("Count per {interval} by group"),
    };
    Widget::Line {
        title,
        x_labels: x_labels(&grid.times(), range),
        unit: None,
        series: lines
            .into_iter()
            .enumerate()
            .map(|(i, (name, points))| Series {
                name,
                tone: if group_count == 0 {
                    Tone::Error
                } else {
                    Tone::Series(i as u8)
                },
                points: points.into_iter().map(Some).collect(),
                dashed: false,
            })
            .collect(),
    }
}

fn range_name(range: &TimeRange) -> String {
    range
        .relative_to_now
        .clone()
        .unwrap_or_else(|| range.label.clone())
}

fn type_label(def: &Value) -> String {
    let t = text(props(def), "type").unwrap_or("unknown");
    t.strip_prefix(TYPE_PREFIX)
        .unwrap_or(t)
        .to_lowercase()
        .replace('_', " ")
}

fn priority_label(def: &Value) -> String {
    let p = text(props(def), "priority").unwrap_or("");
    let p = p.strip_prefix("ALERT_DEF_PRIORITY_").unwrap_or(p);
    p.split('_').next().unwrap_or("").to_string()
}

fn status(def: &Value, range: &TimeRange) -> (&'static str, Tone) {
    if props(def).get("enabled").and_then(Value::as_bool) == Some(false) {
        return ("● Disabled", Tone::Dim);
    }
    let triggered = def
        .get("lastTriggeredTime")
        .and_then(parse_time)
        .is_some_and(|t| t >= range.start && t <= range.end);
    if triggered {
        ("● Triggered", Tone::Error)
    } else {
        ("● OK", Tone::Ok)
    }
}

fn card(def: &Value, range: &TimeRange) -> Widget {
    let (label, tone) = status(def, range);
    let name = text(props(def), "name").unwrap_or("(unnamed)");
    let priority = priority_label(def);
    let mut lines = vec![
        vec![Span::new(name, None, true)],
        vec![
            Span::new(label, Some(tone), false),
            Span::new("  ", None, false),
            Span::new(priority.clone(), Some(priority_tone(&priority)), true),
            Span::new(format!("  type: {}", type_label(def)), None, false),
        ],
    ];
    if let Some(c) = condition(def) {
        lines.push(vec![Span::new(c, None, false)]);
    }
    Widget::Card {
        title: "Alert".into(),
        lines,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use serde_json::json;

    fn range() -> TimeRange {
        let now = Utc.with_ymd_and_hms(2026, 12, 16, 10, 0, 0).unwrap();
        range::resolve("2026-12-16T09:00:00Z", "2026-12-16T10:00:00Z", now).unwrap()
    }

    fn metric_def() -> Value {
        json!({"alertDefProperties": {
            "name": "cpu", "enabled": true, "priority": "ALERT_DEF_PRIORITY_P5_OR_UNSPECIFIED",
            "type": "ALERT_DEF_TYPE_METRIC_THRESHOLD",
            "metricThreshold": {
                "metricFilter": {"promql": "sum(up)"},
                "rules": [{"condition": {"threshold": 3}}]
            }
        }})
    }

    #[test]
    fn metric_threshold_chart_query_and_threshold() {
        let (language, run, th, _) = alert_chart(&metric_def()).unwrap();
        assert_eq!(language, Language::PromQL);
        assert_eq!(run, "sum(up)");
        assert_eq!(th, Some(3.0));
    }

    #[test]
    fn logs_threshold_wraps_lucene_in_dataprime() {
        let def = json!({"alertDefProperties": {
            "type": "ALERT_DEF_TYPE_LOGS_THRESHOLD",
            "logsThreshold": {
                "logsFilter": {"simpleFilter": {"luceneQuery": "it's bad"}},
                "rules": [{"condition": {"threshold": 10}}]
            }
        }});
        let (language, run, th, _) = alert_chart(&def).unwrap();
        assert_eq!(language, Language::Lucene);
        assert_eq!(run, "source logs | lucene 'it\\'s bad'");
        assert_eq!(th, Some(10.0));
    }

    fn logs_def(cfg: Value) -> Value {
        json!({"alertDefProperties": {
            "type": "ALERT_DEF_TYPE_LOGS_THRESHOLD",
            "logsThreshold": cfg
        }})
    }

    #[test]
    fn logs_window_and_condition() {
        let def = logs_def(json!({
            "logsFilter": {"simpleFilter": {"luceneQuery": "*"}},
            "rules": [{"condition": {
                "threshold": 200000,
                "timeWindow": {"logsTimeWindowSpecificValue": "LOGS_TIME_WINDOW_VALUE_MINUTES_10"},
                "conditionType": "LOGS_THRESHOLD_CONDITION_TYPE_MORE_THAN_OR_UNSPECIFIED"
            }}]
        }));
        assert_eq!(logs_window(&def), Some((600_000, "10m".into())));
        assert_eq!(condition(&def).as_deref(), Some("more than 200K in 10m"));
        let less = json!({"alertDefProperties": {"logsThreshold": {"rules": [{"condition": {
            "threshold": 5,
            "timeWindow": {"logsTimeWindowSpecificValue": "LOGS_TIME_WINDOW_VALUE_HOUR_1"},
            "conditionType": "LOGS_THRESHOLD_CONDITION_TYPE_LESS_THAN"
        }}]}}});
        assert_eq!(logs_window(&less), Some((3_600_000, "1h".into())));
        assert_eq!(condition(&less).as_deref(), Some("less than 5 in 1h"));
    }

    #[test]
    fn logs_count_uses_the_alert_window() {
        let rows = [json!({"t": "2026-12-16T09:10:00Z", "n": 7})];
        let Widget::Line { series, .. } = count_line(&rows, &range(), 600_000, "10m", 0) else {
            panic!("not line")
        };
        assert_eq!(series[0].name, "count per 10m");
        assert_eq!(series[0].points.len(), 6);
        assert_eq!(series[0].points[1], Some(7.0));
    }

    #[test]
    fn label_filters_map_to_dataprime() {
        let def = logs_def(json!({
            "logsFilter": {"simpleFilter": {
                "luceneQuery": "x",
                "labelFilters": {
                    "applicationName": ["cart", "pay"],
                    "subsystemName": [],
                    "severities": ["LOG_SEVERITY_ERROR", "LOG_SEVERITY_VERBOSE_UNSPECIFIED"]
                }
            }}
        }));
        let (_, run, _, _) = alert_chart(&def).unwrap();
        assert_eq!(
            run,
            "source logs | lucene 'x' | filter ($l.applicationname == 'cart' || $l.applicationname == 'pay') && ($m.severity == ERROR || $m.severity == VERBOSE)"
        );
    }

    #[test]
    fn unmappable_label_filter_is_placeholder() {
        let def = logs_def(json!({
            "logsFilter": {"simpleFilter": {
                "luceneQuery": "x",
                "labelFilters": {"applicationName": [{"value": "cart", "operation": "STARTS_WITH"}]}
            }}
        }));
        assert!(alert_chart(&def).is_none());
    }

    #[test]
    fn logs_alert_without_lucene_is_placeholder() {
        let def = logs_def(json!({
            "logsFilter": {"simpleFilter": {"labelFilters": {}}}
        }));
        assert!(alert_chart(&def).is_none());
    }

    #[test]
    fn lucene_text_is_escaped() {
        let def = logs_def(json!({
            "logsFilter": {"simpleFilter": {"luceneQuery": "end\\"}}
        }));
        let (_, run, _, _) = alert_chart(&def).unwrap();
        assert_eq!(run, "source logs | lucene 'end\\\\'");
    }

    #[test]
    fn grouped_logs_alert_counts_per_group() {
        let mut def = logs_def(json!({
            "logsFilter": {"simpleFilter": {"luceneQuery": "*"}},
            "rules": [{"condition": {"threshold": 10, "timeWindow": {"logsTimeWindowSpecificValue": "LOGS_TIME_WINDOW_VALUE_MINUTES_10"}}}]
        }));
        def["alertDefProperties"]["groupByKeys"] =
            json!(["coralogix.metadata.applicationName", "kubernetes.pod"]);
        let (_, _, _, groups) = alert_chart(&def).unwrap();
        assert_eq!(groups, vec!["$l.applicationname", "$d.kubernetes.pod"]);
        def["alertDefProperties"]["groupByKeys"] = json!(["coralogix.metadata.severity"]);
        assert!(alert_chart(&def).is_none());
        def["alertDefProperties"]["groupByKeys"] = json!(["bad key"]);
        assert!(alert_chart(&def).is_none());
    }

    #[test]
    fn group_lines_keep_top_groups_by_peak() {
        let t = range().start.to_rfc3339();
        let rows: Vec<Value> = (0..10)
            .map(|i| json!({"t": t, "g0": format!("app{i}"), "n": i}))
            .collect();
        let Widget::Line { title, series, .. } = count_line(&rows, &range(), 600_000, "10m", 1)
        else {
            panic!("not a line")
        };
        assert_eq!(title, "Count per 10m by group (top 8 of 10)");
        assert_eq!(series.len(), 8);
        assert_eq!(series[0].name, "app9");
        assert_eq!(series[0].points[0], Some(9.0));
    }

    #[test]
    fn lone_group_keeps_its_name() {
        let series = |name: &str| Series {
            name: name.into(),
            tone: Tone::Series(0),
            points: vec![],
            dashed: false,
        };
        let mut one = [series("app1")];
        style_only_series(&mut one, true);
        assert_eq!(one[0].name, "app1");
        let mut one = [series("app1")];
        style_only_series(&mut one, false);
        assert_eq!(one[0].name, "value");
    }

    #[test]
    fn grouped_or_multi_rule_alert_is_placeholder() {
        let mut def = metric_def();
        def["alertDefProperties"]["groupByKeys"] = json!(["pod"]);
        assert!(alert_chart(&def).is_none());
        let mut def = metric_def();
        def["alertDefProperties"]["metricThreshold"]["rules"] =
            json!([{"condition": {"threshold": 3}}, {"condition": {"threshold": 9}}]);
        assert!(alert_chart(&def).is_none());
        let mut def = metric_def();
        def["alertDefProperties"]["groupByKeys"] = json!([]);
        assert!(alert_chart(&def).is_some());
    }

    #[test]
    fn card_shows_coloured_priority_and_type_prefix() {
        let mut def = metric_def();
        def["alertDefProperties"]["priority"] = json!("ALERT_DEF_PRIORITY_P3");
        let Widget::Card { lines, .. } = card(&def, &range()) else {
            panic!("card")
        };
        let text: String = lines[1].iter().map(|s| s.text.as_str()).collect();
        assert_eq!(text, "● OK  P3  type: metric threshold");
        assert_eq!(lines[1][2].tone, Some(Tone::Info));
    }

    #[test]
    fn ratio_alert_is_placeholder() {
        let def = json!({"alertDefProperties": {"type": "ALERT_DEF_TYPE_LOGS_RATIO_THRESHOLD"}});
        assert!(alert_chart(&def).is_none());
        assert_eq!(type_label(&def), "logs ratio threshold");
    }

    #[test]
    fn status_triggered_when_recent() {
        let mut def = metric_def();
        def["lastTriggeredTime"] = json!("2026-12-16T09:30:00Z");
        assert_eq!(status(&def, &range()), ("● Triggered", Tone::Error));
        def["lastTriggeredTime"] = json!("2026-12-15T09:30:00Z");
        assert_eq!(status(&def, &range()), ("● OK", Tone::Ok));
    }

    #[test]
    fn disabled_alert_status() {
        let mut def = metric_def();
        def["alertDefProperties"]["enabled"] = json!(false);
        def["lastTriggeredTime"] = json!("2026-12-16T09:30:00Z");
        assert_eq!(status(&def, &range()), ("● Disabled", Tone::Dim));
    }

    #[test]
    fn priority_label_p5() {
        assert_eq!(priority_label(&metric_def()), "P5");
        let p1 = json!({"alertDefProperties": {"priority": "ALERT_DEF_PRIORITY_P1"}});
        assert_eq!(priority_label(&p1), "P1");
    }
}
