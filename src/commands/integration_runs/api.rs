use reqwest::Method;
use serde_json::{json, Map, Value};

use crate::api_client::CxClient;
use crate::error::Result;

const RUNS_BASE: &str = "/api/v1/integration-flows/v1/integrations";

/// The integration-flows service. Responses are returned as raw text, so `-o json` prints them
/// exactly as the service wrote them, graph fields in the order written.
pub struct IntegrationRunsApi<'a> {
    client: &'a CxClient,
}

impl<'a> IntegrationRunsApi<'a> {
    pub fn new(client: &'a CxClient) -> Self {
        Self { client }
    }

    /// The graph, the instructions and the team's runs of the integration.
    pub async fn list(&self, integration: &str) -> Result<String> {
        self.client
            .send_raw(Method::GET, &path(integration, ""), None)
            .await
    }

    pub async fn get(&self, integration: &str, run: &str) -> Result<String> {
        self.client
            .send_raw(Method::GET, &run_path(integration, run, ""), None)
            .await
    }

    pub async fn start(
        &self,
        integration: &str,
        flow: Option<&str>,
        name: Option<&str>,
    ) -> Result<String> {
        let body = start_body(flow, name);
        self.client
            .send_raw(Method::POST, &path(integration, "/start"), Some(&body))
            .await
    }

    pub async fn set_flow(&self, integration: &str, run: &str, flow: &str) -> Result<String> {
        self.client
            .send_raw(
                Method::PUT,
                &run_path(integration, run, "/flow"),
                Some(&json!({ "flow": flow })),
            )
            .await
    }

    /// Sets the run's name, or clears it with `None`.
    pub async fn set_name(
        &self,
        integration: &str,
        run: &str,
        name: Option<&str>,
    ) -> Result<String> {
        self.client
            .send_raw(
                Method::PATCH,
                &run_path(integration, run, ""),
                Some(&json!({ "name": name })),
            )
            .await
    }

    /// Reports one milestone: its status, step, waiting, note, and the facts to set or remove.
    pub async fn update_milestone(
        &self,
        integration: &str,
        run: &str,
        milestone: &str,
        body: &Value,
    ) -> Result<String> {
        self.client
            .send_raw(
                Method::PATCH,
                &run_path(integration, run, &format!("/milestones/{milestone}")),
                Some(body),
            )
            .await
    }

    pub async fn reset(&self, integration: &str, run: &str) -> Result<()> {
        self.client
            .send_raw(Method::DELETE, &run_path(integration, run, ""), None)
            .await?;
        Ok(())
    }
}

fn start_body(flow: Option<&str>, name: Option<&str>) -> Value {
    let mut body = Map::new();
    if let Some(flow) = flow {
        body.insert("flow".into(), json!(flow));
    }
    if let Some(name) = name {
        body.insert("name".into(), json!(name));
    }
    Value::Object(body)
}

fn path(integration: &str, suffix: &str) -> String {
    format!("{RUNS_BASE}/{integration}{suffix}")
}

fn run_path(integration: &str, run: &str, suffix: &str) -> String {
    path(integration, &format!("/runs/{run}{suffix}"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{path, run_path, start_body};

    #[test]
    fn paths_follow_the_gateway_routes() {
        assert_eq!(
            run_path("claude-code", "a07e", "/milestones/key"),
            "/api/v1/integration-flows/v1/integrations/claude-code/runs/a07e/milestones/key"
        );
        assert_eq!(
            path("claude-code", ""),
            "/api/v1/integration-flows/v1/integrations/claude-code"
        );
        assert_eq!(
            run_path("claude-code", "a07e", ""),
            "/api/v1/integration-flows/v1/integrations/claude-code/runs/a07e"
        );
    }

    #[test]
    fn start_body_sends_only_what_is_given() {
        assert_eq!(start_body(None, None), json!({}));
        assert_eq!(start_body(Some("A"), None), json!({ "flow": "A" }));
        assert_eq!(
            start_body(Some("A"), Some("payments")),
            json!({ "flow": "A", "name": "payments" })
        );
        assert_eq!(
            start_body(None, Some("payments")),
            json!({ "name": "payments" })
        );
    }
}
