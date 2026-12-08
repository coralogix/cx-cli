//! Read-only client for the AI Center insights HTTP API: the daily-computed insights with the
//! org's threshold overrides. The service merges every dashboard of the area, drops insights
//! the org hid or held back with its own threshold, and dedupes by rule ID.

use clap::ValueEnum;
use serde_json::Value;

use crate::api_client::CxClient;
use crate::error::Result;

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
}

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

/// The API path and query for one call; dashboards are snake_case in the API.
pub fn request(
    area: InsightArea,
    dashboard: Option<InsightDashboard>,
    tab: Option<InsightTab>,
) -> (String, Vec<(&'static str, String)>) {
    let mut params = Vec::new();
    if let Some(d) = dashboard {
        params.push(("dashboard", flag_name(&d).replace('-', "_")));
    }
    if let Some(t) = tab {
        params.push(("tab", flag_name(&t)));
    }
    (format!("{INSIGHTS_BASE}/{}", flag_name(&area)), params)
}

pub async fn get_insights(
    client: &CxClient,
    area: InsightArea,
    dashboard: Option<InsightDashboard>,
    tab: Option<InsightTab>,
) -> Result<Value> {
    let (path, params) = request(area, dashboard, tab);
    let params: Vec<(&str, &str)> = params.iter().map(|(k, v)| (*k, v.as_str())).collect();
    client.get(&path, &params).await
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
    fn request_maps_flags_to_api_path_and_query() {
        let (path, params) = request(
            InsightArea::CodeAgents,
            Some(InsightDashboard::CodeAgentsOverview),
            Some(InsightTab::Cost),
        );
        assert_eq!(path, "/mgmt/api/ai-center/insights/v1/code-agents");
        assert_eq!(
            params,
            vec![
                ("dashboard", "code_agents_overview".to_string()),
                ("tab", "cost".to_string())
            ]
        );
        let (path, params) = request(InsightArea::Compliance, None, None);
        assert_eq!(path, "/mgmt/api/ai-center/insights/v1/compliance");
        assert!(params.is_empty());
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
