use std::collections::HashMap;

use anyhow::{bail, Result};
use serde_json::Value;

use super::draw::{fmt_us, MAX_WF_SPANS};
use super::range::{self, TimeRange};
use super::view::{Language, QueryInfo, Tone, View, WfSpan, Widget};
use crate::commands::dataprime::api::{extract_field, DataprimeApi, QueryGenericResponse};
use crate::console_url::trace_url;
use crate::execution::ExecutionTarget;

const SPAN_LIMIT: u32 = 1000;
const MAX_DEPTH: u16 = 20;
const MIN_PREFIX: usize = 8;
const FULL_ID: usize = 32;
/// The web app pads a trace link by 30 minutes on each side (THIRTY_MINUTES_IN_MICROSECONDS).
const LINK_PAD_US: u64 = 30 * 60_000_000;

fn exact_query(trace_id: &str) -> String {
    format!("source spans | filter $d.traceID == '{trace_id}'")
}

/// Fetches the spans of one trace; returns the full trace ID and the response.
async fn fetch(
    t: &ExecutionTarget,
    trace_id: &str,
    range: &TimeRange,
) -> Result<(String, QueryGenericResponse)> {
    // Stored trace IDs are lower-case hex.
    let lower = trace_id.to_ascii_lowercase();
    let trace_id = lower.as_str();
    if trace_id.len() < MIN_PREFIX {
        bail!("use at least {MIN_PREFIX} characters of the trace ID");
    }
    // The ID goes into the query text, so it must not hold quotes or pipes.
    if !trace_id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        bail!("the trace ID must contain only letters, digits and '-'");
    }
    let query = if trace_id.len() < FULL_ID {
        format!("source spans | filter $d.traceID.startsWith('{trace_id}')")
    } else {
        exact_query(trace_id)
    };
    let res = DataprimeApi::new(&t.client)
        .with_silent_warnings()
        .query_generic(
            &query,
            &range::api_time(range.start),
            &range::api_time(range.end),
            SPAN_LIMIT,
            t.cfg.default_tier,
            "spans",
        )
        .await?;
    let rows = &res.raw_results;
    if rows.is_empty() {
        let info = range::to_info(range);
        bail!(
            "no spans found for trace {trace_id} between {} and {}; try --start now-24h",
            info.start,
            info.end
        );
    }
    let mut ids: Vec<&str> = vec![];
    for id in rows
        .iter()
        .filter_map(|r| r.pointer("/userData/traceID").and_then(Value::as_str))
    {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.len() > 1 {
        let more = if ids.len() > 5 { ", ..." } else { "" };
        bail!(
            "prefix {trace_id} matches {} traces: {}{more}; use more characters",
            ids.len(),
            ids[..ids.len().min(5)].join(", ")
        );
    }
    let full = ids.first().copied().unwrap_or(trace_id).to_string();
    Ok((full, res))
}

pub async fn build(t: &ExecutionTarget, trace_id: &str, range: &TimeRange) -> Result<View> {
    let (trace_id, res) = fetch(t, trace_id, range).await?;
    let trace_id = trace_id.as_str();
    let rows = &res.raw_results;
    let text = exact_query(trace_id);
    let all = tree(rows);
    let total = end_us(&all);
    let errors = all.iter().filter(|s| s.error).count();
    let mut footer = format!(
        "{} · {} · {}",
        fmt_us(total),
        span_count(rows.len(), all.len()),
        plural(errors, "error")
    );
    let count = all.len();
    let spans = important(all, MAX_WF_SPANS);
    if spans.len() < count {
        footer.push_str(&format!(
            " · {} drawn, errors and slowest first",
            spans.len()
        ));
    }
    let legend = services(rows)
        .into_iter()
        .enumerate()
        .map(|(i, s)| (s, Tone::Series(i as u8)))
        .collect();
    let url = t.console_base().await.map(|base| {
        let first = rows
            .iter()
            .filter_map(start_us)
            .min()
            .unwrap_or(range.start.timestamp_micros().max(0) as u64);
        trace_url(
            &base,
            trace_id,
            first.saturating_sub(LINK_PAD_US),
            first.saturating_add(total).saturating_add(LINK_PAD_US),
        )
    });
    let short: String = trace_id.chars().take(8).collect();
    let ellipsis = if short.len() < trace_id.len() {
        "…"
    } else {
        ""
    };
    Ok(View {
        title: format!("Trace {short}{ellipsis}"),
        subtitle: None,
        range: range::to_info(range),
        query: Some(QueryInfo {
            language: Language::DataPrime,
            text,
        }),
        widgets: vec![Widget::Waterfall {
            title: String::new(),
            spans,
            legend,
        }
        .into()],
        footer: vec![footer],
        url,
        warnings: res.warnings,
    })
}

fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

/// At the row limit the trace can have more spans than cx got.
fn span_count(rows: usize, spans: usize) -> String {
    match rows >= SPAN_LIMIT as usize {
        true => format!("first {SPAN_LIMIT} spans"),
        false => plural(spans, "span"),
    }
}

fn end_us(spans: &[WfSpan]) -> u64 {
    spans
        .iter()
        .map(|s| s.start_us.saturating_add(s.duration_us))
        .max()
        .unwrap_or(0)
}

fn field(r: &Value, paths: &[&str]) -> Option<String> {
    extract_field(r, paths).filter(|s| !s.is_empty())
}

/// Parses as an integer first: f64 loses the last digits of a ns timestamp.
fn number(r: &Value, paths: &[&str]) -> Option<u64> {
    let s = field(r, paths)?;
    s.parse::<u64>().ok().or_else(|| {
        s.parse::<f64>()
            .ok()
            .filter(|n| n.is_finite() && *n >= 0.0)
            .map(|n| n as u64)
    })
}

fn service(r: &Value) -> String {
    field(r, &["userData.process.serviceName", "labels.serviceName"]).unwrap_or_default()
}

fn start_us(r: &Value) -> Option<u64> {
    number(r, &["userData.startTime"]).or_else(|| {
        // $m.timestamp is ns on current data; older rows give µs.
        number(r, &["metadata.timestamp"]).map(|t| {
            if t > 100_000_000_000_000_000 {
                t / 1000
            } else {
                t
            }
        })
    })
}

/// Distinct services by their first span start, so the root service comes first; index `i` has tone `Series(i)`.
fn services(rows: &[Value]) -> Vec<String> {
    let mut by_start: Vec<&Value> = rows.iter().collect();
    by_start.sort_by_key(|r| start_us(r).unwrap_or(0));
    let mut out: Vec<String> = vec![];
    for s in by_start.into_iter().map(service) {
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

struct Raw {
    id: Option<String>,
    parent: Option<String>,
    start: Option<u64>,
    span: WfSpan,
}

fn raw(r: &Value, tone: Tone) -> Raw {
    let tags = r.pointer("/userData/tags");
    let tag = |k: &str| {
        tags.and_then(|t| t.get(k))
            .map(|v| v.as_str().map_or(v.to_string(), str::to_string))
    };
    let error = tag("error").is_some_and(|v| v == "true")
        || tag("otel.status_code").is_some_and(|v| v.eq_ignore_ascii_case("error"));
    Raw {
        id: field(r, &["userData.spanID", "userData.spanId"]),
        parent: r
            .pointer("/userData/references/0/spanID")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| field(r, &["userData.parentSpanID", "userData.parentId"]))
            .filter(|s| !s.is_empty()),
        start: start_us(r),
        span: WfSpan {
            depth: 0,
            name: field(r, &["userData.operationName", "labels.operationName"]).unwrap_or_default(),
            start_us: 0,
            duration_us: number(r, &["userData.duration", "metadata.duration"]).unwrap_or(0),
            error,
            tone,
        },
    }
}

/// The `max` spans to draw, in tree order: errors first, then the slowest, each with its parents.
fn important(spans: Vec<WfSpan>, max: usize) -> Vec<WfSpan> {
    if spans.len() <= max {
        return spans;
    }
    let mut ranked: Vec<usize> = (0..spans.len()).collect();
    ranked.sort_by_key(|&i| (!spans[i].error, std::cmp::Reverse(spans[i].duration_us), i));
    let mut keep = vec![false; spans.len()];
    let mut kept = 0;
    for i in ranked {
        // In depth-first order, a span's parent is the nearest earlier span that is less deep.
        let mut chain = vec![i];
        let mut depth = spans[i].depth;
        for j in (0..i).rev() {
            if depth == 0 {
                break;
            }
            if spans[j].depth < depth {
                chain.push(j);
                depth = spans[j].depth;
            }
        }
        let new: Vec<usize> = chain.into_iter().filter(|&j| !keep[j]).collect();
        if kept + new.len() > max {
            continue;
        }
        kept += new.len();
        new.into_iter().for_each(|j| keep[j] = true);
    }
    spans
        .into_iter()
        .zip(keep)
        .filter_map(|(s, k)| k.then_some(s))
        .collect()
}

/// Orders spans depth first; a span with no parent in the set, or one in a cycle, starts a new root.
pub fn tree(rows: &[Value]) -> Vec<WfSpan> {
    let services = services(rows);
    let tone = |r: &Value| {
        let svc = service(r);
        Tone::Series(services.iter().position(|s| *s == svc).unwrap_or(0) as u8)
    };
    let raws: Vec<Raw> = rows.iter().map(|r| raw(r, tone(r))).collect();
    let min = raws.iter().filter_map(|r| r.start).min().unwrap_or(0);
    let start = |i: usize| raws[i].start.unwrap_or(min);
    let mut ids: HashMap<&str, usize> = HashMap::new();
    for (i, r) in raws.iter().enumerate() {
        if let Some(id) = &r.id {
            ids.entry(id.as_str()).or_insert(i);
        }
    }
    let mut children = vec![vec![]; raws.len()];
    let mut roots = vec![];
    for (i, r) in raws.iter().enumerate() {
        match r
            .parent
            .as_deref()
            .and_then(|p| ids.get(p))
            .filter(|&&p| p != i)
        {
            Some(&p) => children[p].push(i),
            None => roots.push(i),
        }
    }
    for c in &mut children {
        c.sort_by_key(|&i| (start(i), i));
    }
    let mut by_start: Vec<usize> = (0..raws.len()).collect();
    by_start.sort_by_key(|&i| (start(i), i));
    roots.sort_by_key(|&i| (start(i), i));
    let mut seen = vec![false; raws.len()];
    let mut out = Vec::with_capacity(raws.len());
    for root in roots.into_iter().chain(by_start) {
        let mut stack = vec![(root, 0u16)];
        while let Some((i, depth)) = stack.pop() {
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            let mut span = raws[i].span.clone();
            span.depth = depth.min(MAX_DEPTH);
            span.start_us = start(i) - min;
            out.push(span);
            stack.extend(
                children[i]
                    .iter()
                    .rev()
                    .map(|&c| (c, depth.saturating_add(1))),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(id: &str, parent: Option<&str>, start: u64, service: &str) -> Value {
        let refs = parent.map_or(json!([]), |p| json!([{"refType": "CHILD_OF", "spanID": p}]));
        json!({
            "metadata": {"timestamp": (start * 1000).to_string(), "duration": "100"},
            "labels": {"serviceName": service, "operationName": id},
            "userData": {
                "spanID": id, "references": refs, "startTime": start, "duration": 100,
                "operationName": id, "process": {"serviceName": service}, "tags": {},
            },
        })
    }

    fn names(spans: &[WfSpan]) -> Vec<(&str, u16)> {
        spans.iter().map(|s| (s.name.as_str(), s.depth)).collect()
    }

    #[test]
    fn a_cut_trace_keeps_the_slow_span_and_its_parents() {
        let span = |name: &str, depth: u16, duration_us: u64| WfSpan {
            depth,
            name: name.into(),
            start_us: 0,
            duration_us,
            error: false,
            tone: Tone::Total,
        };
        let mut spans = vec![span("root", 0, 1000)];
        spans.extend((0..50).map(|i| span(&format!("fast{i}"), 1, 1)));
        spans.extend([span("checkout", 1, 900), span("charge", 2, 800)]);
        let kept = important(spans, 5);
        assert_eq!(
            names(&kept),
            [
                ("root", 0),
                ("fast0", 1),
                ("fast1", 1),
                ("checkout", 1),
                ("charge", 2)
            ]
        );
    }

    #[test]
    fn capped_trace_says_first_1000_spans() {
        assert_eq!(span_count(1000, 1000), "first 1000 spans");
        assert_eq!(span_count(3, 3), "3 spans");
        assert_eq!(span_count(1, 1), "1 span");
    }

    #[test]
    fn tree_orders_children_by_start() {
        let rows = [
            row("late", Some("root"), 1_300, "b"),
            row("root", None, 1_000, "a"),
            row("early", Some("root"), 1_100, "b"),
        ];
        let spans = tree(&rows);
        assert_eq!(names(&spans), [("root", 0), ("early", 1), ("late", 1)]);
        assert_eq!(spans[0].start_us, 0);
        assert_eq!(spans[2].start_us, 300);
        assert_eq!(spans[0].tone, Tone::Series(0));
        assert_eq!(spans[1].tone, Tone::Series(1));
        assert_eq!(services(&rows), ["a", "b"]);
    }

    #[test]
    fn tree_depth_from_parent_links() {
        let mut rows = vec![
            row("a", None, 1, "s"),
            row("b", Some("a"), 2, "s"),
            row("c", Some("b"), 3, "s"),
        ];
        rows[2]["userData"]["references"] = json!(null);
        rows[2]["userData"]["parentId"] = json!("b");
        assert_eq!(names(&tree(&rows)), [("a", 0), ("b", 1), ("c", 2)]);
    }

    #[test]
    fn orphan_spans_become_roots() {
        let rows = [
            row("a", None, 10, "s"),
            row("orphan", Some("missing"), 5, "s"),
        ];
        assert_eq!(names(&tree(&rows)), [("orphan", 0), ("a", 0)]);
    }

    #[test]
    fn cycles_and_duplicates_do_not_loop() {
        let rows = [
            row("x", Some("y"), 1, "s"),
            row("y", Some("x"), 2, "s"),
            row("self", Some("self"), 3, "s"),
            row("x", None, 4, "s"),
        ];
        assert_eq!(
            names(&tree(&rows)),
            [("self", 0), ("x", 0), ("x", 0), ("y", 1)]
        );
    }

    #[test]
    fn depth_is_capped_and_missing_start_is_zero() {
        let mut rows = vec![row("s0", None, 100, "s")];
        for i in 1..30 {
            rows.push(row(
                &format!("s{i}"),
                Some(&format!("s{}", i - 1)),
                100 + i,
                "s",
            ));
        }
        let spans = tree(&rows);
        assert_eq!(spans.iter().map(|s| s.depth).max(), Some(20));
        let mut bare = row("bare", None, 0, "s");
        bare["userData"]["startTime"] = json!(null);
        bare["metadata"]["timestamp"] = json!(null);
        let spans = tree(&[row("a", None, 500, "s"), bare]);
        assert!(spans.iter().all(|s| s.start_us == 0));
    }

    #[test]
    fn reads_metadata_fallbacks_and_errors() {
        let mut r = row("op", None, 0, "svc");
        r["userData"] = json!({"spanID": "1", "tags": {"otel.status_code": "ERROR"}});
        r["metadata"] = json!({"timestamp": "1797418780760562000", "duration": "3615"});
        let mut ok = r.clone();
        ok["metadata"]["timestamp"] = json!("1797418780760000000");
        ok["userData"] = json!({"spanID": "2", "tags": {"error": "false"}});
        let spans = tree(&[r, ok]);
        assert_eq!(names(&spans), [("op", 0), ("op", 0)]);
        assert_eq!((spans[1].start_us, spans[1].duration_us), (562, 3615));
        assert!(spans[1].error && !spans[0].error);
    }
    #[test]
    fn start_plus_duration_saturates() {
        let mut late = row("late", None, 0, "s");
        late["userData"]["startTime"] = json!(u64::MAX.to_string());
        late["userData"]["duration"] = json!(u64::MAX.to_string());
        assert_eq!(end_us(&tree(&[row("a", None, 0, "s"), late])), u64::MAX);
    }
}
