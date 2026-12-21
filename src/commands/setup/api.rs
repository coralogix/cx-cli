use reqwest::Method;
use serde_json::{json, Value};

use crate::api_client::CxClient;
use crate::error::Result;

const RUNS_BASE: &str = "/api/v1/integration-flows/v1/integrations";

/// The integration-flows service. Responses are returned as raw text: the run's nodes arrive in
/// flow order as a JSON object, and `serde_json::Value` would sort them.
pub struct IntegrationFlowsApi<'a> {
    client: &'a CxClient,
}

impl<'a> IntegrationFlowsApi<'a> {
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

    pub async fn start(&self, integration: &str, flow: Option<&str>) -> Result<String> {
        let body = match flow {
            Some(flow) => json!({ "flow": flow }),
            None => json!({}),
        };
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

    pub async fn update_node(
        &self,
        integration: &str,
        run: &str,
        node: &str,
        body: &Value,
    ) -> Result<String> {
        self.client
            .send_raw(
                Method::PATCH,
                &run_path(integration, run, &format!("/nodes/{node}")),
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

fn path(integration: &str, suffix: &str) -> String {
    format!("{RUNS_BASE}/{integration}{suffix}")
}

fn run_path(integration: &str, run: &str, suffix: &str) -> String {
    path(integration, &format!("/runs/{run}{suffix}"))
}

#[cfg(test)]
mod tests {
    use super::{path, run_path};

    #[test]
    fn paths_follow_the_gateway_routes() {
        assert_eq!(
            run_path("claude-code", "a07e", "/nodes/key.create"),
            "/api/v1/integration-flows/v1/integrations/claude-code/runs/a07e/nodes/key.create"
        );
        assert_eq!(
            path("claude-code", ""),
            "/api/v1/integration-flows/v1/integrations/claude-code"
        );
    }
}
