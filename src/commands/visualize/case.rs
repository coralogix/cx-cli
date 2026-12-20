use anyhow::Result;
use chrono::{DateTime, Duration, TimeZone, Utc};
use serde_json::Value;

use super::alert;
use super::range::{self, TimeRange};
use super::view::{query_failed, Item, Span, Tone, View, Widget};
use crate::commands::cases::api::{Case, CasesApi};
use crate::console_url::case_url;
use crate::execution::ExecutionTarget;

const MAX_EVENTS: usize = 12;
const COMMENT_CHARS: usize = 60;

pub async fn build(t: &ExecutionTarget, id: &str, range: &TimeRange) -> Result<View> {
    let api = CasesApi::new(&t.client);
    let raw = api.get(id).await?;
    let case: Case = serde_json::from_value(raw.get("case").unwrap_or(&raw).clone())?;
    let mut events = api.list_events(id, false).await?.events;
    events.sort_by(|a, b| event_time(a).cmp(event_time(b)));
    let assignee = match case.assignee.as_ref().and_then(|a| a.user_id.as_deref()) {
        Some(user) => match api.teammate_directory().await {
            Ok(dir) => Some(dir.email_for(user).unwrap_or(user).to_string()),
            Err(_) => Some(user.to_string()),
        },
        None => None,
    };
    let readable = case.readable_id.clone().unwrap_or_else(|| id.to_string());
    let mut widgets: Vec<Item> = vec![
        Widget::Card {
            title: format!("Case {readable}"),
            lines: case_lines(&case, assignee.as_deref()),
        }
        .into(),
        Widget::Card {
            title: "Timeline".into(),
            lines: timeline_lines(&events),
        }
        .into(),
    ];
    let mut footer = Vec::new();
    let window = case_window(&case, Utc::now());
    match alert_chart(t, &api, id, window.as_ref()).await {
        Some(item) => widgets.push(item),
        None => footer.push("No linked alert chart".to_string()),
    }
    footer.push(format!(
        "Act  cx cases assign {readable} --user <email>   all case actions: cx cases --help"
    ));
    Ok(View {
        title: "Case".into(),
        subtitle: None,
        // The alert chart covers the case window, so the header names it.
        range: range::to_info(window.as_ref().unwrap_or(range)),
        query: None,
        widgets,
        footer,
        url: t.console_base().await.map(|base| case_url(&base, id)),
        warnings: Vec::new(),
    })
}

/// Alert id: last path segment of the first `alertDef` link, without query.
pub fn alert_id_from_deep_links(links: &Value) -> Option<String> {
    let indicators = links
        .get("deepLinks")
        .unwrap_or(links)
        .get("alertIndicators")?;
    let entries: Vec<&Value> = match indicators {
        Value::Object(map) => map.values().collect(),
        Value::Array(list) => list.iter().collect(),
        _ => return None,
    };
    let url = entries.iter().find_map(|e| e.get("alertDef")?.as_str())?;
    let path = url.split('?').next()?;
    path.rsplit('/')
        .find(|seg| !seg.is_empty())
        .map(String::from)
}

/// RFC 3339 text or epoch nanoseconds.
fn time_of(v: &Value) -> Option<DateTime<Utc>> {
    match v {
        Value::String(s) => DateTime::parse_from_rfc3339(s).ok().map(|t| t.to_utc()),
        Value::Number(n) => Some(Utc.timestamp_nanos(n.as_i64()?)),
        _ => None,
    }
}

fn case_window(case: &Case, now: DateTime<Utc>) -> Option<TimeRange> {
    let created = time_of(&Value::String(case.create_time.clone()?))?;
    let resolved = case
        .resolution_details
        .as_ref()
        .and_then(|d| d.get("resolveTime").or_else(|| d.get("resolvedAt")))
        .and_then(time_of);
    let start = created - Duration::minutes(30);
    let end = resolved.filter(|r| *r > created).unwrap_or(now);
    (start < end).then(|| TimeRange {
        start,
        end,
        label: "case window".into(),
        relative_to_now: None,
    })
}

/// None when the case has no linked alert or no time window; a failed alert query is a placeholder.
async fn alert_chart(
    t: &ExecutionTarget,
    api: &CasesApi<'_>,
    id: &str,
    window: Option<&TimeRange>,
) -> Option<Item> {
    let alert_id = alert_id_from_deep_links(&api.deep_links(id).await.ok()?)?;
    let range = window?;
    let failed = |name: &str, e: anyhow::Error| {
        Item::from(Widget::Placeholder {
            title: format!("Alert · {name}"),
            reason: query_failed(e),
            url: None,
        })
    };
    let def = match alert::fetch_def(t, &alert_id).await {
        Ok(def) => def,
        Err(e) => return Some(failed(&alert_id, e)),
    };
    let name = def
        .get("alertDefProperties")
        .unwrap_or(&def)
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(&alert_id);
    let mut item = match alert::chart_widget(t, &def, range).await {
        Ok(item) => item,
        Err(e) => return Some(failed(name, e)),
    };
    if let Widget::Stat { title, .. }
    | Widget::Line { title, .. }
    | Widget::Placeholder { title, .. } = &mut item.widget
    {
        *title = format!("Alert · {name}");
    }
    Some(item)
}

fn label(text: impl Into<String>) -> Span {
    Span::new(text, Some(Tone::Dim), false)
}

fn strip<'a>(s: &'a str, prefix: &str) -> &'a str {
    s.strip_prefix(prefix).unwrap_or(s)
}

/// `ACTIVE` is shown as `Open`, as in the console; `PENDING_ACTIVATION` as `Pending activation`.
fn status_name(raw: &str) -> String {
    let s = strip(raw, "CASE_STATUS_");
    if s == "ACTIVE" {
        return "Open".into();
    }
    let lower = s.to_lowercase().replace('_', " ");
    let mut chars = lower.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

fn status_tone(name: &str) -> Tone {
    match name {
        "Open" => Tone::Warning,
        "Acknowledged" => Tone::Guard,
        "Resolved" | "Closed" => Tone::Ok,
        _ => Tone::Total,
    }
}

/// Shared by the case and alert cards.
pub(super) fn priority_tone(p: &str) -> Tone {
    match p {
        "P1" => Tone::Error,
        "P2" => Tone::Warning,
        "P3" => Tone::Info,
        _ => Tone::Dim,
    }
}

pub fn case_lines(case: &Case, assignee: Option<&str>) -> Vec<Vec<Span>> {
    let title = case.title.as_deref().unwrap_or("-");
    let status = status_name(&case.display_status());
    let priority = case.display_priority();
    let opened = case
        .create_time
        .as_deref()
        .and_then(hhmm)
        .map(|t| format!("opened {t}"));
    let mut meta = vec![
        Span::new(format!("● {status}"), Some(status_tone(&status)), true),
        Span::new(
            format!("▲ {priority}"),
            Some(priority_tone(&priority)),
            true,
        ),
        match assignee {
            Some(a) => Span::new(a, None, true),
            None => label("unassigned"),
        },
    ];
    meta.extend(opened.map(label));
    let mut lines = vec![vec![Span::new(title, None, true)], join(meta)];
    let labels: Vec<Span> = case
        .labels
        .iter()
        .filter_map(|l| Some(format!("{}:{}", l.key.as_deref()?, l.value.as_deref()?)))
        .map(|kv| Span::new(kv, None, true))
        .collect();
    if !labels.is_empty() {
        let mut line = vec![label("Labels")];
        line.extend(labels);
        lines.push(join(line));
    }
    lines
}

/// Two spaces between parts.
fn join(parts: Vec<Span>) -> Vec<Span> {
    let mut out = Vec::new();
    for (i, p) in parts.into_iter().enumerate() {
        if i > 0 {
            out.push(Span::new("  ", None, false));
        }
        out.push(p);
    }
    out
}

pub fn timeline_lines(events: &[Value]) -> Vec<Vec<Span>> {
    let mut lines: Vec<Vec<Span>> = events.iter().take(MAX_EVENTS).map(event_line).collect();
    if events.len() > MAX_EVENTS {
        lines.push(vec![label(format!(
            "+{} more events",
            events.len() - MAX_EVENTS
        ))]);
    }
    if lines.is_empty() {
        lines.push(vec![label("No events yet.")]);
    }
    lines
}

fn event_time(ev: &Value) -> &str {
    ev.get("createTime").and_then(Value::as_str).unwrap_or("")
}

fn hhmm(ts: &str) -> Option<String> {
    DateTime::parse_from_rfc3339(ts)
        .ok()
        .map(|t| t.with_timezone(&Utc).format("%H:%M").to_string())
}

pub fn event_line(ev: &Value) -> Vec<Span> {
    let data = ev.get("eventData").and_then(Value::as_object);
    let (key, body) = data
        .and_then(|d| d.iter().next())
        .map_or(("event", &Value::Null), |(k, v)| (k.as_str(), v));
    let text_of = |k: &str| body.get(k).and_then(Value::as_str).unwrap_or("-");
    let change =
        |what: &str, old: &str, new: &str| format!("{what} {} → {}", text_of(old), text_of(new));
    let (text, tone) = match key {
        "statusChanged" => (
            format!(
                "Status {} → {}",
                status_name(text_of("oldStatus")),
                status_name(text_of("newStatus"))
            ),
            Tone::Warning,
        ),
        "assigned" => (
            format!("Assigned to {}", text_of("assigneeUserId")),
            Tone::Guard,
        ),
        "comment" => (
            format!("Comment: {}", cut(text_of("unsafeText"), COMMENT_CHARS)),
            Tone::Dim,
        ),
        "priorityChanged" => (
            change("Priority", "oldPriority", "newPriority"),
            Tone::Total,
        ),
        other => (other.to_string(), Tone::Total),
    };
    vec![
        label(hhmm(event_time(ev)).unwrap_or_else(|| "--:--".into())),
        Span::new(" ", None, false),
        Span::new("●", Some(tone), false),
        Span::new(" ", None, false),
        Span::new(text, None, true),
    ]
}

fn cut(s: &str, max: usize) -> String {
    let flat = s.replace('\n', " ");
    if flat.chars().count() <= max {
        return flat;
    }
    let head: String = flat.chars().take(max - 1).collect();
    format!("{head}…")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn alert_id_from_deep_link_url() {
        let links = json!({"deepLinks": {"alertIndicators": {"ind-1": {
            "alertDef": "https://x.coralogix.com/#/alerts/drilldown/e314d23d-a762?tab=1"
        }}}});
        assert_eq!(
            alert_id_from_deep_links(&links).as_deref(),
            Some("e314d23d-a762")
        );
        assert_eq!(
            alert_id_from_deep_links(&json!({"deepLinks": {"alertIndicators": {}}})),
            None
        );
        let list = json!({"alertIndicators": [{"alertDef": "https://x/alerts/a1"}]});
        assert_eq!(alert_id_from_deep_links(&list).as_deref(), Some("a1"));
    }

    fn text(spans: &[Span]) -> String {
        spans.iter().map(|s| s.text.as_str()).collect()
    }

    fn ev(data: Value) -> Value {
        json!({"createTime": "2026-12-16T09:05:00Z", "eventData": data})
    }

    #[test]
    fn event_line_status_change() {
        let l = event_line(&ev(
            json!({"statusChanged": {"oldStatus": "CASE_STATUS_ACTIVE", "newStatus": "CASE_STATUS_ACKNOWLEDGED"}}),
        ));
        assert_eq!(text(&l), "09:05 ● Status Open → Acknowledged");
        assert_eq!(l[2].tone, Some(Tone::Warning));
    }

    #[test]
    fn event_line_assigned() {
        let l = event_line(&ev(json!({"assigned": {"assigneeUserId": "uid-1"}})));
        assert_eq!(text(&l), "09:05 ● Assigned to uid-1");
        assert_eq!(l[2].tone, Some(Tone::Guard));
    }

    #[test]
    fn event_line_comment_cut() {
        let long = "x".repeat(100);
        let l = event_line(&ev(json!({"comment": {"unsafeText": long}})));
        let t = text(&l);
        assert!(t.starts_with("09:05 ● Comment: xxx"), "{t}");
        assert_eq!(t.chars().filter(|c| *c == 'x').count(), 59);
        assert!(t.ends_with('…'));
        assert_eq!(l[2].tone, Some(Tone::Dim));
    }

    #[test]
    fn event_line_unknown_key_names_it() {
        assert!(text(&event_line(&ev(json!({"muted": {}})))).ends_with("● muted"));
    }

    #[test]
    fn case_card_status_tone() {
        let case: Case = serde_json::from_value(json!({
            "title": "Checkout down", "status": "CASE_STATUS_ACTIVE", "priority": "CASE_PRIORITY_P1",
            "createTime": "2026-12-16T09:00:00Z",
            "labels": [{"key": "team", "value": "pay"}]
        }))
        .unwrap();
        let lines = case_lines(&case, None);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[1][0].text, "● Open");
        assert_eq!(lines[1][0].tone, Some(Tone::Warning));
        assert_eq!(lines[1][2].tone, Some(Tone::Error));
        assert_eq!(priority_tone("P3"), Tone::Info);
        assert_eq!(priority_tone("P4"), Tone::Dim);
        assert!(text(&lines[1]).contains("unassigned  opened 09:00"));
        assert_eq!(text(&lines[2]), "Labels  team:pay");
        assert!(lines[2][2].bold && !lines[2][0].bold);
        assert_eq!(
            status_name("CASE_STATUS_PENDING_ACTIVATION"),
            "Pending activation"
        );
    }

    #[test]
    fn timeline_caps_at_12() {
        let events: Vec<Value> = (0..15)
            .map(|_| ev(json!({"assigned": {"assigneeUserId": "u"}})))
            .collect();
        let lines = timeline_lines(&events);
        assert_eq!(lines.len(), 13);
        assert_eq!(text(&lines[12]), "+3 more events");
    }
}
