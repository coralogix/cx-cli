//! Read-only client for `com.coralogixapis.ai.v3.InsightsService`: the daily-computed AI Center
//! insights with the org's threshold overrides. The service has no REST route, so it is called
//! over gRPC-web with hand-written messages that mirror the proto. Only the five Get methods are
//! exposed; `UpdateInsight` and `CreateInsightAlert` are never called.

use chrono::{DateTime, SecondsFormat};
use prost::Message;
use serde_json::{json, Map, Number, Value};

use crate::api_client::CxClient;
use crate::error::{CxError, Result};

const SERVICE: &str = "/com.coralogixapis.ai.v3.InsightsService";

/// Which set of AI Center pages to read; each maps to one Get method.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum InsightArea {
    /// AI Apps overview and the MCP dashboards.
    AiApps,
    /// The AI app drilldown insights of every app in the team; each output item names its
    /// application and subsystem.
    AiAppDrilldown,
    /// Code Agents overview and the per-agent dashboards.
    CodeAgents,
    /// The AI-SPM dashboard.
    AiSpm,
    /// The OpenAI, Codex, Cursor and ChatGPT compliance dashboards.
    CodeAgentsCompliance,
}

impl InsightArea {
    fn method(self) -> &'static str {
        match self {
            Self::AiApps => "GetAiAppsInsights",
            Self::AiAppDrilldown => "GetAiAppDrilldownInsights",
            Self::CodeAgents => "GetCodeAgentsInsights",
            Self::AiSpm => "GetAiSpmInsights",
            Self::CodeAgentsCompliance => "GetCodeAgentsComplianceInsights",
        }
    }

    /// Every dashboard the area's method serves; all are read when `--dashboard` is omitted.
    fn dashboards(self) -> &'static [InsightDashboard] {
        use InsightDashboard as D;
        match self {
            Self::AiApps => &[D::AiAppsOverview, D::McpOverview, D::McpServer],
            Self::AiAppDrilldown => &[D::AiAppsApplication],
            Self::CodeAgents => &[
                D::CodeAgentsOverview,
                D::ClaudeCode,
                D::ClaudeProducts,
                D::CopilotCli,
                D::Cursor,
                D::Codex,
                D::OpenaiAdmin,
                D::Chatgpt,
            ],
            Self::AiSpm => &[D::Aispm],
            Self::CodeAgentsCompliance => &[
                D::OpenaiCompliance,
                D::CodexCompliance,
                D::CursorCompliance,
                D::ChatgptCompliance,
            ],
        }
    }
}

/// `InsightDashboard` without the `INSIGHT_DASHBOARD_` prefix; discriminants are the proto values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum InsightDashboard {
    AiAppsOverview = 1,
    AiAppsApplication = 2,
    CodeAgentsOverview = 3,
    ClaudeCode = 4,
    ClaudeProducts = 5,
    CopilotCli = 6,
    Cursor = 7,
    Codex = 8,
    OpenaiAdmin = 9,
    OpenaiCompliance = 10,
    Chatgpt = 11,
    CodexCompliance = 12,
    McpOverview = 13,
    McpServer = 14,
    Aispm = 15,
    CursorCompliance = 16,
    ChatgptCompliance = 17,
}

/// `InsightTab` without the `INSIGHT_TAB_` prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum InsightTab {
    Activity = 1,
    Cost = 2,
    Impact = 3,
}

const DASHBOARD_NAMES: &[&str] = &[
    "INSIGHT_DASHBOARD_UNSPECIFIED",
    "INSIGHT_DASHBOARD_AI_APPS_OVERVIEW",
    "INSIGHT_DASHBOARD_AI_APPS_APPLICATION",
    "INSIGHT_DASHBOARD_CODE_AGENTS_OVERVIEW",
    "INSIGHT_DASHBOARD_CLAUDE_CODE",
    "INSIGHT_DASHBOARD_CLAUDE_PRODUCTS",
    "INSIGHT_DASHBOARD_COPILOT_CLI",
    "INSIGHT_DASHBOARD_CURSOR",
    "INSIGHT_DASHBOARD_CODEX",
    "INSIGHT_DASHBOARD_OPENAI_ADMIN",
    "INSIGHT_DASHBOARD_OPENAI_COMPLIANCE",
    "INSIGHT_DASHBOARD_CHATGPT",
    "INSIGHT_DASHBOARD_CODEX_COMPLIANCE",
    "INSIGHT_DASHBOARD_MCP_OVERVIEW",
    "INSIGHT_DASHBOARD_MCP_SERVER",
    "INSIGHT_DASHBOARD_AISPM",
    "INSIGHT_DASHBOARD_CURSOR_COMPLIANCE",
    "INSIGHT_DASHBOARD_CHATGPT_COMPLIANCE",
];
const TAB_NAMES: &[&str] = &[
    "INSIGHT_TAB_UNSPECIFIED",
    "INSIGHT_TAB_ACTIVITY",
    "INSIGHT_TAB_COST",
    "INSIGHT_TAB_IMPACT",
];
const SEVERITY_NAMES: &[&str] = &[
    "INSIGHT_SEVERITY_UNSPECIFIED",
    "INSIGHT_SEVERITY_INFO",
    "INSIGHT_SEVERITY_LOW",
    "INSIGHT_SEVERITY_MEDIUM",
    "INSIGHT_SEVERITY_HIGH",
];
const THRESHOLD_TYPE_NAMES: &[&str] = &[
    "INSIGHT_THRESHOLD_TYPE_UNSPECIFIED",
    "INSIGHT_THRESHOLD_TYPE_RATIO",
    "INSIGHT_THRESHOLD_TYPE_INT",
    "INSIGHT_THRESHOLD_TYPE_FLOAT",
];

// ── Wire messages (insights_service.proto / insights_storage.proto) ─────────

/// The five Get requests share this shape.
#[derive(Clone, PartialEq, Message)]
pub struct GetInsightsRequest {
    #[prost(int32, tag = "1")]
    pub dashboard: i32,
    #[prost(int32, optional, tag = "2")]
    pub tab: Option<i32>,
}

/// The five Get responses share this shape.
#[derive(Clone, PartialEq, Message)]
pub struct GetInsightsResponse {
    #[prost(message, repeated, tag = "1")]
    pub insights: Vec<Insight>,
    #[prost(message, optional, tag = "2")]
    pub computed_at: Option<prost_types::Timestamp>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Insight {
    #[prost(string, tag = "1")]
    pub rule_id: String,
    #[prost(message, optional, tag = "2")]
    pub meta: Option<InsightCardMeta>,
    #[prost(message, optional, tag = "3")]
    pub output: Option<prost_types::Struct>,
    #[prost(message, optional, tag = "4")]
    pub hidden: Option<InsightHidden>,
    #[prost(message, optional, tag = "5")]
    pub alert: Option<InsightLinkedAlert>,
    #[prost(bool, tag = "6")]
    pub can_create_alert: bool,
    #[prost(message, repeated, tag = "7")]
    pub thresholds: Vec<InsightThreshold>,
    #[prost(int32, tag = "8")]
    pub dashboard: i32,
    #[prost(bool, tag = "9")]
    pub filtered_by_threshold: bool,
}

#[derive(Clone, PartialEq, Message)]
pub struct InsightCardMeta {
    #[prost(int32, optional, tag = "1")]
    pub tab: Option<i32>,
    #[prost(int32, tag = "2")]
    pub severity: i32,
    #[prost(message, optional, tag = "3")]
    pub window: Option<InsightTimeWindow>,
}

#[derive(Clone, PartialEq, Message)]
pub struct InsightTimeWindow {
    #[prost(message, optional, tag = "1")]
    pub from: Option<prost_types::Timestamp>,
    #[prost(message, optional, tag = "2")]
    pub to: Option<prost_types::Timestamp>,
}

#[derive(Clone, PartialEq, Message)]
pub struct InsightHidden {
    #[prost(string, tag = "1")]
    pub by: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct InsightLinkedAlert {
    #[prost(string, tag = "1")]
    pub alert_id: String,
    #[prost(string, tag = "2")]
    pub alert_url: String,
    #[prost(string, tag = "3")]
    pub by: String,
    #[prost(message, optional, tag = "4")]
    pub at: Option<prost_types::Timestamp>,
}

#[derive(Clone, PartialEq, Message)]
pub struct InsightThreshold {
    #[prost(string, tag = "1")]
    pub param: String,
    #[prost(double, tag = "2")]
    pub value: f64,
    #[prost(double, tag = "3")]
    pub default_value: f64,
    #[prost(int32, tag = "4")]
    pub r#type: i32,
    #[prost(string, optional, tag = "5")]
    pub changed_by: Option<String>,
    #[prost(message, optional, tag = "6")]
    pub changed_at: Option<prost_types::Timestamp>,
    #[prost(bool, tag = "7")]
    pub pending: bool,
}

// ── Call ─────────────────────────────────────────────────────────────

/// One request per dashboard: the given one, or every dashboard of the area.
pub fn build_requests(
    area: InsightArea,
    dashboard: Option<InsightDashboard>,
    tab: Option<InsightTab>,
) -> Vec<GetInsightsRequest> {
    let dashboards = match dashboard {
        Some(d) => vec![d],
        None => area.dashboards().to_vec(),
    };
    dashboards
        .into_iter()
        .map(|d| GetInsightsRequest {
            dashboard: d as i32,
            tab: tab.map(|t| t as i32),
        })
        .collect()
}

/// Call the area's Get method once per request and return the merged response as
/// protojson-style JSON.
pub async fn get_insights(
    client: &CxClient,
    area: InsightArea,
    reqs: &[GetInsightsRequest],
) -> Result<Value> {
    let path = format!("{SERVICE}/{}", area.method());
    let calls = reqs.iter().map(|req| {
        let path = &path;
        async move {
            let bytes = client
                .post_grpc_web(path, &req.encode_to_vec())
                .await
                .map_err(|e| for_dashboard(e, req.dashboard))?;
            GetInsightsResponse::decode(bytes.as_slice()).map_err(|e| CxError::Api {
                status: 502,
                message: format!("Could not decode the insights response: {e}"),
            })
        }
    });
    let responses = futures::future::try_join_all(calls).await?;
    let computed_at = computed_at_json(reqs, &responses);
    let mut out = response_json(&merge_responses(responses));
    out["computedAt"] = computed_at;
    Ok(out)
}

/// Name the dashboard in a failed call's error, since one area makes several calls.
fn for_dashboard(err: CxError, dashboard: i32) -> CxError {
    let name = enum_json(DASHBOARD_NAMES, dashboard);
    let name = name
        .as_str()
        .map_or_else(|| name.to_string(), str::to_string);
    match err {
        CxError::Auth(m) => CxError::Auth(format!("{name}: {m}")),
        CxError::Permission(m) => CxError::Permission(format!("{name}: {m}")),
        CxError::Api { status, message } => CxError::Api {
            status,
            message: format!("{name}: {message}"),
        },
        other => other,
    }
}

/// Concatenate the responses, dropping rule IDs an earlier response already returned (the
/// Code Agents overview repeats agent dashboards' insights) and insights the org hid or held
/// back with its own threshold, as the UI does.
pub fn merge_responses(responses: Vec<GetInsightsResponse>) -> GetInsightsResponse {
    let mut merged = GetInsightsResponse::default();
    let mut seen = std::collections::HashSet::new();
    for resp in responses {
        let earlier = seen.clone();
        for insight in resp.insights {
            if insight.hidden.is_some() || insight.filtered_by_threshold {
                continue;
            }
            if !earlier.contains(&insight.rule_id) {
                seen.insert(insight.rule_id.clone());
                merged.insights.push(insight);
            }
        }
    }
    merged
}

/// Each dashboard's last daily run, keyed by its `--dashboard` value; null if never computed.
pub fn computed_at_json(reqs: &[GetInsightsRequest], responses: &[GetInsightsResponse]) -> Value {
    Value::Object(
        reqs.iter()
            .zip(responses)
            .map(|(req, resp)| {
                (
                    dashboard_flag(req.dashboard),
                    resp.computed_at
                        .as_ref()
                        .map_or(Value::Null, timestamp_json),
                )
            })
            .collect(),
    )
}

fn dashboard_flag(dashboard: i32) -> String {
    usize::try_from(dashboard)
        .ok()
        .and_then(|i| DASHBOARD_NAMES.get(i))
        .map_or_else(
            || dashboard.to_string(),
            |name| {
                name.trim_start_matches("INSIGHT_DASHBOARD_")
                    .to_lowercase()
                    .replace('_', "-")
            },
        )
}

// ── Protojson-style rendering (camelCase, enum names, RFC 3339). The fields the
// insight cards depend on are always present, null or empty when unset. ──

pub fn response_json(resp: &GetInsightsResponse) -> Value {
    let mut out = Map::new();
    out.insert(
        "insights".into(),
        Value::Array(resp.insights.iter().map(insight_json).collect()),
    );
    out.insert(
        "computedAt".into(),
        resp.computed_at
            .as_ref()
            .map_or(Value::Null, timestamp_json),
    );
    Value::Object(out)
}

fn insight_json(insight: &Insight) -> Value {
    let mut out = Map::new();
    out.insert("ruleId".into(), json!(insight.rule_id));
    out.insert(
        "dashboard".into(),
        enum_json(DASHBOARD_NAMES, insight.dashboard),
    );
    if let Some(meta) = &insight.meta {
        let mut m = Map::new();
        if let Some(tab) = meta.tab {
            m.insert("tab".into(), enum_json(TAB_NAMES, tab));
        }
        m.insert("severity".into(), enum_json(SEVERITY_NAMES, meta.severity));
        if let Some(window) = &meta.window {
            let mut w = Map::new();
            if let Some(ts) = &window.from {
                w.insert("from".into(), timestamp_json(ts));
            }
            if let Some(ts) = &window.to {
                w.insert("to".into(), timestamp_json(ts));
            }
            m.insert("window".into(), Value::Object(w));
        }
        out.insert("meta".into(), Value::Object(m));
    }
    out.insert(
        "output".into(),
        insight
            .output
            .as_ref()
            .map_or_else(|| json!({}), struct_json),
    );
    out.insert(
        "thresholds".into(),
        Value::Array(insight.thresholds.iter().map(threshold_json).collect()),
    );
    out.insert(
        "hidden".into(),
        insight
            .hidden
            .as_ref()
            .map_or(Value::Null, |h| json!({ "by": h.by })),
    );
    out.insert(
        "alert".into(),
        insight.alert.as_ref().map_or(Value::Null, |a| {
            json!({
                "alertId": a.alert_id,
                "alertUrl": a.alert_url,
                "by": a.by,
                "at": a.at.as_ref().map_or(Value::Null, timestamp_json),
            })
        }),
    );
    out.insert("canCreateAlert".into(), json!(insight.can_create_alert));
    out.insert(
        "filteredByThreshold".into(),
        json!(insight.filtered_by_threshold),
    );
    Value::Object(out)
}

fn threshold_json(t: &InsightThreshold) -> Value {
    let mut out = Map::new();
    out.insert("param".into(), json!(t.param));
    out.insert("value".into(), number_json(t.value));
    out.insert("defaultValue".into(), number_json(t.default_value));
    out.insert("type".into(), enum_json(THRESHOLD_TYPE_NAMES, t.r#type));
    if let Some(by) = &t.changed_by {
        out.insert("changedBy".into(), json!(by));
    }
    if let Some(ts) = &t.changed_at {
        out.insert("changedAt".into(), timestamp_json(ts));
    }
    if t.pending {
        out.insert("pending".into(), Value::Bool(true));
    }
    Value::Object(out)
}

/// The enum's proto name, or the number when this CLI predates the value.
fn enum_json(names: &[&str], value: i32) -> Value {
    usize::try_from(value)
        .ok()
        .and_then(|i| names.get(i))
        .map_or_else(|| json!(value), |name| json!(name))
}

fn timestamp_json(ts: &prost_types::Timestamp) -> Value {
    DateTime::from_timestamp(ts.seconds, ts.nanos.max(0) as u32).map_or(Value::Null, |dt| {
        json!(dt.to_rfc3339_opts(SecondsFormat::AutoSi, true))
    })
}

/// Whole numbers print without a fraction, as protojson does for `Struct` values.
fn number_json(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9.007_199_254_740_992e15 {
        json!(n as i64)
    } else {
        Number::from_f64(n).map_or(Value::Null, Value::Number)
    }
}

fn struct_json(s: &prost_types::Struct) -> Value {
    Value::Object(
        s.fields
            .iter()
            .map(|(k, v)| (k.clone(), value_json(v)))
            .collect(),
    )
}

fn value_json(v: &prost_types::Value) -> Value {
    use prost_types::value::Kind;
    match &v.kind {
        None | Some(Kind::NullValue(_)) => Value::Null,
        Some(Kind::NumberValue(n)) => number_json(*n),
        Some(Kind::StringValue(s)) => json!(s),
        Some(Kind::BoolValue(b)) => json!(b),
        Some(Kind::StructValue(s)) => struct_json(s),
        Some(Kind::ListValue(l)) => Value::Array(l.values.iter().map(value_json).collect()),
    }
}

const SUMMARY_MAX_CHARS: usize = 120;

/// Compact `k=v` rendering of an insight's output fields for the text table, cut at
/// [`SUMMARY_MAX_CHARS`]; `-o json` has the full output.
pub fn output_summary(output: &Value) -> String {
    let full = output
        .as_object()
        .map(|m| {
            m.iter()
                .map(|(k, v)| match v {
                    Value::String(s) => format!("{k}={s}"),
                    other => format!("{k}={other}"),
                })
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    if full.chars().count() <= SUMMARY_MAX_CHARS {
        return full;
    }
    let cut: String = full.chars().take(SUMMARY_MAX_CHARS - 3).collect();
    format!("{cut}...")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_encode_dashboard_and_tab() {
        let reqs = build_requests(
            InsightArea::CodeAgents,
            Some(InsightDashboard::Cursor),
            Some(InsightTab::Cost),
        );
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].encode_to_vec(), vec![0x08, 0x07, 0x10, 0x02]);
    }

    #[test]
    fn no_dashboard_reads_every_dashboard_of_the_area() {
        let dashboards = |area| -> Vec<i32> {
            build_requests(area, None, None)
                .iter()
                .map(|r| r.dashboard)
                .collect()
        };
        assert_eq!(dashboards(InsightArea::AiApps), vec![1, 13, 14]);
        assert_eq!(dashboards(InsightArea::AiAppDrilldown), vec![2]);
        assert_eq!(
            dashboards(InsightArea::CodeAgents),
            vec![3, 4, 5, 6, 7, 8, 9, 11]
        );
        assert_eq!(dashboards(InsightArea::AiSpm), vec![15]);
        assert_eq!(
            dashboards(InsightArea::CodeAgentsCompliance),
            vec![10, 12, 16, 17]
        );
    }

    #[test]
    fn merge_dedupes_rule_ids() {
        let insight = |rule: &str, dashboard| Insight {
            rule_id: rule.into(),
            dashboard,
            ..Default::default()
        };
        let at = |seconds| Some(prost_types::Timestamp { seconds, nanos: 0 });
        let merged = merge_responses(vec![
            GetInsightsResponse {
                insights: vec![insight("cursor.a", 3), insight("codex.b", 3)],
                computed_at: at(10),
            },
            GetInsightsResponse {
                insights: vec![],
                computed_at: None,
            },
            GetInsightsResponse {
                insights: vec![
                    insight("cursor.a", 7),
                    insight("cursor.c", 7),
                    insight("cursor.c", 7),
                ],
                computed_at: at(20),
            },
        ]);
        let rules: Vec<_> = merged.insights.iter().map(|i| i.rule_id.as_str()).collect();
        // A rule repeated within one response is kept; one an earlier response had is dropped.
        assert_eq!(rules, vec!["cursor.a", "codex.b", "cursor.c", "cursor.c"]);
        assert_eq!(merged.insights[0].dashboard, 3);
    }

    #[test]
    fn computed_at_is_per_dashboard_and_null_when_never_computed() {
        let reqs = build_requests(InsightArea::AiApps, None, None);
        let responses = vec![
            GetInsightsResponse {
                computed_at: Some(prost_types::Timestamp {
                    seconds: 60,
                    nanos: 0,
                }),
                ..Default::default()
            },
            GetInsightsResponse::default(),
            GetInsightsResponse::default(),
        ];
        assert_eq!(
            computed_at_json(&reqs, &responses),
            json!({
                "ai-apps-overview": "1970-01-01T00:01:00Z",
                "mcp-overview": null,
                "mcp-server": null
            })
        );
    }

    #[test]
    fn merge_drops_hidden_and_held_back_insights() {
        let merged = merge_responses(vec![GetInsightsResponse {
            insights: vec![
                Insight {
                    rule_id: "cursor.shown".into(),
                    ..Default::default()
                },
                Insight {
                    rule_id: "cursor.hidden".into(),
                    hidden: Some(InsightHidden { by: "u".into() }),
                    ..Default::default()
                },
                Insight {
                    rule_id: "cursor.held_back".into(),
                    filtered_by_threshold: true,
                    ..Default::default()
                },
            ],
            computed_at: None,
        }]);
        let rules: Vec<_> = merged.insights.iter().map(|i| i.rule_id.as_str()).collect();
        assert_eq!(rules, vec!["cursor.shown"]);
    }

    #[test]
    fn dashboard_flag_values_match_proto_names() {
        use clap::ValueEnum;
        for d in InsightDashboard::value_variants() {
            let flag = d.to_possible_value().unwrap().get_name().to_string();
            let proto = format!(
                "INSIGHT_DASHBOARD_{}",
                flag.replace('-', "_").to_uppercase()
            );
            assert_eq!(DASHBOARD_NAMES[*d as usize], proto);
        }
    }

    #[test]
    fn decodes_hand_written_wire_bytes() {
        // Insight{rule_id:"a.b", output:{n:2}, hidden, alert, can_create_alert, thresholds,
        // dashboard:7, filtered_by_threshold:true}, computed_at:{seconds:60}
        let bytes: Vec<u8> = vec![
            0x0a, 0x3d, // insights, 61 bytes
            0x0a, 0x03, b'a', b'.', b'b', // rule_id
            0x1a, 0x10, // output Struct, 16 bytes
            0x0a, 0x0e, // fields entry, 14 bytes
            0x0a, 0x01, b'n', // key
            0x12, 0x09, 0x11, 0, 0, 0, 0, 0, 0, 0, 0x40, // Value{number_value: 2.0}
            0x22, 0x03, 0x0a, 0x01, b'u', // hidden{by:"u"}
            0x2a, 0x07, 0x0a, 0x01, b'x', 0x22, 0x02, 0x08,
            0x01, // alert{alert_id:"x", at:1s}
            0x30, 0x01, // can_create_alert
            0x3a, 0x10, // thresholds[0], 16 bytes
            0x0a, 0x01, b'p', // param
            0x11, 0, 0, 0, 0, 0, 0, 0xe0, 0x3f, // value 0.5
            0x20, 0x01, // type RATIO
            0x38, 0x01, // pending
            0x40, 0x07, // dashboard
            0x48, 0x01, // filtered_by_threshold
            0x12, 0x02, 0x08, 0x3c, // computed_at
        ];
        let resp = GetInsightsResponse::decode(bytes.as_slice()).unwrap();
        assert_eq!(
            response_json(&resp),
            json!({
                "insights": [{
                    "ruleId": "a.b",
                    "dashboard": "INSIGHT_DASHBOARD_CURSOR",
                    "output": { "n": 2 },
                    "thresholds": [{
                        "param": "p", "value": 0.5, "defaultValue": 0,
                        "type": "INSIGHT_THRESHOLD_TYPE_RATIO", "pending": true
                    }],
                    "hidden": { "by": "u" },
                    "alert": { "alertId": "x", "alertUrl": "", "by": "", "at": "1970-01-01T00:00:01Z" },
                    "canCreateAlert": true,
                    "filteredByThreshold": true
                }],
                "computedAt": "1970-01-01T00:01:00Z"
            })
        );
    }

    #[test]
    fn renders_full_insight() {
        let resp = GetInsightsResponse {
            insights: vec![Insight {
                rule_id: "cursor.unusedSeats".into(),
                meta: Some(InsightCardMeta {
                    tab: Some(2),
                    severity: 3,
                    window: Some(InsightTimeWindow {
                        from: Some(prost_types::Timestamp {
                            seconds: 0,
                            nanos: 0,
                        }),
                        to: None,
                    }),
                }),
                output: Some(prost_types::Struct {
                    fields: [
                        ("idle_share".to_string(), prost_types::Value::from(0.25)),
                        (
                            "plan".to_string(),
                            prost_types::Value::from("team".to_string()),
                        ),
                    ]
                    .into_iter()
                    .collect(),
                }),
                hidden: Some(InsightHidden {
                    by: "user-a".into(),
                }),
                alert: Some(InsightLinkedAlert {
                    alert_id: "al-1".into(),
                    alert_url: "https://example.com/a".into(),
                    by: "user-b".into(),
                    at: None,
                }),
                can_create_alert: true,
                thresholds: vec![InsightThreshold {
                    param: "idle_share".into(),
                    value: 0.3,
                    default_value: 0.2,
                    r#type: 1,
                    changed_by: Some("user-a".into()),
                    changed_at: None,
                    pending: true,
                }],
                dashboard: 7,
                filtered_by_threshold: false,
            }],
            computed_at: None,
        };
        let v = response_json(&resp);
        assert_eq!(v["computedAt"], Value::Null);
        let i = &v["insights"][0];
        assert_eq!(i["meta"]["tab"], "INSIGHT_TAB_COST");
        assert_eq!(i["meta"]["severity"], "INSIGHT_SEVERITY_MEDIUM");
        assert_eq!(i["meta"]["window"]["from"], "1970-01-01T00:00:00Z");
        assert_eq!(i["output"], json!({ "idle_share": 0.25, "plan": "team" }));
        assert_eq!(i["hidden"]["by"], "user-a");
        assert_eq!(i["alert"]["alertId"], "al-1");
        assert_eq!(i["canCreateAlert"], true);
        assert_eq!(
            i["thresholds"][0],
            json!({
                "param": "idle_share", "value": 0.3, "defaultValue": 0.2,
                "type": "INSIGHT_THRESHOLD_TYPE_RATIO", "changedBy": "user-a", "pending": true
            })
        );
        assert_eq!(i["filteredByThreshold"], false);
        assert_eq!(output_summary(&i["output"]), "idle_share=0.25, plan=team");
        let long = output_summary(&json!({ "items": "x".repeat(500) }));
        assert_eq!(long.chars().count(), SUMMARY_MAX_CHARS);
        assert!(long.ends_with("..."));
    }

    #[test]
    fn unknown_enum_value_falls_back_to_number() {
        assert_eq!(enum_json(TAB_NAMES, 9), json!(9));
    }
}
