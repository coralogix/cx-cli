use anyhow::Result;
use serde::Serialize;
use serde_json::{json, Value};

use crate::config::OutputFormat;

pub const TOO_MANY_ROWS: &str = "Too many rows for this range. Use a shorter --start.";

/// True when a DataPrime result hit its row limit, so a chart of it would be cut.
pub fn truncated(rows: &[Value], warnings: &[Value], limit: u32) -> bool {
    rows.len() >= limit as usize
        || warnings
            .iter()
            .any(|w| w.get("numberOfResultsLimitWarning").is_some())
}

pub fn too_many_rows(title: &str) -> Widget {
    Widget::Placeholder {
        title: title.into(),
        reason: TOO_MANY_ROWS.into(),
        url: None,
    }
}

/// `query failed: ` and the first line of the error.
pub fn query_failed(e: impl std::fmt::Display) -> String {
    let text = format!("{e:#}");
    format!("query failed: {}", text.lines().next().unwrap_or(""))
}

pub fn push_unique(warnings: &mut Vec<Value>, new: impl IntoIterator<Item = Value>) {
    for w in new {
        if !warnings.contains(&w) {
            warnings.push(w);
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct View {
    pub title: String,
    pub subtitle: Option<String>,
    pub range: RangeInfo,
    pub query: Option<QueryInfo>,
    pub widgets: Vec<Item>,
    pub footer: Vec<String>,
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<Value>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct Item {
    #[serde(flatten)]
    pub widget: Widget,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query: Option<QueryInfo>,
}

impl From<Widget> for Item {
    fn from(widget: Widget) -> Self {
        Item {
            widget,
            query: None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct RangeInfo {
    pub start: String,
    pub end: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct QueryInfo {
    pub language: Language,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    DataPrime,
    Lucene,
    #[serde(rename = "promql")]
    PromQL,
}

impl Language {
    pub fn label(&self) -> &'static str {
        match self {
            Language::DataPrime => "DataPrime",
            Language::Lucene => "Lucene",
            Language::PromQL => "PromQL",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Widget {
    Stat {
        title: String,
        value: String,
        tone: Tone,
        sub: Option<String>,
    },
    Line {
        title: String,
        x_labels: Vec<String>,
        unit: Option<String>,
        series: Vec<Series>,
    },
    Bars {
        title: String,
        items: Vec<(String, f64)>,
    },
    Share {
        title: String,
        items: Vec<(String, f64, Tone)>,
    },
    Histogram {
        title: String,
        x_labels: Vec<String>,
        series: Vec<(String, Tone)>,
        columns: Vec<Vec<f64>>,
    },
    Heatmap {
        title: String,
        x_labels: Vec<String>,
        row_labels: Vec<String>,
        cells: Vec<Vec<f64>>,
    },
    Table {
        title: String,
        columns: Vec<Column>,
        rows: Vec<Vec<Cell>>,
        total: Option<u64>,
    },
    Waterfall {
        title: String,
        spans: Vec<WfSpan>,
        legend: Vec<(String, Tone)>,
    },
    Placeholder {
        title: String,
        reason: String,
        url: Option<String>,
    },
    Card {
        title: String,
        lines: Vec<Vec<Span>>,
    },
    Section {
        name: String,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct Span {
    pub text: String,
    pub tone: Option<Tone>,
    pub bold: bool,
    pub badge: bool,
}

impl Span {
    pub fn new(text: impl Into<String>, tone: Option<Tone>, bold: bool) -> Span {
        Span {
            text: text.into(),
            tone,
            bold,
            badge: false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct Series {
    pub name: String,
    pub tone: Tone,
    pub points: Vec<Option<f64>>,
    pub dashed: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct Column {
    pub name: String,
    pub width: u16,
    pub right: bool,
    pub min_total_width: u16,
    /// Takes an even part of the free table width.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub grow: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct Cell {
    pub text: String,
    pub tone: Option<Tone>,
    pub badge: bool,
}

impl Cell {
    pub fn new(text: impl Into<String>, tone: Option<Tone>) -> Cell {
        Cell {
            text: text.into(),
            tone,
            badge: false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct WfSpan {
    pub depth: u16,
    pub name: String,
    pub start_us: u64,
    pub duration_us: u64,
    pub error: bool,
    pub tone: Tone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    Total,
    Error,
    Critical,
    Warning,
    Info,
    Debug,
    Ok,
    Guard,
    Series(u8),
    Rank(u8),
    Dim,
}

/// One profile gives the bare view; several give `{profile, view}` entries.
fn data_value(views: &[(String, View)]) -> Result<Value> {
    if let [(_, view)] = views {
        return Ok(serde_json::to_value(view)?);
    }
    let rows = views
        .iter()
        .map(|(profile, view)| Ok(json!({"profile": profile, "view": view})))
        .collect::<Result<Vec<_>>>()?;
    Ok(Value::Array(rows))
}

pub fn data_text(views: &[(String, View)], output: OutputFormat) -> Result<String> {
    let value = data_value(views)?;
    Ok(match output {
        OutputFormat::Toon => toon_format::encode_default(&value)
            .map_err(|e| anyhow::anyhow!("TOON encoding failed: {e}"))?,
        _ => serde_json::to_string_pretty(&value)?,
    })
}

pub fn render_data(views: &[(String, View)], output: OutputFormat) -> Result<()> {
    println!("{}", data_text(views, output)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn stat() -> Widget {
        Widget::Stat {
            title: "Total".into(),
            value: "5".into(),
            tone: Tone::Total,
            sub: None,
        }
    }

    #[test]
    fn stat_serializes_with_type_tag() {
        assert_eq!(serde_json::to_value(stat()).unwrap()["type"], "stat");
    }

    #[test]
    fn item_flattens_widget_and_query() {
        let item = Item {
            widget: stat(),
            query: Some(QueryInfo {
                language: Language::PromQL,
                text: "up".into(),
            }),
        };
        let v = serde_json::to_value(item).unwrap();
        assert_eq!(v["type"], "stat");
        assert_eq!(v["query"]["language"], "promql");
        assert!(serde_json::to_value(Item::from(stat()))
            .unwrap()
            .get("query")
            .is_none());
    }

    #[test]
    fn view_carries_query_range_and_url() {
        let view = View {
            title: "Logs".into(),
            subtitle: None,
            range: RangeInfo {
                start: "2026-01-01T00:00:00Z".into(),
                end: "2026-01-01T01:00:00Z".into(),
                label: "last 1h".into(),
            },
            query: Some(QueryInfo {
                language: Language::Lucene,
                text: "error".into(),
            }),
            widgets: vec![stat().into()],
            footer: vec![],
            warnings: vec![],
            url: Some("https://x".into()),
        };
        let v = serde_json::to_value(&view).unwrap();
        assert_eq!(v["query"]["language"], "lucene");
        assert_eq!(v["range"]["label"], "last 1h");
        assert_eq!(v["url"], "https://x");
        assert_eq!(v["widgets"][0]["type"], "stat");
    }

    #[test]
    fn row_limit_or_limit_warning_is_truncated() {
        let row = json!({});
        assert!(!truncated(std::slice::from_ref(&row), &[], 2));
        assert!(truncated(&[row.clone(), row.clone()], &[], 2));
        let warn = json!({"numberOfResultsLimitWarning": {"numberOfResultsLimit": 2}});
        assert!(truncated(&[row], &[warn], 2));
        assert_eq!(
            query_failed(anyhow::anyhow!("bad\nmore")),
            "query failed: bad"
        );
    }

    #[test]
    fn language_labels() {
        assert_eq!(Language::PromQL.label(), "PromQL");
        assert_eq!(Language::DataPrime.label(), "DataPrime");
        assert_eq!(Language::Lucene.label(), "Lucene");
    }

    #[test]
    fn data_value_single_profile_is_object_and_multi_is_array() {
        let view = || View {
            title: "t".into(),
            subtitle: None,
            range: RangeInfo {
                start: "a".into(),
                end: "b".into(),
                label: "c".into(),
            },
            query: None,
            widgets: vec![],
            footer: vec![],
            warnings: vec![],
            url: None,
        };
        let one = data_value(&[("p".into(), view())]).unwrap();
        assert_eq!(one["title"], "t");
        let two = data_value(&[("p".into(), view()), ("q".into(), view())]).unwrap();
        assert_eq!(two[1], json!({"profile": "q", "view": one}));
    }
}
