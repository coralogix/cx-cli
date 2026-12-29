//! Flag values, permissions and text rendering for `cx ai-center insights`; the GET is
//! [`super::api::AiCenterApi::get_insights`].

use clap::ValueEnum;
use serde_json::Value;

use super::col;
use crate::commands::service_catalog::api::short_enum_name;

/// Which part of AI Center to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum InsightArea {
    /// AI apps and MCP servers.
    AiApps,
    /// The per-app insights of every app in the team; each output item names its
    /// application and subsystem.
    AiAppDrilldown,
    /// Coding agents.
    CodeAgents,
    /// AI-SPM.
    AiSpm,
    /// Compliance of AI vendors.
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

impl InsightDashboard {
    /// The area whose GET serves this dashboard; as the server's area sets in
    /// ws-ai-evaluation-configurations `insights.consts.ts`.
    pub fn area(self) -> InsightArea {
        use InsightDashboard::*;
        match self {
            AiAppsOverview | McpOverview | McpServer => InsightArea::AiApps,
            AiAppsApplication => InsightArea::AiAppDrilldown,
            CodeAgentsOverview | ClaudeCode | ClaudeProducts | CopilotCli | Cursor | Codex
            | OpenaiAdmin | Chatgpt | Kiro => InsightArea::CodeAgents,
            Aispm => InsightArea::AiSpm,
            OpenaiCompliance | CodexCompliance | CursorCompliance | ChatgptCompliance => {
                InsightArea::Compliance
            }
        }
    }
}

/// The area to read: `--area`, else the area of `--dashboard`. A dashboard of another
/// area is refused, as the server rejects it.
pub fn resolve_area(
    area: Option<InsightArea>,
    dashboard: Option<InsightDashboard>,
) -> std::result::Result<InsightArea, String> {
    match (area, dashboard) {
        (Some(area), Some(dashboard)) if dashboard.area() != area => Err(format!(
            "dashboard {} is in area {}, not {}; drop --area or use --area {}",
            flag_name(&dashboard),
            flag_name(&dashboard.area()),
            flag_name(&area),
            flag_name(&dashboard.area()),
        )),
        (Some(area), _) => Ok(area),
        (None, Some(dashboard)) => Ok(dashboard.area()),
        (None, None) => Err("give --area or --dashboard".to_string()),
    }
}

/// `InsightTab` without the `INSIGHT_TAB_` prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum InsightTab {
    Activity,
    Cost,
    Impact,
}

pub(super) fn flag_name<T: ValueEnum>(value: &T) -> String {
    value
        .to_possible_value()
        .expect("every variant has a flag value")
        .get_name()
        .to_string()
}

/// The enum value the API takes: `cursor` -> `INSIGHT_DASHBOARD_CURSOR`.
pub(super) fn api_enum<T: ValueEnum>(prefix: &str, value: &T) -> String {
    format!(
        "{prefix}{}",
        flag_name(value).replace('-', "_").to_uppercase()
    )
}

/// The optional query flags after `--area`, `--dashboard` and `--tab`.
#[derive(Debug, Clone, Default)]
pub struct InsightFilters {
    pub include_all: bool,
    pub application: Option<String>,
    pub subsystem: Option<String>,
    pub server: Option<String>,
    pub limit: Option<u32>,
}

impl InsightFilters {
    /// Refuse what the server answers with a 400.
    pub fn check(
        &self,
        area: InsightArea,
        dashboard: Option<InsightDashboard>,
    ) -> std::result::Result<(), String> {
        let only_for = [
            (
                "--application",
                &self.application,
                InsightArea::AiAppDrilldown,
            ),
            ("--subsystem", &self.subsystem, InsightArea::AiAppDrilldown),
            ("--server", &self.server, InsightArea::AiApps),
        ];
        for (flag, value, flag_area) in only_for {
            let Some(value) = value else { continue };
            if area != flag_area {
                return Err(format!(
                    "{flag} is only for --area {}",
                    flag_name(&flag_area)
                ));
            }
            if value.is_empty() {
                return Err(format!("{flag} must not be empty"));
            }
        }
        if self.server.is_some() && dashboard == Some(InsightDashboard::AiAppsOverview) {
            return Err("--server is not for --dashboard ai-apps-overview".to_string());
        }
        Ok(())
    }
}

/// The GET's query parameters. Old servers ignore the ones they do not know.
pub(super) fn query_params(
    dashboard: Option<InsightDashboard>,
    tab: Option<InsightTab>,
    filters: &InsightFilters,
) -> Vec<(&'static str, String)> {
    let mut params = Vec::new();
    if let Some(dashboard) = dashboard {
        params.push(("dashboard", api_enum("INSIGHT_DASHBOARD_", &dashboard)));
    }
    if let Some(tab) = tab {
        params.push(("tab", api_enum("INSIGHT_TAB_", &tab)));
    }
    if filters.include_all {
        params.push(("includeAll", "true".to_string()));
    }
    for (key, value) in [
        ("application", &filters.application),
        ("subsystem", &filters.subsystem),
        ("server", &filters.server),
    ] {
        if let Some(value) = value {
            params.push((key, value.clone()));
        }
    }
    if let Some(limit) = filters.limit {
        params.push(("limit", limit.to_string()));
    }
    params
}

/// From the insights subResources in the server's networking config.
pub(super) fn permission(area: InsightArea) -> &'static str {
    match area {
        InsightArea::AiApps => "`ai-overview:Read`",
        InsightArea::AiAppDrilldown => "`ai-overview:Read` or `ai-app-catalog:Read`",
        InsightArea::CodeAgents => "`ai-code-agents:Read` or `ai-code-agents:Manage`",
        InsightArea::AiSpm => "`ai-spm:Read`",
        InsightArea::Compliance => "`ai-spm:Read` and `ai-code-agents:Read`",
    }
}

/// Compact `k=v` rendering of an insight's output fields for the text table, arrays as
/// their length (`items=5 of 616` when `itemsTotal` says the list was cut); `-o json`
/// has the full output.
pub fn output_summary(output: &Value) -> String {
    let items_total = output["itemsTotal"]
        .as_u64()
        .filter(|_| output["items"].is_array());
    output
        .as_object()
        .map(|fields| {
            fields
                .iter()
                .filter(|(key, _)| !(items_total.is_some() && *key == "itemsTotal"))
                .map(|(key, value)| match (value, items_total) {
                    (Value::String(text), _) => format!("{key}={text}"),
                    (Value::Array(array), Some(total)) if key == "items" => {
                        format!("{key}={} of {total}", array.len())
                    }
                    (Value::Array(array), _) => format!("{key}={}", array.len()),
                    (other, _) => format!("{key}={other}"),
                })
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
        .chars()
        .take(120)
        .collect()
}

fn state(item: &Value) -> String {
    let mut parts = Vec::new();
    if item.get("hidden").is_some_and(|h| !h.is_null()) {
        parts.push("hidden");
    }
    if item["filteredByThreshold"].as_bool() == Some(true) {
        parts.push("not fired");
    }
    parts.join(", ")
}

/// The "Computed at" line and the table rows (profile first) of one insights response.
pub fn text_rows(val: &Value, profile: &str) -> (String, Vec<Vec<String>>) {
    let never = "never computed";
    let computed_at = match &val["computedAt"] {
        Value::Object(runs) => runs
            .iter()
            .map(|(d, at)| {
                format!(
                    "{} {}",
                    short_enum_name(d, "INSIGHT_DASHBOARD_"),
                    at.as_str().unwrap_or(never)
                )
            })
            .collect::<Vec<_>>()
            .join(", "),
        at => at.as_str().unwrap_or(never).to_string(),
    };
    let rows = val["insights"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| {
            vec![
                profile.to_string(),
                col(item, "ruleId").to_string(),
                short_enum_name(col(item, "dashboard"), "INSIGHT_DASHBOARD_"),
                short_enum_name(col(&item["meta"], "tab"), "INSIGHT_TAB_"),
                short_enum_name(col(&item["meta"], "severity"), "INSIGHT_SEVERITY_"),
                state(item),
                output_summary(&item["output"]),
                col(&item["alert"], "alertId").to_string(),
            ]
        })
        .collect();
    (computed_at, rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn api_enums_from_flag_values() {
        assert_eq!(
            api_enum("INSIGHT_DASHBOARD_", &InsightDashboard::CodeAgentsOverview),
            "INSIGHT_DASHBOARD_CODE_AGENTS_OVERVIEW"
        );
        assert_eq!(
            api_enum("INSIGHT_TAB_", &InsightTab::Cost),
            "INSIGHT_TAB_COST"
        );
        assert_eq!(flag_name(&InsightArea::AiAppDrilldown), "ai-app-drilldown");
    }

    #[test]
    fn resolve_area_from_dashboard() {
        assert_eq!(
            resolve_area(None, Some(InsightDashboard::Cursor)),
            Ok(InsightArea::CodeAgents)
        );
        assert_eq!(
            resolve_area(Some(InsightArea::AiApps), Some(InsightDashboard::McpServer)),
            Ok(InsightArea::AiApps)
        );
        assert_eq!(
            resolve_area(Some(InsightArea::AiSpm), None),
            Ok(InsightArea::AiSpm)
        );
    }

    #[test]
    fn resolve_area_refuses_another_areas_dashboard() {
        assert_eq!(
            resolve_area(Some(InsightArea::AiApps), Some(InsightDashboard::Cursor)),
            Err("dashboard cursor is in area code-agents, not ai-apps; drop --area or use --area code-agents".to_string())
        );
        assert!(resolve_area(None, None).is_err());
    }

    #[test]
    fn permission_ticks_each_permission() {
        assert_eq!(
            permission(InsightArea::Compliance),
            "`ai-spm:Read` and `ai-code-agents:Read`"
        );
        assert_eq!(permission(InsightArea::AiSpm), "`ai-spm:Read`");
    }

    #[test]
    fn output_summary_is_compact_and_capped() {
        assert_eq!(
            output_summary(&json!({ "idle_share": 0.25, "plan": "team" })),
            "idle_share=0.25, plan=team"
        );
        assert_eq!(
            output_summary(&json!({ "items": [{ "tool": "a" }, { "tool": "b" }], "total": 2 })),
            "items=2, total=2"
        );
        let long = output_summary(&json!({ "note": "x".repeat(500) }));
        assert_eq!(long.chars().count(), 120);
    }

    #[test]
    fn output_summary_shows_the_items_cut() {
        assert_eq!(
            output_summary(&json!({ "items": [{}, {}], "itemsTotal": 616, "total": 9 })),
            "items=2 of 616, total=9"
        );
        assert_eq!(
            output_summary(&json!({ "itemsTotal": 616 })),
            "itemsTotal=616"
        );
    }

    #[test]
    fn query_params_from_flags() {
        assert!(query_params(None, None, &InsightFilters::default()).is_empty());
        let filters = InsightFilters {
            include_all: true,
            application: Some("prod".to_string()),
            subsystem: Some("advisor".to_string()),
            server: None,
            limit: Some(20),
        };
        assert_eq!(
            query_params(Some(InsightDashboard::AiAppsApplication), None, &filters),
            [
                (
                    "dashboard",
                    "INSIGHT_DASHBOARD_AI_APPS_APPLICATION".to_string()
                ),
                ("includeAll", "true".to_string()),
                ("application", "prod".to_string()),
                ("subsystem", "advisor".to_string()),
                ("limit", "20".to_string()),
            ]
        );
    }

    #[test]
    fn filters_only_on_their_area() {
        let server = InsightFilters {
            server: Some("github".to_string()),
            ..Default::default()
        };
        assert_eq!(server.check(InsightArea::AiApps, None), Ok(()));
        assert_eq!(
            server.check(InsightArea::CodeAgents, None),
            Err("--server is only for --area ai-apps".to_string())
        );
        let subsystem = InsightFilters {
            subsystem: Some("advisor".to_string()),
            ..Default::default()
        };
        assert_eq!(subsystem.check(InsightArea::AiAppDrilldown, None), Ok(()));
        assert_eq!(
            subsystem.check(InsightArea::AiApps, None),
            Err("--subsystem is only for --area ai-app-drilldown".to_string())
        );
        assert_eq!(
            InsightFilters::default().check(InsightArea::AiSpm, None),
            Ok(())
        );
    }

    #[test]
    fn filters_refuse_empty_values_and_server_on_the_apps_overview() {
        let empty = InsightFilters {
            application: Some(String::new()),
            ..Default::default()
        };
        assert_eq!(
            empty.check(InsightArea::AiAppDrilldown, None),
            Err("--application must not be empty".to_string())
        );
        let server = InsightFilters {
            server: Some("github".to_string()),
            ..Default::default()
        };
        assert_eq!(
            server.check(InsightArea::AiApps, Some(InsightDashboard::AiAppsOverview)),
            Err("--server is not for --dashboard ai-apps-overview".to_string())
        );
        assert_eq!(
            server.check(InsightArea::AiApps, Some(InsightDashboard::McpServer)),
            Ok(())
        );
    }

    #[test]
    fn text_rows_per_dashboard_computed_at() {
        let (at, rows) = text_rows(
            &json!({
                "insights": [],
                "computedAt": {
                    "INSIGHT_DASHBOARD_CODE_AGENTS_OVERVIEW": "2026-12-08T03:00:00.000Z",
                    "INSIGHT_DASHBOARD_OPENAI_ADMIN": null
                }
            }),
            "p",
        );
        assert_eq!(
            at,
            "code-agents-overview 2026-12-08T03:00:00.000Z, openai-admin never computed"
        );
        assert!(rows.is_empty());
    }

    #[test]
    fn text_rows_single_and_absent_computed_at() {
        let (at, _) = text_rows(&json!({ "computedAt": "2026-12-08T03:00:00.000Z" }), "p");
        assert_eq!(at, "2026-12-08T03:00:00.000Z");
        let (at, rows) = text_rows(&json!({}), "p");
        assert_eq!(at, "never computed");
        assert!(rows.is_empty());
    }

    #[test]
    fn text_rows_columns_and_state() {
        let (_, rows) = text_rows(
            &json!({
                "insights": [
                    {
                        "ruleId": "cursor.unusedSeats",
                        "dashboard": "INSIGHT_DASHBOARD_CURSOR",
                        "meta": { "tab": "INSIGHT_TAB_COST", "severity": "INSIGHT_SEVERITY_MEDIUM" },
                        "output": { "idle_share": 0.25 },
                        "alert": { "alertId": "al-1" },
                        "filteredByThreshold": false
                    },
                    {
                        "ruleId": "cursor.hiddenRule",
                        "dashboard": "INSIGHT_DASHBOARD_CURSOR",
                        "output": { "n": 1 },
                        "hidden": { "by": "u" }
                    },
                    { "ruleId": "cursor.quiet", "output": {}, "filteredByThreshold": true },
                    { "ruleId": "cursor.both", "hidden": { "by": "u" }, "filteredByThreshold": true }
                ]
            }),
            "p",
        );
        assert_eq!(
            rows[0],
            [
                "p",
                "cursor.unusedSeats",
                "cursor",
                "cost",
                "medium",
                "",
                "idle_share=0.25",
                "al-1"
            ]
        );
        assert_eq!(rows[1][5], "hidden");
        assert_eq!(rows[2][5], "not fired");
        assert_eq!(rows[2][6], "");
        assert_eq!(rows[3][5], "hidden, not fired");
    }
}
