//! Read-only client for the AI Center insights HTTP API: one GET per call, returning the
//! daily-computed insights with the org's threshold overrides. Without a dashboard the server
//! merges the whole area; the response is passed through unchanged.

use clap::ValueEnum;
use serde_json::Value;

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

pub async fn get_insights(
    client: &CxClient,
    area: InsightArea,
    dashboard: Option<InsightDashboard>,
    tab: Option<InsightTab>,
) -> Result<Value> {
    let path = format!("{INSIGHTS_BASE}/{}", flag_name(&area));
    let mut params = Vec::new();
    if let Some(d) = dashboard {
        params.push(("dashboard", proto_name("INSIGHT_DASHBOARD_", &d)));
    }
    if let Some(t) = tab {
        params.push(("tab", proto_name("INSIGHT_TAB_", &t)));
    }
    let params: Vec<(&str, &str)> = params.iter().map(|(k, v)| (*k, v.as_str())).collect();
    client.get(&path, &params).await.map_err(|e| match e {
        CxError::Permission(msg) => CxError::Permission(format!(
            "{msg} This area needs the `{}` permission.",
            permission(area)
        )),
        other => other,
    })
}

/// From the insights subResources in the server's networking config.
fn permission(area: InsightArea) -> &'static str {
    match area {
        InsightArea::AiApps => "ai-overview:Read",
        InsightArea::AiAppDrilldown => "ai-overview:Read or ai-app-catalog:Read",
        InsightArea::CodeAgents => "ai-code-agents:Read or ai-code-agents:Manage",
        InsightArea::AiSpm => "ai-spm:Read",
        InsightArea::Compliance => "ai-spm:Read and ai-code-agents:Read",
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
    use serde_json::json;

    #[test]
    fn proto_names_from_flag_values() {
        assert_eq!(
            proto_name("INSIGHT_DASHBOARD_", &InsightDashboard::CodeAgentsOverview),
            "INSIGHT_DASHBOARD_CODE_AGENTS_OVERVIEW"
        );
        assert_eq!(
            proto_name("INSIGHT_TAB_", &InsightTab::Cost),
            "INSIGHT_TAB_COST"
        );
        assert_eq!(flag_name(&InsightArea::AiAppDrilldown), "ai-app-drilldown");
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
