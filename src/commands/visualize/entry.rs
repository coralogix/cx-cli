//! `-o visualize` entry points: one per command that can draw.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{bail, Result};
use chrono::{DateTime, SecondsFormat, Utc};

use super::draw::fmt_num;
use super::range;
use super::view::{Language, QueryInfo, RangeInfo, Tone, View, Widget};
use super::{alert, case, dashboard, logs, metrics, present, saved_view, spans, trace};
use super::{ColorChoice, CommonArgs};
use crate::commands::metrics::api::MetricsApi;
use crate::console_url::metrics_explorer_url;
use crate::execution::ExecutionTarget;
use crate::Tier;

pub const UNSUPPORTED: &str = "`-o visualize` works only with: logs, spans, metrics query, metrics query-range, views get, dashboards get, cases get, alerts get";

const MAX_BARS: usize = 20;

/// Flags of `-o visualize` that every command that draws accepts.
#[derive(clap::Args, Clone, Debug, Default)]
#[command(next_help_heading = "Visualize Options")]
pub struct VisualizeFlags {
    /// Open the Coralogix link in the browser. Needs -o visualize.
    #[arg(long)]
    pub open: bool,
}

impl VisualizeFlags {
    /// The flag given, for the "needs -o visualize" error.
    pub fn used(&self) -> Option<&'static str> {
        self.open.then_some("--open")
    }

    fn common(&self, start: &str, end: &str) -> CommonArgs {
        CommonArgs {
            start: Some(start.into()),
            end: Some(end.into()),
            open: self.open,
            show_queries: false,
            color: ColorChoice::Auto,
        }
    }
}

/// Time range of an entity drawn with `-o visualize`.
#[derive(clap::Args, Clone, Debug, Default)]
#[command(next_help_heading = "Visualize Options")]
pub struct VisualizeRange {
    /// Start time in ISO 8601 or relative format. e.g. "now-6h". Needs -o visualize.
    #[arg(long)]
    pub start: Option<String>,

    /// End time in ISO 8601 or relative format. Needs -o visualize.
    #[arg(long)]
    pub end: Option<String>,
}

impl VisualizeRange {
    pub fn used(&self) -> Option<&'static str> {
        (self.start.as_ref().map(|_| "--start")).or(self.end.as_ref().map(|_| "--end"))
    }

    fn given(&self) -> bool {
        self.used().is_some()
    }

    fn start(&self) -> &str {
        self.start.as_deref().unwrap_or("now-1h")
    }

    fn end(&self) -> &str {
        self.end.as_deref().unwrap_or("now")
    }
}

pub async fn logs(
    targets: &[Arc<ExecutionTarget>],
    query: &str,
    tier: Option<Tier>,
    start: &str,
    end: &str,
    flags: &VisualizeFlags,
) -> Result<()> {
    let range = range::resolve(start, end, Utc::now())?;
    present(targets, &flags.common(start, end), None, |t| {
        let range = range.clone();
        async move { logs::build(&t, query, tier, &range).await }
    })
    .await
}

/// `cx spans`: a span table, or with `--trace` one trace as a waterfall.
pub async fn spans(
    targets: &[Arc<ExecutionTarget>],
    query: Option<&str>,
    trace_id: Option<&str>,
    tier: Option<Tier>,
    start: &str,
    end: &str,
    flags: &VisualizeFlags,
) -> Result<()> {
    let range = range::resolve(start, end, Utc::now())?;
    let common = flags.common(start, end);
    match trace_id {
        Some(id) => {
            present(targets, &common, None, |t| {
                let range = range.clone();
                async move { trace::build(&t, id, &range).await }
            })
            .await
        }
        None => {
            let query = query.unwrap_or_default();
            present(targets, &common, None, |t| {
                let range = range.clone();
                async move { spans::build(&t, query, tier, &range).await }
            })
            .await
        }
    }
}

pub async fn metrics_range(
    targets: &[Arc<ExecutionTarget>],
    expr: &str,
    start: &str,
    end: &str,
    flags: &VisualizeFlags,
) -> Result<()> {
    let range = range::resolve(start, end, Utc::now())?;
    present(targets, &flags.common(start, end), None, |t| {
        let range = range.clone();
        async move { metrics::build(&t, expr, &range).await }
    })
    .await
}

/// `cx metrics query`: one value as a stat tile, several as bars.
pub async fn metrics_instant(
    targets: &[Arc<ExecutionTarget>],
    expr: &str,
    time: Option<&str>,
    flags: &VisualizeFlags,
) -> Result<()> {
    let at = match time {
        Some(t) => crate::time::parse_datetime_at(t, Utc::now())?,
        None => Utc::now(),
    };
    present(
        targets,
        &flags.common("now-1h", "now"),
        None,
        |t| async move { instant_view(&t, expr, at).await },
    )
    .await
}

async fn instant_view(t: &ExecutionTarget, expr: &str, at: DateTime<Utc>) -> Result<View> {
    let at_text = at.to_rfc3339_opts(SecondsFormat::Millis, true);
    let resp = MetricsApi::new(&t.client)
        .query(expr, Some(&at_text))
        .await?;
    if resp.status != "success" {
        bail!("Query returned non-success status: {}", resp.status);
    }
    let items = resp
        .data
        .result
        .iter()
        .filter_map(|s| {
            let v = s.value[1].as_str()?.parse::<f64>().ok()?;
            v.is_finite().then(|| (series_name(&s.metric), v))
        })
        .collect();
    let url = t.console_base().await.map(|base| {
        let to = at.timestamp_millis();
        metrics_explorer_url(&base, expr, to - 3_600_000, to)
    });
    Ok(View {
        title: "Metrics".into(),
        subtitle: None,
        range: RangeInfo {
            start: at.to_rfc3339_opts(SecondsFormat::Secs, true),
            end: at.to_rfc3339_opts(SecondsFormat::Secs, true),
            label: "instant".into(),
        },
        query: Some(QueryInfo {
            language: Language::PromQL,
            text: expr.into(),
        }),
        widgets: vec![instant_widget(items).into()],
        footer: vec![],
        url,
        warnings: vec![],
    })
}

fn instant_widget(mut items: Vec<(String, f64)>) -> Widget {
    items.sort_by(|a, b| b.1.total_cmp(&a.1));
    match &items[..] {
        [] => Widget::Placeholder {
            title: "Value".into(),
            reason: "No data at this time.".into(),
            url: None,
        },
        [(_, v)] => Widget::Stat {
            title: "Value".into(),
            value: fmt_num(*v),
            tone: Tone::Total,
            sub: None,
        },
        _ => {
            items.truncate(MAX_BARS);
            Widget::Bars {
                title: "Value".into(),
                items,
            }
        }
    }
}

fn series_name(metric: &HashMap<String, String>) -> String {
    let mut labels: Vec<_> = metric.iter().filter(|(k, _)| *k != "__name__").collect();
    labels.sort();
    match labels[..] {
        [] => "value".into(),
        [(_, v)] => v.clone(),
        _ => labels
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(","),
    }
}

pub async fn view(
    targets: &[Arc<ExecutionTarget>],
    id: &str,
    when: &VisualizeRange,
    flags: &VisualizeFlags,
) -> Result<()> {
    let now = Utc::now();
    let range = range::resolve(when.start(), when.end(), now)?;
    let given = when.given();
    present(
        targets,
        &flags.common(when.start(), when.end()),
        None,
        |t| {
            let range = range.clone();
            async move { saved_view::build(&t, id, given.then_some(&range), now).await }
        },
    )
    .await
}

pub async fn dashboard(
    targets: &[Arc<ExecutionTarget>],
    id: &str,
    widget: Option<&str>,
    when: &VisualizeRange,
    flags: &VisualizeFlags,
) -> Result<()> {
    let now = Utc::now();
    let range = range::resolve(when.start(), when.end(), now)?;
    let given = when.given();
    present(
        targets,
        &flags.common(when.start(), when.end()),
        None,
        |t| {
            let range = range.clone();
            async move { dashboard::build(&t, id, widget, given.then_some(&range), now).await }
        },
    )
    .await
}

/// The alert chart of a case uses the case window; the header shows the last hour.
pub async fn case(
    targets: &[Arc<ExecutionTarget>],
    id: &str,
    flags: &VisualizeFlags,
) -> Result<()> {
    let range = range::resolve("now-1h", "now", Utc::now())?;
    present(targets, &flags.common("now-1h", "now"), None, |t| {
        let range = range.clone();
        async move { case::build(&t, id, &range).await }
    })
    .await
}

pub async fn alert(
    targets: &[Arc<ExecutionTarget>],
    id: &str,
    when: &VisualizeRange,
    flags: &VisualizeFlags,
) -> Result<()> {
    let range = range::resolve(when.start(), when.end(), Utc::now())?;
    present(
        targets,
        &flags.common(when.start(), when.end()),
        None,
        |t| {
            let range = range.clone();
            async move { alert::build(&t, id, &range).await }
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instant_widget_shape_follows_series_count() {
        assert!(matches!(instant_widget(vec![]), Widget::Placeholder { .. }));
        assert!(
            matches!(instant_widget(vec![("a".into(), 2.0)]), Widget::Stat { value, .. } if value == "2")
        );
        let bars = instant_widget(vec![("a".into(), 1.0), ("b".into(), 3.0)]);
        assert!(matches!(bars, Widget::Bars { items, .. } if items[0].0 == "b"));
    }

    #[test]
    fn used_names_the_first_flag() {
        assert_eq!(VisualizeFlags { open: true }.used(), Some("--open"));
        assert_eq!(VisualizeFlags::default().used(), None);
        let when = VisualizeRange {
            end: Some("now".into()),
            ..Default::default()
        };
        assert_eq!(when.used(), Some("--end"));
    }
}
