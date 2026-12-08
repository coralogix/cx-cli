//! Read-only client for the AI Center insights HTTP API: one GET per dashboard, returning the
//! daily-computed insights with the org's threshold overrides as proto JSON. Like the web app,
//! the command reads every dashboard of an area, merges them by rule ID and leaves out insights
//! the org hid or held back with its own threshold.

use std::collections::HashSet;

use clap::ValueEnum;
use serde_json::{json, Map, Value};

use crate::api_client::CxClient;
use crate::error::{CxError, Result};

const INSIGHTS_BASE: &str = "/mgmt/api/ai-center/insights/v1";

/// Which set of AI Center pages to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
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
    Compliance,
}

impl InsightArea {
    /// Every dashboard of the area; all are read when `--dashboard` is omitted.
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
                D::Kiro,
            ],
            Self::AiSpm => &[D::Aispm],
            Self::Compliance => &[
                D::OpenaiCompliance,
                D::CodexCompliance,
                D::CursorCompliance,
                D::ChatgptCompliance,
            ],
        }
    }
}

/// `InsightDashboard` without the `INSIGHT_DASHBOARD_` prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum InsightDashboard {
    AiAppsOverview,
    AiAppsApplication,
    CodeAgentsOverview,
    ClaudeCode,
    ClaudeProducts,
    CopilotCli,
    Cursor,
    Codex,
    OpenaiAdmin,
    OpenaiCompliance,
    Chatgpt,
    CodexCompliance,
    McpOverview,
    McpServer,
    Aispm,
    CursorCompliance,
    ChatgptCompliance,
    Kiro,
}

/// `InsightTab` without the `INSIGHT_TAB_` prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum InsightTab {
    Activity,
    Cost,
    Impact,
}

fn flag_name<T: ValueEnum>(value: &T) -> String {
    value
        .to_possible_value()
        .map(|v| v.get_name().to_string())
        .unwrap_or_default()
}

/// The proto enum name the API takes: `cursor` → `INSIGHT_DASHBOARD_CURSOR`.
fn proto_name<T: ValueEnum>(prefix: &str, value: &T) -> String {
    format!(
        "{prefix}{}",
        flag_name(value).replace('-', "_").to_uppercase()
    )
}

/// One GET: a dashboard's path and query.
pub struct InsightsCall {
    pub dashboard: InsightDashboard,
    pub path: String,
    pub params: Vec<(&'static str, String)>,
}

/// One call per dashboard: the given one, or every dashboard of the area.
pub fn requests(
    area: InsightArea,
    dashboard: Option<InsightDashboard>,
    tab: Option<InsightTab>,
) -> Vec<InsightsCall> {
    let dashboards = dashboard.map_or_else(|| area.dashboards().to_vec(), |d| vec![d]);
    let path = format!("{INSIGHTS_BASE}/{}", flag_name(&area));
    dashboards
        .into_iter()
        .map(|d| {
            let mut params = vec![("dashboard", proto_name("INSIGHT_DASHBOARD_", &d))];
            if let Some(t) = tab {
                params.push(("tab", proto_name("INSIGHT_TAB_", &t)));
            }
            InsightsCall {
                dashboard: d,
                path: path.clone(),
                params,
            }
        })
        .collect()
}

pub async fn get_insights(
    client: &CxClient,
    area: InsightArea,
    dashboard: Option<InsightDashboard>,
    tab: Option<InsightTab>,
) -> Result<Value> {
    let calls = requests(area, dashboard, tab)
        .into_iter()
        .map(|call| async move {
            let InsightsCall {
                dashboard: d,
                path,
                params,
            } = call;
            let params: Vec<(&str, &str)> = params.iter().map(|(k, v)| (*k, v.as_str())).collect();
            let response: Value = client
                .get(&path, &params)
                .await
                .map_err(|e| for_dashboard(e, d))?;
            Ok::<_, CxError>((flag_name(&d), response))
        });
    Ok(merge(futures::future::try_join_all(calls).await?))
}

/// Name the dashboard in a failed call's error, since one area makes several calls.
fn for_dashboard(err: CxError, dashboard: InsightDashboard) -> CxError {
    let name = flag_name(&dashboard);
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

/// Concatenate the responses, as the web app shows them: drop insights the org hid or held back
/// with its own threshold, and rule IDs an earlier response already returned (the Code Agents
/// overview repeats the agent dashboards' insights). `computedAt` maps each dashboard read to
/// its last daily run, null if never computed.
pub fn merge(responses: Vec<(String, Value)>) -> Value {
    let mut insights = Vec::new();
    let mut seen = HashSet::new();
    let mut computed_at = Map::new();
    for (dashboard, response) in responses {
        for insight in response["insights"].as_array().into_iter().flatten() {
            let hidden = !insight["hidden"].is_null();
            let held_back = insight["filteredByThreshold"].as_bool() == Some(true);
            let rule = insight["ruleId"].as_str().unwrap_or_default().to_string();
            if !hidden && !held_back && seen.insert(rule) {
                insights.push(insight.clone());
            }
        }
        computed_at.insert(dashboard, response["computedAt"].clone());
    }
    json!({ "insights": insights, "computedAt": computed_at })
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
    fn requests_use_proto_enum_names() {
        let reqs = requests(
            InsightArea::CodeAgents,
            Some(InsightDashboard::CodeAgentsOverview),
            Some(InsightTab::Cost),
        );
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].path, "/mgmt/api/ai-center/insights/v1/code-agents");
        assert_eq!(
            reqs[0].params,
            vec![
                (
                    "dashboard",
                    "INSIGHT_DASHBOARD_CODE_AGENTS_OVERVIEW".to_string()
                ),
                ("tab", "INSIGHT_TAB_COST".to_string())
            ]
        );
    }

    #[test]
    fn no_dashboard_reads_every_dashboard_of_the_area() {
        let names = |area| -> Vec<String> {
            requests(area, None, None)
                .into_iter()
                .map(|call| flag_name(&call.dashboard))
                .collect()
        };
        assert_eq!(
            names(InsightArea::AiApps),
            vec!["ai-apps-overview", "mcp-overview", "mcp-server"]
        );
        assert_eq!(names(InsightArea::CodeAgents).len(), 9);
        assert_eq!(
            names(InsightArea::Compliance),
            vec![
                "openai-compliance",
                "codex-compliance",
                "cursor-compliance",
                "chatgpt-compliance"
            ]
        );
    }

    #[test]
    fn merge_drops_hidden_held_back_and_repeated_insights() {
        let merged = merge(vec![
            (
                "code-agents-overview".into(),
                json!({
                    "insights": [
                        { "ruleId": "cursor.a" },
                        { "ruleId": "codex.hidden", "hidden": { "by": "u" } },
                        { "ruleId": "codex.held", "filteredByThreshold": true }
                    ],
                    "computedAt": "2026-12-08T04:00:00.000Z"
                }),
            ),
            ("claude-code".into(), json!({})),
            (
                "cursor".into(),
                json!({ "insights": [{ "ruleId": "cursor.a" }, { "ruleId": "cursor.b" }] }),
            ),
        ]);
        let rules: Vec<_> = merged["insights"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["ruleId"].as_str().unwrap())
            .collect();
        assert_eq!(rules, vec!["cursor.a", "cursor.b"]);
        assert_eq!(
            merged["computedAt"],
            json!({
                "code-agents-overview": "2026-12-08T04:00:00.000Z",
                "claude-code": null,
                "cursor": null
            })
        );
    }

    #[test]
    fn output_summary_is_compact_and_capped() {
        assert_eq!(
            output_summary(&json!({ "idle_share": 0.25, "plan": "team" })),
            "idle_share=0.25, plan=team"
        );
        let long = output_summary(&json!({ "items": "x".repeat(500) }));
        assert_eq!(long.chars().count(), SUMMARY_MAX_CHARS);
        assert!(long.ends_with("..."));
    }
}
