use anyhow::{bail, Result};
use chrono::{DateTime, Utc};
use serde_json::Value;

use super::range::{self, TimeRange};
use super::view::{Language, QueryInfo, View};
use super::{logs, spans};
use crate::commands::views::api::ViewsApi;
use crate::console_url::view_url;
use crate::execution::ExecutionTarget;

const FILTERS_NOTE: &str =
    "Filters of the view are not applied here; open the view in Coralogix to see them.";

pub async fn build(
    t: &ExecutionTarget,
    id: &str,
    cli_range: Option<&TimeRange>,
    now: DateTime<Utc>,
) -> Result<View> {
    let raw = ViewsApi::new(&t.client).get(id).await?;
    let v = raw.get("view").unwrap_or(&raw);
    let Some(text) = pick(v, "searchQuery", "query").and_then(Value::as_str) else {
        bail!("saved view '{id}' has no query");
    };
    let name = v.get("name").and_then(Value::as_str).unwrap_or(id);
    let range = match cli_range {
        Some(r) => r.clone(),
        None => view_range(v, now)?,
    };
    let (language, dataprime) = if text.trim_start().starts_with("source ") {
        (Language::DataPrime, text.to_string())
    } else {
        (Language::Lucene, lucene_query(text))
    };
    let shown = QueryInfo {
        language,
        text: text.to_string(),
    };
    let dataset = dataset(text);
    let mut view = match dataset.as_str() {
        "default/spans" => {
            spans::build_with(t, &dataprime, shown, name, None, &range, false).await?
        }
        _ => logs::build_with(t, &dataprime, shown, name, None, &range, false).await?,
    };
    view.footer.push(format!("saved view · {dataset}"));
    view.footer
        .push("--start / --end replace the time range of the view".into());
    // shortcut: view filters ignored, apply when the filter JSON shape is pinned
    if has_filters(v) {
        view.footer.push(FILTERS_NOTE.into());
    }
    view.url = t.console_base().await.map(|base| view_url(&base, id));
    Ok(view)
}

/// `source spans` gives `default/spans`, another source keeps its name, Lucene gives `default/logs`.
fn dataset(text: &str) -> String {
    let source = text.trim_start().strip_prefix("source ").and_then(|r| {
        r.split(|c: char| c.is_whitespace() || c == '|')
            .find(|w| !w.is_empty())
    });
    match source {
        Some("spans") => "default/spans".into(),
        Some("logs") | None => "default/logs".into(),
        Some(other) => other.into(),
    }
}

/// Text for the inside of a DataPrime `'…'` string literal.
pub fn dp_escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('\'', "\\'")
        .replace('\n', "\\n")
}

pub fn lucene_query(q: &str) -> String {
    format!("lucene '{}'", dp_escape(q))
}

/// camelCase first, then snake_case, as the API returns either.
fn pick<'a>(v: &'a Value, parent: &str, key: &str) -> Option<&'a Value> {
    let snake = |s: &str| {
        s.chars().fold(String::new(), |mut o, c| {
            if c.is_ascii_uppercase() {
                o.push('_');
            }
            o.push(c.to_ascii_lowercase());
            o
        })
    };
    [
        (parent.to_string(), key.to_string()),
        (snake(parent), snake(key)),
    ]
    .iter()
    .find_map(|(p, k)| v.get(p)?.get(k))
}

fn view_range(v: &Value, now: DateTime<Utc>) -> Result<TimeRange> {
    let sel = pick(v, "timeSelection", "quickSelection")
        .and_then(|q| q.get("seconds"))
        .and_then(|s| s.as_u64().or_else(|| s.as_str()?.parse().ok()))
        .filter(|&s| s > 0);
    if let Some(s) = sel {
        return range::resolve(&format!("now-{}", exact_unit(s)), "now", now);
    }
    let custom = pick(v, "timeSelection", "customSelection");
    let get = |camel: &str, snake: &str| {
        custom?
            .get(camel)
            .or_else(|| custom?.get(snake))?
            .as_str()
            .map(str::to_string)
    };
    match (get("fromTime", "from_time"), get("toTime", "to_time")) {
        (Some(from), Some(to)) => range::resolve(&from, &to, now),
        _ => range::resolve("now-1h", "now", now),
    }
}

/// 900 gives `15m`: the largest unit that divides the seconds exactly.
pub fn exact_unit(s: u64) -> String {
    [(86_400, "d"), (3_600, "h"), (60, "m")]
        .iter()
        .find(|(n, _)| s.is_multiple_of(*n))
        .map_or_else(|| format!("{s}s"), |(n, u)| format!("{}{u}", s / n))
}

fn has_filters(v: &Value) -> bool {
    let non_empty = |x: &Value| x.as_array().is_some_and(|a| !a.is_empty());
    v.get("filters")
        .is_some_and(|f| non_empty(f) || f.get("filters").is_some_and(non_empty))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lucene_query_is_wrapped_and_escaped() {
        assert_eq!(lucene_query("it's error"), r"lucene 'it\'s error'");
        assert_eq!(lucene_query(r"a\b"), r"lucene 'a\\b'");
        assert_eq!(lucene_query("a\nb"), r"lucene 'a\nb'");
    }

    #[test]
    fn seconds_use_the_largest_exact_unit() {
        assert_eq!(exact_unit(900), "15m");
        assert_eq!(exact_unit(7200), "2h");
        assert_eq!(exact_unit(172_800), "2d");
        assert_eq!(exact_unit(90), "90s");
    }

    #[test]
    fn empty_filters_are_not_filters() {
        assert!(!has_filters(&json!({"filters": {"filters": []}})));
        assert!(!has_filters(&json!({})));
        assert!(has_filters(&json!({"filters": {"filters": [{"a": 1}]}})));
        assert!(has_filters(&json!({"filters": [{"a": 1}]})));
    }
    #[test]
    fn footer_names_the_query_source() {
        assert_eq!(dataset("source spans | filter true"), "default/spans");
        assert_eq!(dataset("  source logs | limit 1"), "default/logs");
        assert_eq!(
            dataset("source system/engine.queries"),
            "system/engine.queries"
        );
        assert_eq!(dataset("error AND cart"), "default/logs");
        assert_eq!(dataset("source spans|filter true"), "default/spans");
        assert_eq!(dataset("source logs|filter true"), "default/logs");
    }
}
