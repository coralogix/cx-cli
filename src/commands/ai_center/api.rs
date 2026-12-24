//! REST client for the Coralogix AI Center (AI v3) configuration APIs.
//!
//! The proto (`com/coralogixapis/ai/v3`) annotates paths like `/ai/applications/v3`,
//! but openapi-facade serves them under the management gateway mount `/mgmt/openapi/5`
//! (the mount every management command uses) — hence the [`AI_BASE`] prefix. There is
//! deliberately no delete for custom-evaluation policies or applications, and no
//! whole-map pricing delete: pricing changes go through a read-merge-write of the map.

use serde::Deserialize;
use serde_json::{json, Value};

use super::insights::{api_enum, flag_name, permission, InsightArea, InsightDashboard, InsightTab};
use crate::api_client::CxClient;
use crate::error::{CxError, Result};

/// openapi-facade management gateway mount that fronts the AI v3 proto routes.
const AI_BASE: &str = "/mgmt/openapi/5/ai";

/// The insights HTTP API, served outside the openapi-facade mount.
const INSIGHTS_BASE: &str = "/mgmt/api/ai-center/insights/v1";

// --- Response types ---
//
// All three list routes return their rows as raw `Value`s so JSON/toon output
// preserves every field the API sends; the text renderers read the columns they
// need off the raw object. Each wrapper just names the array key the route uses.

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApplicationItems {
    #[serde(default)]
    ai_applications: Vec<Value>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EvaluationItems {
    #[serde(default)]
    ai_evaluations: Vec<Value>,
}

/// Best-effort evaluation-type label from an evaluation item's `config` oneof
/// (the variant key names the type); "-" when absent.
pub fn eval_config_type(item: &Value) -> String {
    item.get("config")
        .and_then(Value::as_object)
        .and_then(|m| m.keys().next())
        .cloned()
        .unwrap_or_else(|| "-".to_string())
}

/// Wrapper for the two custom-evaluation list routes, which both return `{ "items": [...] }`.
/// Items are kept as raw `Value` so JSON/toon output preserves every policy field
/// (config, instructions, examples, policyType, …); the text table reads what it needs.
#[derive(Debug, Default, Deserialize)]
struct CustomEvaluationItems {
    #[serde(default)]
    items: Vec<Value>,
}

// --- API ---

/// `GET /ai/code-agents/v3` response: the product/integration-type pairs marked as integrated.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodeAgentsResponse {
    #[serde(default)]
    code_agents: Vec<CodeAgentEntry>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeAgentEntry {
    pub product: String,
    #[serde(default)]
    pub integration_types: Vec<String>,
}

pub struct AiCenterApi<'a> {
    client: &'a CxClient,
}

impl<'a> AiCenterApi<'a> {
    pub fn new(client: &'a CxClient) -> Self {
        Self { client }
    }

    // ── Reads ────────────────────────────────────────────────────────

    /// GET /ai/applications/v3 — list AI applications (raw items).
    pub async fn list_applications(&self, params: &[(&str, &str)]) -> Result<Vec<Value>> {
        let resp: ApplicationItems = self
            .client
            .get(&format!("{AI_BASE}/applications/v3"), params)
            .await?;
        Ok(resp.ai_applications)
    }

    /// GET /ai/applications/v3/{id}.
    pub async fn get_application(&self, id: &str) -> Result<Value> {
        self.client
            .get(&format!("{AI_BASE}/applications/v3/{id}"), &[])
            .await
    }

    /// GET /ai/evaluations/v3 — configured evaluations/policies (raw items; optionally per app).
    pub async fn list_evaluations(&self, params: &[(&str, &str)]) -> Result<Vec<Value>> {
        let resp: EvaluationItems = self
            .client
            .get(&format!("{AI_BASE}/evaluations/v3"), params)
            .await?;
        Ok(resp.ai_evaluations)
    }

    /// GET /ai/evaluations/v3/{id}.
    pub async fn get_evaluation(&self, id: &str) -> Result<Value> {
        self.client
            .get(&format!("{AI_BASE}/evaluations/v3/{id}"), &[])
            .await
    }

    /// GET /ai/evaluation-counts/v3/per-type — app count per evaluation type (coverage).
    pub async fn count_apps_per_eval_type(&self) -> Result<Value> {
        self.client
            .get(&format!("{AI_BASE}/evaluation-counts/v3/per-type"), &[])
            .await
    }

    /// GET /ai/custom-evaluations/v3 — all custom evaluations (raw items).
    pub async fn list_custom_evaluations(&self) -> Result<Vec<Value>> {
        let resp: CustomEvaluationItems = self
            .client
            .get(&format!("{AI_BASE}/custom-evaluations/v3"), &[])
            .await?;
        Ok(resp.items)
    }

    /// GET /ai/custom-evaluations/v3/by-application/{application_id} (raw items).
    pub async fn list_custom_evaluations_for_application(
        &self,
        application_id: &str,
    ) -> Result<Vec<Value>> {
        let resp: CustomEvaluationItems = self
            .client
            .get(
                &format!("{AI_BASE}/custom-evaluations/v3/by-application/{application_id}"),
                &[],
            )
            .await?;
        Ok(resp.items)
    }

    /// GET /ai/model-pricing/v3 — the team's custom model pricing overrides.
    pub async fn get_model_pricing(&self) -> Result<Value> {
        self.client
            .get(&format!("{AI_BASE}/model-pricing/v3"), &[])
            .await
    }

    /// GET /ai/model-pricing/v3/defaults: built-in prices; models with no default are left out.
    pub async fn get_default_model_pricing(&self, model_names: &[String]) -> Result<Value> {
        let params: Vec<(&str, &str)> = model_names
            .iter()
            .map(|n| ("modelNames", n.as_str()))
            .collect();
        self.client
            .get(&format!("{AI_BASE}/model-pricing/v3/defaults"), &params)
            .await
    }

    /// GET /insights/v1/{area}: the area's insights, or one dashboard's; passed through.
    pub async fn get_insights(
        &self,
        area: InsightArea,
        dashboard: Option<InsightDashboard>,
        tab: Option<InsightTab>,
    ) -> Result<Value> {
        let path = format!("{INSIGHTS_BASE}/{}", flag_name(&area));
        let mut params = Vec::new();
        if let Some(d) = dashboard {
            params.push(("dashboard", api_enum("INSIGHT_DASHBOARD_", &d)));
        }
        if let Some(t) = tab {
            params.push(("tab", api_enum("INSIGHT_TAB_", &t)));
        }
        let params: Vec<(&str, &str)> = params.iter().map(|(k, v)| (*k, v.as_str())).collect();
        self.client.get(&path, &params).await.map_err(|e| match e {
            CxError::Permission(msg) => CxError::Permission(format!(
                "{msg} This area needs {}. An API key that is not valid also gets 403, so check the key too.",
                permission(area)
            )),
            other => other,
        })
    }

    // ── Writes ───────────────────────────────────────────────────────

    /// GET /ai/code-agents/v3 - the marked code agent integrations.
    pub async fn get_code_agents(&self) -> Result<Vec<CodeAgentEntry>> {
        let resp: CodeAgentsResponse = self
            .client
            .get(&format!("{AI_BASE}/code-agents/v3"), &[])
            .await?;
        Ok(resp.code_agents)
    }

    /// PromQL instant query, raw response (used by the code agents detection probes).
    pub async fn promql_instant(&self, query: &str) -> Result<Value> {
        self.client
            .get("/metrics/api/v1/query", &[("query", query)])
            .await
    }

    /// PromQL instant query at a unix time, raw response.
    pub async fn promql_instant_at(&self, query: &str, time: i64) -> Result<Value> {
        self.client
            .get(
                "/metrics/api/v1/query",
                &[("query", query), ("time", &time.to_string())],
            )
            .await
    }

    /// POST /ai/evaluations/v3 — create (enable) an evaluation on an application.
    pub async fn create_evaluation(&self, body: &Value) -> Result<Value> {
        self.client
            .post(&format!("{AI_BASE}/evaluations/v3"), body)
            .await
    }

    /// PATCH /ai/evaluations/v3/{id}.
    pub async fn update_evaluation(&self, id: &str, body: &Value) -> Result<Value> {
        self.client
            .patch(&format!("{AI_BASE}/evaluations/v3/{id}"), body)
            .await
    }

    /// DELETE /ai/evaluations/v3/{id} — remove an evaluation from its application.
    pub async fn delete_evaluation(&self, id: &str) -> Result<Value> {
        self.client
            .delete(&format!("{AI_BASE}/evaluations/v3/{id}"))
            .await
    }

    /// POST /ai/custom-evaluations/v3 — create a custom evaluation (policy).
    pub async fn create_custom_evaluation(&self, body: &Value) -> Result<Value> {
        self.client
            .post(&format!("{AI_BASE}/custom-evaluations/v3"), body)
            .await
    }

    /// PATCH /ai/custom-evaluations/v3/{id}.
    pub async fn update_custom_evaluation(&self, id: &str, body: &Value) -> Result<Value> {
        self.client
            .patch(&format!("{AI_BASE}/custom-evaluations/v3/{id}"), body)
            .await
    }

    /// POST /ai/custom-evaluations/v3/{id}/applications/{application_id} — attach a
    /// custom evaluation (policy) to an application (the LinkCustomEvaluation RPC).
    pub async fn add_policy_to_application(
        &self,
        evaluation_id: &str,
        application_id: &str,
    ) -> Result<Value> {
        self.client
            .post_empty(
                &format!(
                    "{AI_BASE}/custom-evaluations/v3/{evaluation_id}/applications/{application_id}"
                ),
                &[],
            )
            .await
    }

    /// DELETE /ai/custom-evaluations/v3/{id}/applications/{application_id} — detach a
    /// custom evaluation (policy) from an application (reversible; the policy survives).
    pub async fn remove_policy_from_application(
        &self,
        evaluation_id: &str,
        application_id: &str,
    ) -> Result<Value> {
        self.client
            .delete(&format!(
                "{AI_BASE}/custom-evaluations/v3/{evaluation_id}/applications/{application_id}"
            ))
            .await
    }

    /// PUT /ai/model-pricing/v3: replaces the whole override map, sent as `{"prices": …}`.
    pub async fn set_model_pricing(&self, prices: &Value) -> Result<Value> {
        let body = json!({ "prices": prices });
        self.client
            .put(&format!("{AI_BASE}/model-pricing/v3"), &body)
            .await
    }
}

// --- Tests ---

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn application_items_preserve_full_object() {
        // Raw items keep every field (incl. createdAt/companyId) for JSON/toon.
        let body = json!({
            "aiApplications": [
                { "id": "a-1", "application": "Production", "subsystem": "Advisor",
                  "guardrailsIntegrated": true, "companyId": "42", "createdAt": "2026-01-01" }
            ]
        });
        let resp: ApplicationItems = serde_json::from_value(body).unwrap();
        assert_eq!(resp.ai_applications.len(), 1);
        assert_eq!(resp.ai_applications[0]["id"], "a-1");
        assert_eq!(resp.ai_applications[0]["guardrailsIntegrated"], true);
        assert_eq!(resp.ai_applications[0]["companyId"], "42");
    }

    #[test]
    fn empty_application_items() {
        let resp: ApplicationItems = serde_json::from_value(json!({})).unwrap();
        assert!(resp.ai_applications.is_empty());
    }

    #[test]
    fn evaluation_items_and_config_type() {
        let body = json!({
            "aiEvaluations": [
                { "id": "e-1", "application": "Prod", "subsystem": "Sub", "isEnabled": true,
                  "target": "RESPONSE", "threshold": 0.8, "config": { "toxicity": {} } },
                { "id": "e-2", "application": "Prod", "subsystem": "Sub" }
            ]
        });
        let resp: EvaluationItems = serde_json::from_value(body).unwrap();
        assert_eq!(resp.ai_evaluations.len(), 2);
        assert_eq!(eval_config_type(&resp.ai_evaluations[0]), "toxicity");
        assert_eq!(resp.ai_evaluations[0]["isEnabled"], true);
        assert_eq!(eval_config_type(&resp.ai_evaluations[1]), "-");
    }

    #[test]
    fn code_agents_response_deserializes() {
        let body = json!({
            "codeAgents": [
                { "product": "CURSOR", "integrationTypes": ["CORALOGIX_HOOK", "VENDOR_TEAM_API"] },
                { "product": "CODEX" }
            ]
        });
        let resp: CodeAgentsResponse = serde_json::from_value(body).unwrap();
        assert_eq!(resp.code_agents.len(), 2);
        assert_eq!(resp.code_agents[0].product, "CURSOR");
        assert_eq!(
            resp.code_agents[0].integration_types,
            ["CORALOGIX_HOOK", "VENDOR_TEAM_API"]
        );
        assert!(resp.code_agents[1].integration_types.is_empty());

        let empty: CodeAgentsResponse = serde_json::from_value(json!({})).unwrap();
        assert!(empty.code_agents.is_empty());
    }

    #[test]
    fn custom_evaluation_items_preserve_full_object() {
        // Items are raw Values, so every policy field (incl. config/instructions)
        // survives for JSON/toon output, not just the columns the table reads.
        let body = json!({
            "items": [
                { "id": "c-1", "name": "No PII", "description": "block pii",
                  "applicationIds": ["a-1", "a-2"],
                  "config": { "instructions": "reject PII", "policyType": "SECURITY" } }
            ]
        });
        let resp: CustomEvaluationItems = serde_json::from_value(body).unwrap();
        assert_eq!(resp.items.len(), 1);
        assert_eq!(resp.items[0]["name"], "No PII");
        assert_eq!(resp.items[0]["config"]["policyType"], "SECURITY");
    }
}
