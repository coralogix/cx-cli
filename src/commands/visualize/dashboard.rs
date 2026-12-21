use std::sync::LazyLock;

use anyhow::{bail, Result};
use chrono::{DateTime, Utc};
use futures::StreamExt;
use regex::{Captures, Regex};
use serde_json::Value;

use super::autochart::auto_widget;
use super::draw::compact;
use super::metrics::{more_series, series_name, to_widget};
use super::range::{self, api_time, TimeRange};
use super::saved_view::{dp_escape, exact_unit, lucene_query};
use super::view::{
    push_unique, query_failed, too_many_rows, truncated, Item, Language, QueryInfo, Span, Tone,
    View, Widget,
};
use crate::commands::dashboards::api::DashboardsApi;
use crate::commands::dataprime::api::DataprimeApi;
use crate::commands::metrics::api::MetricsApi;
use crate::console_url::dashboard_url;
use crate::execution::ExecutionTarget;

const NOT_DRAWN: &str = "Not drawn in the terminal; open the dashboard in Coralogix.";
const SOME_NOT_DRAWN: &str =
    "Some widgets cannot be drawn in the terminal. Open the dashboard in Coralogix to see them.";
const NO_DATA: &str = "No data in this time range.";
const PARALLEL: usize = 6;
const ROW_LIMIT: u32 = 2000;
const MAX_BARS: usize = 20;
const TIME_GROUP: &str = "roundTime($m.timestamp, ${__interval}) as time";

static MD_LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"!?\[([^\]]*)\]\([^)]*\)").unwrap());
const MARKDOWN_LINES: usize = 10;
static IDENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*$").unwrap());
// `${v}`, `{{v}}`, `$p.v`, `$v`.
static VAR_REF: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\$\{(\w+)\}|\{\{\s*(\w+)\s*\}\}|\$p\.(\w+)|\$(\w+)").unwrap());

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Line,
    Stat,
    Share,
    Bars,
    Table,
    /// A stat card: the value column, and the category column when it shows one tile per category.
    StatCard {
        value: String,
        category: Option<String>,
    },
    Markdown(String),
    Unsupported(String),
}

#[derive(Debug, Clone)]
pub struct Planned {
    pub section: Option<String>,
    pub title: String,
    pub kind: Kind,
    pub queries: Vec<QueryInfo>,
    /// The widget's `unit`, e.g. `UNIT_USD`.
    pub unit: Option<String>,
}

/// A variable's default as the dashboard sends it.
#[derive(Debug, Clone, PartialEq)]
enum VarValue {
    /// Multi-select with All or no selection: DataPrime gets `null`.
    Null,
    List(Vec<String>),
    Single(String),
}

type Vars = Vec<(String, Option<VarValue>)>;

pub async fn build(
    t: &ExecutionTarget,
    id: &str,
    widget: Option<&str>,
    cli_range: Option<&TimeRange>,
    now: DateTime<Utc>,
) -> Result<View> {
    let raw = DashboardsApi::new(&t.client).get(id).await?;
    let dash = raw.get("dashboard").unwrap_or(&raw);
    let name = dash.get("name").and_then(Value::as_str).unwrap_or(id);
    let range = match cli_range {
        Some(r) => r.clone(),
        None => dashboard_range(dash, now)?,
    };
    let mut planned = plan_widgets(dash);
    if let Some(w) = widget {
        planned = filter_widgets(planned, w)?;
    }
    let vars = variables(dash);
    let filtered = filtered_sources(dash);
    let drawn: Vec<Option<Drawn>> = futures::stream::iter(
        planned
            .iter()
            .map(|p| draw_one(t, p, &vars, &filtered, &range)),
    )
    .buffered(PARALLEL)
    .collect()
    .await;
    let mut widgets = Vec::new();
    let mut warnings: Vec<Value> = Vec::new();
    let mut footer = Vec::new();
    let mut section: Option<&str> = None;
    let mut shown = 0;
    let mut hidden = false;
    for (p, one) in planned.iter().zip(drawn) {
        let Some(Drawn {
            item,
            warnings: warn,
            notes,
        }) = one
        else {
            hidden = true;
            continue;
        };
        // A section header comes only before a drawn widget, so an empty section is not shown.
        if let Some(s) = p.section.as_deref().filter(|s| section != Some(*s)) {
            widgets.push(Widget::Section { name: s.into() }.into());
        }
        section = p.section.as_deref();
        widgets.push(item);
        shown += 1;
        push_unique(&mut warnings, warn);
        footer.extend(notes);
    }
    if hidden {
        footer.push(SOME_NOT_DRAWN.into());
    }
    Ok(View {
        title: name.trim().to_string(),
        subtitle: Some(match shown {
            1 => "1 widget".to_string(),
            n => format!("{n} widgets"),
        }),
        range: range::to_info(&range),
        query: None,
        widgets,
        footer,
        url: t.console_base().await.map(|base| dashboard_url(&base, id)),
        warnings,
    })
}

/// Walks `layout.sections[].rows[].widgets[]` in dashboard order.
pub fn plan_widgets(dash: &Value) -> Vec<Planned> {
    let dash = dash.get("dashboard").unwrap_or(dash);
    let mut out = Vec::new();
    for s in arr(dash.pointer("/layout/sections")) {
        let section = s
            .pointer("/options/custom/name")
            .and_then(Value::as_str)
            .map(String::from);
        for w in arr(s.get("rows"))
            .iter()
            .flat_map(|r| arr(r.get("widgets")))
        {
            let (kind, queries) = match w
                .get("definition")
                .and_then(Value::as_object)
                .and_then(|d| d.iter().next())
            {
                Some((ty, def)) => plan_one(ty, def),
                None => (Kind::Unsupported("empty".into()), vec![]),
            };
            out.push(Planned {
                section: section.clone(),
                title: text(w.get("title")).trim().to_string(),
                kind,
                queries,
                unit: w
                    .get("definition")
                    .and_then(Value::as_object)
                    .and_then(|d| d.values().next())
                    .and_then(|d| d.get("unit"))
                    .and_then(Value::as_str)
                    .map(String::from),
            });
        }
    }
    out
}

fn arr(v: Option<&Value>) -> &[Value] {
    v.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn text(v: Option<&Value>) -> &str {
    v.and_then(Value::as_str).unwrap_or("")
}

fn plan_one(ty: &str, def: &Value) -> (Kind, Vec<QueryInfo>) {
    let unsupported = |t: &str| (Kind::Unsupported(t.into()), vec![]);
    let kind = match ty {
        "lineChart" => Kind::Line,
        "gauge" => Kind::Stat,
        "pieChart" => Kind::Share,
        "barChart" | "horizontalBarChart" => Kind::Bars,
        "dataTable" => Kind::Table,
        "markdown" => {
            let text = text(def.get("markdownText")).to_string();
            return (Kind::Markdown(text), vec![]);
        }
        "dynamic" => {
            let vis = def
                .get("visualization")
                .and_then(Value::as_object)
                .and_then(|v| v.keys().next())
                .map_or("", String::as_str);
            match vis {
                "table" => Kind::Table,
                "stat" | "gauge" => Kind::Stat,
                "timeSeriesLinesMulti" | "timeSeriesBars" => Kind::Line,
                "verticalBars" | "horizontalBars" => Kind::Bars,
                "pieChart" => Kind::Share,
                "statCard" => match stat_card(def.pointer("/visualization/statCard")) {
                    Some(kind) => kind,
                    None => return unsupported("dynamic statCard"),
                },
                other => return unsupported(&format!("dynamic {other}")),
            }
        }
        other => return unsupported(other),
    };
    let raw: Vec<&Value> = match def.get("queryDefinitions") {
        Some(q) => arr(Some(q)).iter().filter_map(|d| d.get("query")).collect(),
        None => def.get("query").into_iter().collect(),
    };
    let queries: Option<Vec<QueryInfo>> = raw.iter().map(|q| query_info(q, &kind)).collect();
    match queries {
        Some(q) if q.len() == 1 => (kind, q),
        // Several queries draw as one chart only when all are PromQL lines.
        Some(q)
            if q.len() > 1
                && kind == Kind::Line
                && q.iter().all(|q| q.language == Language::PromQL) =>
        {
            (kind, q)
        }
        _ => unsupported(ty),
    }
}

/// The last keypath part names the result column, as DataPrime rows are flat.
fn field_name(field: &Value) -> Option<String> {
    arr(field.get("keypath")).last()?.as_str().map(String::from)
}

/// One value field and at most one category field; None for another shape.
fn stat_card(card: Option<&Value>) -> Option<Kind> {
    let card = card?;
    let value = field_name(arr(card.get("valueFields")).first()?)?;
    let category = match arr(card.get("categoryFields")) {
        [] => None,
        [one] => Some(field_name(one)?),
        _ => return None,
    };
    Some(Kind::StatCard { value, category })
}

/// Plain text lines without markdown markers, at most `MARKDOWN_LINES`.
fn markdown_lines(text: &str) -> Vec<Vec<Span>> {
    let mut lines: Vec<String> = text
        .lines()
        .map(|line| {
            let plain = MD_LINK.replace_all(line, "$1");
            let plain = plain.trim().trim_start_matches(['#', '>']).trim_start();
            let plain = match plain.strip_prefix("- ").or(plain.strip_prefix("* ")) {
                Some(item) => format!("• {item}"),
                None => plain.to_string(),
            };
            plain.replace(['*', '`'], "")
        })
        .filter(|line| !line.trim().is_empty())
        .collect();
    if lines.len() > MARKDOWN_LINES {
        lines.truncate(MARKDOWN_LINES);
        lines[MARKDOWN_LINES - 1].push('…');
    }
    lines
        .into_iter()
        .map(|line| vec![Span::new(line, None, false)])
        .collect()
}

/// None when the query uses builder filters or a shape cx does not map.
/// Builder queries get `Language::Lucene` with their DataPrime text.
fn query_info(q: &Value, kind: &Kind) -> Option<QueryInfo> {
    let (language, inner, text) = if let Some(m) = q.get("metrics") {
        if *kind != Kind::Line && !instant_value(m) {
            return None;
        }
        (
            Language::PromQL,
            m,
            m.pointer("/promqlQuery/value")?.as_str()?.to_string(),
        )
    } else if let Some(d) = q.get("dataprime") {
        (
            Language::DataPrime,
            d,
            d.pointer("/dataprimeQuery/text")?.as_str()?.to_string(),
        )
    } else {
        // shortcut: spans builder fields (tags, camelCase labels) are not mapped, so spans builder widgets are not drawn.
        let l = q.get("logs")?;
        (Language::Lucene, l, lucene_dataprime(l, kind)?)
    };
    (arr(inner.get("filters")).is_empty() && !text.trim().is_empty())
        .then_some(QueryInfo { language, text })
}

/// cx draws a non-line PromQL widget as an instant query at the range end.
/// That is the widget's number only for an instant query, or for any query type with aggregation LAST.
/// A time-series query with another aggregation shows a value over the whole window.
fn instant_value(metrics: &Value) -> bool {
    let aggregation = metrics.get("aggregation").unwrap_or(&Value::Null);
    let last = aggregation.as_str() == Some("AGGREGATION_LAST");
    let query_type = metrics.get("promqlQueryType").unwrap_or(&Value::Null);
    let instant = query_type.as_str() == Some("PROM_QL_QUERY_TYPE_INSTANT") || is_empty(query_type);
    last || (instant && is_empty(aggregation))
}

fn is_empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.is_empty() || s.ends_with("_UNSPECIFIED"),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        _ => false,
    }
}

/// A logs builder query (Lucene text, count, group fields) as DataPrime; None on any key it cannot map.
fn lucene_dataprime(l: &Value, kind: &Kind) -> Option<String> {
    const KNOWN: [&str; 9] = [
        "luceneQuery",
        "aggregation",
        "logsAggregation",
        "aggregations",
        "filters",
        "groupNamesFields",
        "groupBy",
        "groupBys",
        "dataModeType",
    ];
    if l.as_object()?
        .iter()
        .any(|(k, v)| !KNOWN.contains(&k.as_str()) && !is_empty(v))
    {
        return None;
    }
    let aggs: Vec<&Value> = ["aggregation", "logsAggregation", "aggregations"]
        .iter()
        .filter_map(|k| l.get(*k))
        .flat_map(|a| match a {
            Value::Array(v) => v.iter().collect(),
            Value::Object(_) => vec![a],
            _ => vec![],
        })
        .collect();
    if aggs.iter().any(|a| {
        a.as_object()
            .is_none_or(|o| o.len() != 1 || !o.contains_key("count"))
    }) {
        return None;
    }
    let mut groups: Vec<String> = ["groupNamesFields", "groupBy", "groupBys"]
        .iter()
        .flat_map(|k| arr(l.get(*k)))
        .map(group_field)
        .collect::<Option<_>>()?;
    if *kind == Kind::Line && !groups.iter().any(|g| g == TIME_GROUP) {
        groups.insert(0, TIME_GROUP.into());
    }
    let mut out = "source logs".to_string();
    let q = text(l.pointer("/luceneQuery/value"));
    if !q.trim().is_empty() {
        out += &format!(" | {}", lucene_query(q));
    }
    let raw_rows = aggs.is_empty() && groups.is_empty() && *kind == Kind::Table;
    if !raw_rows {
        out += &match groups.is_empty() {
            true => " | aggregate count() as count".to_string(),
            false => format!(
                " | groupby {} aggregate count() as count",
                groups.join(", ")
            ),
        };
    }
    Some(out)
}

/// None for legacy string entries or a scope cx does not know.
fn group_field(g: &Value) -> Option<String> {
    let parts: Vec<&str> = arr(g.get("keypath"))
        .iter()
        .map(Value::as_str)
        .collect::<Option<_>>()?;
    let prefix = match text(g.get("scope")) {
        "DATASET_SCOPE_METADATA" if parts == ["timestamp"] => return Some(TIME_GROUP.into()),
        "DATASET_SCOPE_LABEL" => "$l",
        "DATASET_SCOPE_METADATA" => "$m",
        "DATASET_SCOPE_USER_DATA" => "$d",
        _ => return None,
    };
    let path: String = parts
        .iter()
        .map(|p| match IDENT.is_match(p) {
            true => format!(".{p}"),
            false => format!("['{p}']"),
        })
        .collect();
    Some(format!("{prefix}{path} as {}", alias(parts.last()?)))
}

fn alias(name: &str) -> String {
    let last = name.rsplit('.').next().unwrap_or(name);
    last.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

/// Sources (`metrics`, `logs`, `spans`) with an enabled dashboard filter that holds values.
fn filtered_sources(dash: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for f in arr(dash.get("filters")) {
        if f.get("enabled").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        for (source, body) in f
            .get("source")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            let set = body
                .get("operator")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .any(|(_, op)| !arr(op.pointer("/selection/list/values")).is_empty());
            if set && !out.contains(source) {
                out.push(source.clone());
            }
        }
    }
    out
}

fn uses_filters(p: &Planned, filtered: &[String]) -> bool {
    let has = |s: &str| filtered.iter().any(|f| f == s);
    p.queries.iter().any(|q| match q.language {
        Language::PromQL => has("metrics"),
        _ => has("logs") || has("spans"),
    })
}

fn filter_widgets(planned: Vec<Planned>, name: &str) -> Result<Vec<Planned>> {
    let want = name.trim().to_lowercase();
    let titles: Vec<String> = planned.iter().map(|p| p.title.clone()).collect();
    let kept: Vec<Planned> = planned
        .into_iter()
        .filter(|p| p.title.to_lowercase() == want)
        .collect();
    if kept.is_empty() {
        bail!("no widget named \"{name}\"; widgets: {}", titles.join(", "));
    }
    Ok(kept)
}

/// Name and default value of each dashboard variable.
fn variables(dash: &Value) -> Vars {
    arr(dash.get("variables"))
        .iter()
        .chain(arr(dash.get("variablesV2")))
        .filter_map(|v| {
            let name = v.get("name")?.as_str()?.to_string();
            let multi = v
                .pointer("/definition/multiSelect/selection")
                .or_else(|| v.pointer("/value/multiString"));
            let value = match multi {
                Some(sel) if sel.get("all").is_some() => Some(VarValue::Null),
                Some(sel) => sel
                    .pointer("/list/values")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().map(|x| x.as_str().map(String::from)).collect())
                    .unwrap_or(Some(vec![]))
                    .map(|vals: Vec<String>| match vals.is_empty() {
                        true => VarValue::Null,
                        false => VarValue::List(vals),
                    }),
                None => v
                    .pointer("/definition/constant/value")
                    .and_then(Value::as_str)
                    .map(|s| VarValue::Single(s.into())),
            };
            Some((name, value))
        })
        .collect()
}

/// True when the text ends inside a `'…'` or `"…"` literal.
fn in_literal(before: &str) -> bool {
    let mut open: Option<char> = None;
    let mut chars = before.chars();
    while let Some(ch) = chars.next() {
        match (open, ch) {
            (Some(_), '\\') => {
                chars.next();
            }
            (Some(q), _) if ch == q => open = None,
            (None, '\'' | '"') => open = Some(ch),
            _ => {}
        }
    }
    open.is_some()
}

/// A DataPrime string literal.
fn dp_string(v: &str) -> String {
    format!("'{}'", dp_escape(v))
}

/// `v1|v2` for a PromQL `=~"…"` matcher: each value regex-escaped, then escaped for the string.
fn prom_regex(values: &[String]) -> String {
    let regex: Vec<String> = values.iter().map(|v| regex::escape(v)).collect();
    regex.join("|").replace('\\', "\\\\").replace('"', "\\\"")
}

/// Fills built-ins and variable defaults; None when a value cannot be placed exactly.
/// PromQL: a variable only as the whole value of a `=~"…"` matcher, as Coralogix does: All gives `.*`, values give `v1|v2`.
/// Lucene: one value, as a phrase. DataPrime `$p.v` is typed: `null` for All, an array for multi-select, a string for one value.
fn resolve_vars(text: &str, language: Language, vars: &Vars, r: &TimeRange) -> Option<String> {
    let step = range::bucket(r).1;
    let builtin = |name: &str| match name {
        "__range" => Some(format!("{}s", (r.end - r.start).num_seconds())),
        "__interval" | "__rate_interval" => Some(step.clone()),
        _ => None,
    };
    let mut ok = true;
    let out = VAR_REF.replace_all(text, |c: &Captures| {
        let whole = c[0].to_string();
        let at = c.get(0).map_or(0, |m| m.start());
        let before = &text[..at];
        let after = &text[at + whole.len()..];
        let (name, bare) = match (c.get(1).or(c.get(2)), c.get(3), c.get(4)) {
            (Some(n), _, _) => (n.as_str(), false),
            (_, Some(n), _) => {
                // A value inside a string literal would need different quoting.
                if in_literal(before) {
                    ok = false;
                    return whole;
                }
                let value = vars.iter().find(|(v, _)| v == n.as_str());
                return match (language, value.and_then(|(_, v)| v.as_ref())) {
                    (Language::DataPrime, Some(VarValue::Null)) => "null".into(),
                    (Language::DataPrime, Some(VarValue::Single(v))) => dp_string(v),
                    (Language::DataPrime, Some(VarValue::List(l))) => format!(
                        "[{}]",
                        l.iter()
                            .map(|v| dp_string(v))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    _ => {
                        ok = false;
                        whole
                    }
                };
            }
            (_, _, Some(n)) => (n.as_str(), true),
            _ => return whole,
        };
        if let Some(v) = builtin(name) {
            return v;
        }
        let Some((_, value)) = vars.iter().find(|(n, _)| n == name) else {
            // A bare `$d`, `$m`, `$l` is DataPrime, not a variable.
            ok &= bare;
            return whole;
        };
        let values: Option<Vec<String>> = match value {
            Some(VarValue::Single(v)) => Some(vec![v.clone()]),
            Some(VarValue::List(l)) => Some(l.clone()),
            Some(VarValue::Null) => Some(vec![]),
            None => None,
        };
        let regex_matcher = before.ends_with("=~\"") && after.starts_with('"');
        let in_phrase = (before.matches('"').count() - before.matches("\\\"").count()) % 2 == 1;
        match (values, language) {
            (Some(v), Language::PromQL) if regex_matcher && v.is_empty() => ".*".into(),
            (Some(v), Language::PromQL) if regex_matcher => prom_regex(&v),
            (Some(v), Language::Lucene) if v.len() == 1 => {
                let phrase = v[0].replace('\\', "\\\\").replace('"', "\\\"");
                let lucene = match in_phrase {
                    true => phrase,
                    false => format!("\"{phrase}\""),
                };
                // The Lucene text sits inside the DataPrime `lucene '…'` literal.
                dp_escape(&lucene)
            }
            _ => {
                ok = false;
                whole
            }
        }
    });
    ok.then(|| out.into_owned())
}

/// The dashboard's own relative time frame, else the last hour.
fn dashboard_range(dash: &Value, now: DateTime<Utc>) -> Result<TimeRange> {
    let secs = text(dash.get("relativeTimeFrame"))
        .trim_end_matches('s')
        .parse::<u64>()
        .unwrap_or(0);
    let span = match secs {
        0 => "1h".to_string(),
        s => exact_unit(s),
    };
    range::resolve(&format!("now-{span}"), "now", now)
}

struct Drawn {
    item: Item,
    warnings: Vec<Value>,
    notes: Vec<String>,
}

/// None when cx cannot draw the widget exactly: it is then not shown.
async fn draw_one(
    t: &ExecutionTarget,
    p: &Planned,
    vars: &Vars,
    filtered: &[String],
    range: &TimeRange,
) -> Option<Drawn> {
    if let Kind::Markdown(text) = &p.kind {
        let lines = markdown_lines(text);
        let card = Widget::Card {
            title: p.title.clone(),
            lines,
        };
        return Some(Drawn {
            item: card.into(),
            warnings: vec![],
            notes: vec![],
        });
    }
    if matches!(p.kind, Kind::Unsupported(_)) || uses_filters(p, filtered) {
        return None;
    }
    // Only the first query is drawn, so every drawn number is what the shown query computes.
    let first = p.queries.first()?;
    let query = QueryInfo {
        // Builder queries run as DataPrime.
        language: match first.language {
            Language::Lucene => Language::DataPrime,
            l => l,
        },
        text: resolve_vars(&first.text, first.language, vars, range)?,
    };
    let more_queries = (p.queries.len() > 1).then(|| {
        format!(
            "{}: only the first of {} queries is drawn",
            p.title,
            p.queries.len()
        )
    });
    let (widget, warnings, note) = match run(t, &p.kind, &p.title, &query, range).await {
        Ok((Widget::Placeholder { reason, .. }, ..)) if reason == NOT_DRAWN => return None,
        Ok((widget, warnings, note)) => (
            with_unit(retitle(widget, &p.title), p.unit.as_deref()),
            warnings,
            note.map(|n| format!("{}: {n}", p.title)),
        ),
        Err(e) => (
            Widget::Placeholder {
                title: p.title.clone(),
                reason: query_failed(e),
                url: None,
            },
            vec![],
            None,
        ),
    };
    Some(Drawn {
        item: Item {
            widget,
            query: Some(query),
        },
        warnings,
        notes: more_queries.into_iter().chain(note).collect(),
    })
}

/// The widget, the query warnings, and a note on groups or series not drawn.
async fn run(
    t: &ExecutionTarget,
    kind: &Kind,
    title: &str,
    query: &QueryInfo,
    range: &TimeRange,
) -> Result<(Widget, Vec<Value>, Option<String>)> {
    let (start, end) = (api_time(range.start), api_time(range.end));
    if query.language == Language::PromQL {
        let api = MetricsApi::new(&t.client);
        if *kind == Kind::Line {
            let step = range::bucket(range).1;
            let resp = api.query_range(&query.text, &start, &end, &step).await?;
            if resp.status != "success" {
                bail!("Query returned non-success status: {}", resp.status);
            }
            let widget = line_only(to_widget(&query.text, &resp, range));
            let note = match widget {
                Widget::Line { .. } => more_series(resp.data.result.len()),
                _ => None,
            };
            return Ok((retitle(widget, title), vec![], note));
        }
        let resp = api.query(&query.text, Some(&end)).await?;
        let items = resp
            .data
            .result
            .iter()
            .filter_map(|s| {
                let v = s.value[1].as_str()?.parse::<f64>().ok()?;
                v.is_finite().then(|| (series_name(&s.metric, "value"), v))
            })
            .collect::<Vec<_>>();
        let hidden = items.len().saturating_sub(MAX_BARS);
        let widget = instant_widget(kind, title, items);
        let note = (matches!(widget, Widget::Bars { .. }) && hidden > 0)
            .then(|| format!("+{hidden} groups not drawn"));
        return Ok((widget, vec![], note));
    }
    let res = DataprimeApi::new(&t.client)
        .with_silent_warnings()
        .query_generic(
            &query.text,
            &start,
            &end,
            ROW_LIMIT,
            t.cfg.default_tier,
            "logs",
        )
        .await?;
    if truncated(&res.raw_results, &res.warnings, ROW_LIMIT) {
        return Ok((too_many_rows(title), res.warnings, None));
    }
    let (widget, note) = match kind {
        Kind::Stat => (stat_from_rows(title, &res.raw_results), None),
        Kind::StatCard { value, category } => (
            stat_card_rows(title, &res.raw_results, value, category.as_deref()),
            None,
        ),
        Kind::Line => {
            let (w, note) = auto_widget(title, &res.raw_results, range);
            (line_only(w), note)
        }
        _ => auto_widget(title, &res.raw_results, range),
    };
    Ok((widget, res.warnings, note))
}

fn instant_widget(kind: &Kind, title: &str, mut items: Vec<(String, f64)>) -> Widget {
    let title = title.to_string();
    if items.is_empty() {
        return Widget::Placeholder {
            title,
            reason: NO_DATA.into(),
            url: None,
        };
    }
    items.sort_by(|a, b| b.1.total_cmp(&a.1));
    match (kind, &items[..]) {
        (Kind::Stat | Kind::StatCard { category: None, .. }, [(_, v)]) => Widget::Stat {
            title,
            value: compact(*v),
            tone: Tone::Total,
            sub: None,
        },
        (Kind::Stat | Kind::StatCard { category: None, .. }, _) => Widget::Placeholder {
            title,
            reason: NOT_DRAWN.into(),
            url: None,
        },
        (Kind::Share, _) => Widget::Share {
            title,
            items: items
                .into_iter()
                .enumerate()
                .map(|(i, (n, v))| (n, v, Tone::Series(i as u8)))
                .collect(),
        },
        _ => {
            items.truncate(MAX_BARS);
            Widget::Bars { title, items }
        }
    }
}

/// A line chart draws as a line (or "no data"), never as another shape.
fn line_only(w: Widget) -> Widget {
    match w {
        Widget::Line { .. } | Widget::Placeholder { .. } => w,
        // draw_one sets the widget title.
        _ => Widget::Placeholder {
            title: String::new(),
            reason: NOT_DRAWN.into(),
            url: None,
        },
    }
}

/// A gauge or stat shows the numeric column of the first row.
/// serde_json sorts keys, so with several numeric columns the last one is unknown: not drawn.
fn stat_from_rows(title: &str, rows: &[Value]) -> Widget {
    let placeholder = |reason: &str| Widget::Placeholder {
        title: title.into(),
        reason: reason.into(),
        url: None,
    };
    let Some(first) = rows.first().and_then(Value::as_object) else {
        return placeholder(NO_DATA);
    };
    match first.values().filter_map(Value::as_f64).collect::<Vec<_>>()[..] {
        [v] => Widget::Stat {
            title: title.into(),
            value: compact(v),
            tone: Tone::Total,
            sub: None,
        },
        _ => placeholder(NOT_DRAWN),
    }
}

/// One tile from the value column of one row, or one bar per category value.
fn stat_card_rows(title: &str, rows: &[Value], value: &str, category: Option<&str>) -> Widget {
    let not_drawn = || Widget::Placeholder {
        title: title.into(),
        reason: NOT_DRAWN.into(),
        url: None,
    };
    let number = |row: &Value| row.get(value).and_then(Value::as_f64);
    match (category, rows) {
        (_, []) => Widget::Placeholder {
            title: title.into(),
            reason: NO_DATA.into(),
            url: None,
        },
        (None, [row]) => match number(row) {
            Some(v) => Widget::Stat {
                title: title.into(),
                value: compact(v),
                tone: Tone::Total,
                sub: None,
            },
            None => not_drawn(),
        },
        (None, _) => not_drawn(),
        (Some(c), _) => {
            let items: Option<Vec<(String, f64)>> = rows
                .iter()
                .map(|row| {
                    let name = match row.get(c)? {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    Some((name, number(row)?))
                })
                .collect();
            match items {
                Some(items) => instant_widget(&Kind::Bars, title, items),
                None => not_drawn(),
            }
        }
    }
}

/// shortcut: only USD gets a sign; add units when the gauge unit list is pinned.
fn with_unit(w: Widget, unit: Option<&str>) -> Widget {
    match (w, unit) {
        (
            Widget::Stat {
                title,
                value,
                tone,
                sub,
            },
            Some("UNIT_USD"),
        ) => Widget::Stat {
            title,
            value: match value.strip_prefix('-') {
                Some(abs) => format!("-${abs}"),
                None => format!("${value}"),
            },
            tone,
            sub,
        },
        (w, _) => w,
    }
}

fn retitle(mut w: Widget, new: &str) -> Widget {
    match &mut w {
        Widget::Stat { title, .. }
        | Widget::Line { title, .. }
        | Widget::Bars { title, .. }
        | Widget::Share { title, .. }
        | Widget::Histogram { title, .. }
        | Widget::Heatmap { title, .. }
        | Widget::Table { title, .. }
        | Widget::Waterfall { title, .. }
        | Widget::Placeholder { title, .. }
        | Widget::Card { title, .. } => *title = new.into(),
        Widget::Section { .. } => {}
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::metrics::api::PromQueryRangeResponse;
    use crate::commands::visualize::range;
    use crate::commands::visualize::view::Language;
    use chrono::TimeZone;
    use serde_json::json;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 16, 10, 0, 0).unwrap()
    }

    fn fixture() -> Value {
        json!({"dashboard": {
            "name": "Shop",
            "relativeTimeFrame": "172800s",
            "variables": [
                {"name": "svc", "definition": {"multiSelect": {"selection": {"list": {"values": ["cart"]}}}}},
                {"name": "env", "definition": {"multiSelect": {"selection": {"all": {}}}}}
            ],
            "layout": {"sections": [
                {"options": {"custom": {"name": "Traffic"}}, "rows": [{"widgets": [
                    {"title": "Requests", "definition": {"lineChart": {"queryDefinitions": [
                        {"query": {"metrics": {"promqlQuery": {"value": "sum(rate(a[5m]))"}, "filters": []}}},
                        {"query": {"metrics": {"promqlQuery": {"value": "sum(rate(b[5m]))"}}}}
                    ]}}},
                    {"title": "Up ", "definition": {"gauge": {"query": {"metrics": {"promqlQuery": {"value": "count(up)"}}}}}}
                ]}]},
                {"options": {"custom": {"name": "Logs"}}, "rows": [{"widgets": [
                    {"title": "By path", "definition": {"pieChart": {"query": {"logs": {
                        "luceneQuery": {"value": "status:500"}, "aggregation": {"count": {}},
                        "filters": [], "groupNamesFields": [{"keypath": ["http", "path"], "scope": "DATASET_SCOPE_USER_DATA"}]
                    }}}}},
                    {"title": "Top", "definition": {"dynamic": {"visualization": {"table": {}}, "queryDefinitions": [
                        {"query": {"dataprime": {"dataprimeQuery": {"text": "source logs | countby $l.subsystemname"}}}}
                    ]}}},
                    {"title": "Notes", "definition": {"markdown": {"markdownText": "hi"}}}
                ]}]}
            ]}
        }})
    }

    #[test]
    fn plan_reads_sections_and_titles() {
        let p = plan_widgets(&fixture());
        let got: Vec<_> = p
            .iter()
            .map(|p| (p.section.as_deref(), p.title.as_str(), p.kind.clone()))
            .collect();
        assert_eq!(
            got,
            [
                (Some("Traffic"), "Requests", Kind::Line),
                (Some("Traffic"), "Up", Kind::Stat),
                (Some("Logs"), "By path", Kind::Share),
                (Some("Logs"), "Top", Kind::Table),
                (Some("Logs"), "Notes", Kind::Markdown("hi".into())),
            ]
        );
        assert_eq!(p[0].queries.len(), 2);
        assert_eq!(p[0].queries[1].language, Language::PromQL);
        assert_eq!(
            p[3].queries[0].text,
            "source logs | countby $l.subsystemname"
        );
    }

    #[test]
    fn markdown_has_no_query_and_plain_lines() {
        let p = plan_widgets(&fixture());
        assert!(p[4].queries.is_empty());
        assert!(matches!(&p[4].kind, Kind::Markdown(t) if t == "hi"));
    }

    #[test]
    fn markdown_markers_are_stripped_and_capped() {
        let text = "# Title\n\n* **bold** item\nSee [docs](https://x) and `code`\n";
        let lines: Vec<String> = markdown_lines(text)
            .iter()
            .map(|l| l[0].text.clone())
            .collect();
        assert_eq!(lines, ["Title", "• bold item", "See docs and code"]);
        let long = (0..12)
            .map(|i| format!("l{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let lines = markdown_lines(&long);
        assert_eq!(lines.len(), 10);
        assert_eq!(lines[9][0].text, "l9…");
    }

    #[test]
    fn stat_card_is_a_tile_or_bars_by_category() {
        let card = |category: Value| {
            let d = json!({"layout": {"sections": [{"rows": [{"widgets": [{"title": "Logs", "definition": {"dynamic": {
                "visualization": {"statCard": {"valueFields": [{"keypath": ["count_0"]}], "categoryFields": category}},
                "queryDefinitions": [{"query": {"dataprime": {"dataprimeQuery": {"text": "source logs | count"}}}}]
            }}}]}]}]}});
            plan_widgets(&d)[0].kind.clone()
        };
        let tile = card(json!([]));
        assert_eq!(
            tile,
            Kind::StatCard {
                value: "count_0".into(),
                category: None
            }
        );
        let by_severity = card(json!([{"keypath": ["severity"]}]));
        let two = card(json!([{"keypath": ["a"]}, {"keypath": ["b"]}]));
        assert!(matches!(two, Kind::Unsupported(_)));
        let rows = [json!({"count_0": 1234})];
        assert!(matches!(
            stat_card_rows("t", &rows, "count_0", None),
            Widget::Stat { value, .. } if value == "1.23K"
        ));
        let rows = [
            json!({"severity": "Info", "count_0": 5}),
            json!({"severity": "Error", "count_0": 9}),
        ];
        assert!(matches!(
            stat_card_rows("t", &rows, "count_0", None),
            Widget::Placeholder { reason, .. } if reason == NOT_DRAWN
        ));
        let Kind::StatCard { category, .. } = by_severity else {
            panic!("stat card")
        };
        let Widget::Bars { items, .. } = stat_card_rows("t", &rows, "count_0", category.as_deref())
        else {
            panic!("bars")
        };
        assert_eq!(
            items,
            [("Error".to_string(), 9.0), ("Info".to_string(), 5.0)]
        );
    }

    #[test]
    fn dynamic_visualization_maps_kind() {
        let kind = |vis: &str| {
            let d = json!({"layout": {"sections": [{"rows": [{"widgets": [{"title": "x", "definition": {"dynamic": {
                "visualization": {vis: {}},
                "queryDefinitions": [{"query": {"dataprime": {"dataprimeQuery": {"text": "source logs | count"}}}}]
            }}}]}]}]}});
            plan_widgets(&d)[0].kind.clone()
        };
        assert_eq!(kind("table"), Kind::Table);
        assert_eq!(kind("stat"), Kind::Stat);
        assert_eq!(kind("gauge"), Kind::Stat);
        assert_eq!(kind("timeSeriesLinesMulti"), Kind::Line);
        assert_eq!(kind("timeSeriesBars"), Kind::Line);
        assert_eq!(kind("horizontalBars"), Kind::Bars);
        assert_eq!(kind("verticalBars"), Kind::Bars);
        assert_eq!(kind("pieChart"), Kind::Share);
        assert_eq!(kind("geomap"), Kind::Unsupported("dynamic geomap".into()));
    }

    #[test]
    fn lucene_query_wrapped() {
        let p = plan_widgets(&fixture());
        assert_eq!(p[2].queries[0].language, Language::Lucene);
        assert_eq!(
            p[2].queries[0].text,
            "source logs | lucene 'status:500' | groupby $d.http.path as path aggregate count() as count"
        );
        // Builder filters are not mapped: the widget is not drawn.
        let mut f = fixture();
        f.pointer_mut(
            "/dashboard/layout/sections/1/rows/0/widgets/0/definition/pieChart/query/logs/filters",
        )
        .unwrap()
        .as_array_mut()
        .unwrap()
        .push(json!({"operator": {}}));
        assert!(matches!(plan_widgets(&f)[2].kind, Kind::Unsupported(_)));
    }

    #[test]
    fn lucene_line_gets_time_bucket_and_label_scope() {
        let d = json!({"layout": {"sections": [{"rows": [{"widgets": [{"title": "x", "definition": {"lineChart": {
            "queryDefinitions": [{"query": {"logs": {"luceneQuery": {"value": ""}, "aggregations": [{"count": {}}],
                "filters": [], "groupBy": [{"keypath": ["subsystemname"], "scope": "DATASET_SCOPE_LABEL"}]}}}]
        }}}]}]}]}});
        assert_eq!(
            plan_widgets(&d)[0].queries[0].text,
            "source logs | groupby roundTime($m.timestamp, ${__interval}) as time, $l.subsystemname as subsystemname aggregate count() as count"
        );
    }

    #[test]
    fn variable_default_substituted() {
        let r = range::resolve("now-1h", "now", now()).unwrap();
        let mut vars = variables(&fixture()["dashboard"]);
        vars.push(("q".into(), Some(VarValue::Single(r#"a"b'c"#.into()))));
        vars.push((
            "multi".into(),
            Some(VarValue::List(vec!["a".into(), "b'c".into()])),
        ));
        vars.push(("dot".into(), Some(VarValue::Single(r#"a.b"c"#.into()))));
        let prom = |t: &str| resolve_vars(t, Language::PromQL, &vars, &r);
        // Rule checked against the Coralogix UI: All gives `.*`, values give an escaped `v1|v2`.
        assert_eq!(
            prom(r#"up{e=~"{{env}}",s=~"{{svc}}",m=~"${multi}"}[${__range}] / rate(a[${__rate_interval}])"#)
                .as_deref(),
            Some(r#"up{e=~".*",s=~"cart",m=~"a|b'c"}[3600s] / rate(a[1m])"#)
        );
        assert_eq!(
            prom(r#"up{d=~"{{dot}}"}"#).as_deref(),
            Some(r#"up{d=~"a\\.b\"c"}"#)
        );
        // Any other position is not drawn.
        assert_eq!(prom(r#"up{s="{{svc}}"}"#), None);
        assert_eq!(prom(r#"up{e="{{env}}"}"#), None);
        assert_eq!(prom(r#"up{s=~"x{{svc}}"}"#), None);
        assert_eq!(prom("up{s=~${svc}}"), None);
        assert_eq!(prom(r#"up{e=~"${nope}"}"#), None);
        // Lucene: one value as an escaped phrase, or escaped inside a phrase.
        let lucene = |t: &str| resolve_vars(t, Language::Lucene, &vars, &r);
        assert_eq!(
            lucene("source logs | lucene 'svc:${q} OR x'").as_deref(),
            Some(r#"source logs | lucene 'svc:"a\\"b\'c" OR x'"#)
        );
        assert_eq!(
            lucene(r#"source logs | lucene 'svc:"pre ${svc}"'"#).as_deref(),
            Some(r#"source logs | lucene 'svc:"pre cart"'"#)
        );
        assert_eq!(lucene("source logs | lucene 'svc:${multi}'"), None);
        // `$p.` is typed: null for All, an array for multi-select, a string for one value.
        let dp = |t: &str| resolve_vars(t, Language::DataPrime, &vars, &r);
        assert_eq!(
            dp("filter $p.env == null || $d.c.inArray($p.env)").as_deref(),
            Some("filter null == null || $d.c.inArray(null)")
        );
        assert_eq!(
            dp("filter $d.c.inArray($p.svc) || $d.c.inArray($p.multi)").as_deref(),
            Some(r"filter $d.c.inArray(['cart']) || $d.c.inArray(['a', 'b\'c'])")
        );
        assert_eq!(
            dp("filter $d.c == $p.q").as_deref(),
            Some(r#"filter $d.c == 'a"b\'c'"#)
        );
        assert_eq!(dp("filter $d.c == $p.nope"), None);
        assert_eq!(dp("filter $d.c == ${svc}"), None);
        assert_eq!(
            dp("source logs | filter $d.svcx == 1").as_deref(),
            Some("source logs | filter $d.svcx == 1")
        );
    }

    #[test]
    fn non_line_promql_needs_an_instant_value() {
        let ok = |m: Value| instant_value(&m);
        assert!(ok(json!({"promqlQueryType": "PROM_QL_QUERY_TYPE_INSTANT"})));
        assert!(ok(json!({"aggregation": "AGGREGATION_UNSPECIFIED"})));
        assert!(ok(
            json!({"promqlQueryType": "PROM_QL_QUERY_TYPE_RANGE", "aggregation": "AGGREGATION_LAST"})
        ));
        assert!(!ok(json!({"promqlQueryType": "PROM_QL_QUERY_TYPE_RANGE"})));
        assert!(!ok(
            json!({"promqlQueryType": "PROM_QL_QUERY_TYPE_INSTANT", "aggregation": "AGGREGATION_AVG"})
        ));
        let gauge = |metrics: Value| {
            let d = json!({"layout": {"sections": [{"rows": [{"widgets": [{"title": "g",
                "definition": {"gauge": {"query": {"metrics": metrics}}}}]}]}]}});
            plan_widgets(&d)[0].kind.clone()
        };
        let avg = json!({"promqlQuery": {"value": "up"}, "aggregation": "AGGREGATION_AVG"});
        assert!(matches!(gauge(avg), Kind::Unsupported(_)));
    }

    #[test]
    fn variables_read_all_empty_and_lists() {
        let d = json!({"variables": [
            {"name": "a", "definition": {"multiSelect": {"selection": {"all": {}}}}},
            {"name": "b", "definition": {"multiSelect": {"selection": {"list": {"values": []}}}}},
            {"name": "c", "definition": {"multiSelect": {"selection": {"list": {"values": ["x", "y"]}}}}}
        ], "variablesV2": [{"name": "d", "value": {"multiString": {"all": {}}}}]});
        assert_eq!(
            variables(&d),
            vec![
                ("a".to_string(), Some(VarValue::Null)),
                ("b".to_string(), Some(VarValue::Null)),
                (
                    "c".to_string(),
                    Some(VarValue::List(vec!["x".into(), "y".into()]))
                ),
                ("d".to_string(), Some(VarValue::Null)),
            ]
        );
    }

    #[test]
    fn gauge_rows_become_stat_with_usd_sign() {
        let rows = [json!({"currency": "USD", "totalAmount": 295957.97})];
        let w = with_unit(
            retitle(stat_from_rows("auto", &rows), "Total USD Revenue"),
            Some("UNIT_USD"),
        );
        let Widget::Stat { title, value, .. } = w else {
            panic!("not stat: {w:?}")
        };
        assert_eq!(
            (title.as_str(), value.as_str()),
            ("Total USD Revenue", "$295.96K")
        );
        let two = [json!({"a": 1, "b": 2})];
        assert!(
            matches!(stat_from_rows("t", &two), Widget::Placeholder { reason, .. } if reason == NOT_DRAWN)
        );
        assert!(
            matches!(stat_from_rows("t", &[]), Widget::Placeholder { reason, .. } if reason == NO_DATA)
        );
    }

    #[test]
    fn line_chart_draws_line_or_placeholder() {
        let r = range::resolve("now-1h", "now", now()).unwrap();
        let rows = [
            json!({"currency": "USD", "amount": 3.0}),
            json!({"currency": "EUR", "amount": 2.0}),
        ];
        let w = line_only(auto_widget("t", &rows, &r).0);
        assert!(matches!(w, Widget::Placeholder { reason, .. } if reason == NOT_DRAWN));
        let w = line_only(auto_widget("t", &[], &r).0);
        assert!(matches!(w, Widget::Placeholder { reason, .. } if reason == NO_DATA));
        let ts = |m: u32| format!("2026-12-16T09:{m:02}:00Z");
        let rows = [
            json!({"t": ts(0), "n": 1}),
            json!({"t": ts(10), "n": 2}),
            json!({"t": ts(20), "n": 3}),
        ];
        assert!(matches!(
            line_only(auto_widget("t", &rows, &r).0),
            Widget::Line { .. }
        ));
    }

    #[test]
    fn kind_guards_and_literal_refs() {
        let r = range::resolve("2026-12-16T09:00:00Z", "2026-12-16T10:00:00Z", now()).unwrap();
        let resp: PromQueryRangeResponse = serde_json::from_value(json!({"status": "success",
        "data": {"resultType": "matrix", "result": [
            {"metric": {"le": "0.5"}, "values": [[1_797_411_600, "1"], [1_797_411_660, "2"]]},
            {"metric": {"le": "+Inf"}, "values": [[1_797_411_600, "3"], [1_797_411_660, "4"]]}
        ]}}))
        .unwrap();
        assert!(
            matches!(line_only(to_widget("x_bucket", &resp, &r)), Widget::Placeholder { reason, .. } if reason == NOT_DRAWN)
        );
        let two = vec![("a".to_string(), 1.0), ("b".to_string(), 2.0)];
        assert!(
            matches!(instant_widget(&Kind::Stat, "t", two), Widget::Placeholder { reason, .. } if reason == NOT_DRAWN)
        );
        let vars = variables(&fixture()["dashboard"]);
        let dp = |t: &str| resolve_vars(t, Language::DataPrime, &vars, &r);
        assert_eq!(dp("filter $d.msg ~ 'svc is $p.svc'"), None);
        assert_eq!(dp(r#"filter $d.msg ~ "it\"s $p.svc""#), None);
        assert_eq!(
            dp("filter $d.a == 'x' && $d.c.inArray($p.svc)").as_deref(),
            Some("filter $d.a == 'x' && $d.c.inArray(['cart'])")
        );
        let stat = |v: &str| Widget::Stat {
            title: "t".into(),
            value: v.into(),
            tone: Tone::Total,
            sub: None,
        };
        let Widget::Stat { value, .. } = with_unit(stat("-5"), Some("UNIT_USD")) else {
            panic!()
        };
        assert_eq!(value, "-$5");
    }

    #[test]
    fn mixed_query_widget_is_not_drawn() {
        let d = json!({"layout": {"sections": [{"rows": [{"widgets": [{"title": "x", "definition": {"lineChart": {
            "queryDefinitions": [
                {"query": {"metrics": {"promqlQuery": {"value": "up"}}}},
                {"query": {"dataprime": {"dataprimeQuery": {"text": "source logs | count"}}}}
            ]
        }}}]}]}]}});
        assert_eq!(
            plan_widgets(&d)[0].kind,
            Kind::Unsupported("lineChart".into())
        );
        assert!(plan_widgets(&d)[0].queries.is_empty());
    }

    #[test]
    fn builder_fields_not_mapped_fail_closed() {
        let plan = |extra: Value| {
            let mut l =
                json!({"luceneQuery": {"value": "x"}, "aggregation": {"count": {}}, "filters": []});
            l.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            let d = json!({"layout": {"sections": [{"rows": [{"widgets": [{"title": "x",
                "definition": {"pieChart": {"query": {"logs": l}}}}]}]}]}});
            plan_widgets(&d)[0].kind.clone()
        };
        let field = json!({"keypath": ["a"], "scope": "DATASET_SCOPE_LABEL"});
        assert_eq!(
            plan(json!({"groupBy": [field.clone()], "datasets": []})),
            Kind::Share
        );
        for extra in [
            json!({"groupBy": ["legacy"]}),
            json!({"stackedGroupNameField": field}),
            json!({"stackedGroupName": "a"}),
            json!({"groupNames": [{"tagField": "http.url"}]}),
            json!({"groupBys": [{"keypath": ["a"], "scope": "DATASET_SCOPE_OTHER"}]}),
            json!({"logsAggregation": {"sum": {}}}),
            json!({"somethingNew": 1}),
        ] {
            assert!(
                matches!(plan(extra.clone()), Kind::Unsupported(_)),
                "{extra}"
            );
        }
    }

    #[test]
    fn dashboard_filters_mark_their_source() {
        let f = |source: Value, enabled: bool| json!({"source": source, "enabled": enabled});
        let vals =
            |v: Value| json!({"operator": {"equals": {"selection": {"list": {"values": v}}}}});
        let dash = json!({"filters": [
            f(json!({"metrics": vals(json!(["a"]))}), true),
            f(json!({"logs": vals(json!([]))}), true),
            f(json!({"spans": vals(json!(["b"]))}), false),
            f(json!({"logs": {"operator": {"equals": {"selection": {"all": {}}}}}}), true),
        ]});
        let filtered = filtered_sources(&dash);
        assert_eq!(filtered, ["metrics"]);
        let p = plan_widgets(&fixture());
        assert!(uses_filters(&p[0], &filtered));
        assert!(!uses_filters(&p[3], &filtered));
        assert!(uses_filters(&p[3], &["logs".to_string()]));
    }

    #[test]
    fn widget_filter_case_insensitive() {
        let kept = filter_widgets(plan_widgets(&fixture()), "requests").unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].title, "Requests");
        assert_eq!(
            filter_widgets(plan_widgets(&fixture()), " UP")
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn widget_filter_unknown_lists_titles() {
        let err = filter_widgets(plan_widgets(&fixture()), "Nope").unwrap_err();
        assert_eq!(
            err.to_string(),
            "no widget named \"Nope\"; widgets: Requests, Up, By path, Top, Notes"
        );
    }

    #[test]
    fn relative_time_frame_used_when_flags_default() {
        let r = dashboard_range(&fixture()["dashboard"], now()).unwrap();
        assert_eq!(r.label, "last 2d");
        assert_eq!((r.end - r.start).num_hours(), 48);
        let r = dashboard_range(&json!({"relativeTimeFrame": "0s"}), now()).unwrap();
        assert_eq!(r.label, "last 1h");
    }
}
