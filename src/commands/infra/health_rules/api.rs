use serde::Deserialize;
use serde_json::Value;

use crate::api_client::CxClient;
use crate::commands::infra::api::encode_resource_id;
use crate::error::Result;

const RULES_BASE: &str = "/mgmt/openapi/5/infrastructure/health-rules/v1";
const POLICIES_BASE: &str = "/mgmt/openapi/5/infrastructure/health-policies/v1";

/// One page of health rules. A rule stays a JSON value, so a field the API
/// adds later still reaches the output.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListRulesResponse {
    #[serde(default)]
    pub rules: Vec<Value>,
    /// Empty on the last page.
    pub next_page_token: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListBuiltInPoliciesResponse {
    #[serde(default)]
    pub policies: Vec<Value>,
}

/// Build the query parameters for one page of rules.
pub fn list_query_params(
    resource_type: Option<&str>,
    page_size: Option<u16>,
    page_token: Option<&str>,
) -> Vec<(String, String)> {
    let mut params = Vec::new();
    if let Some(resource_type) = resource_type {
        params.push(("resource_type".to_string(), resource_type.to_string()));
    }
    if let Some(page_size) = page_size {
        params.push(("page_size".to_string(), page_size.to_string()));
    }
    if let Some(page_token) = page_token {
        params.push(("page_token".to_string(), page_token.to_string()));
    }
    params
}

fn rule_path(id: &str) -> String {
    format!("{RULES_BASE}/{}", encode_resource_id(id))
}

pub struct HealthRulesApi<'a> {
    client: &'a CxClient,
}

impl<'a> HealthRulesApi<'a> {
    pub fn new(client: &'a CxClient) -> Self {
        Self { client }
    }

    pub async fn list(
        &self,
        resource_type: Option<&str>,
        page_size: Option<u16>,
        page_token: Option<&str>,
    ) -> Result<ListRulesResponse> {
        let owned = list_query_params(resource_type, page_size, page_token);
        let params: Vec<(&str, &str)> = owned
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        self.client.get(RULES_BASE, &params).await
    }

    pub async fn get(&self, id: &str) -> Result<Value> {
        self.client.get(&rule_path(id), &[]).await
    }

    pub async fn create(&self, body: &Value) -> Result<Value> {
        self.client.post(RULES_BASE, body).await
    }

    /// Changes only the fields that `update_mask` names (comma-separated).
    pub async fn update(&self, id: &str, update_mask: &str, body: &Value) -> Result<Value> {
        self.client
            .patch_with_query(&rule_path(id), &[("update_mask", update_mask)], body)
            .await
    }

    pub async fn delete(&self, id: &str) -> Result<Value> {
        self.client.delete(&rule_path(id)).await
    }

    /// The built-in policies a rule can run, all of them or those of one
    /// resource type.
    pub async fn built_in_policies(
        &self,
        resource_type: Option<&str>,
    ) -> Result<ListBuiltInPoliciesResponse> {
        let params: Vec<(&str, &str)> = resource_type
            .map(|resource_type| ("resource_type", resource_type))
            .into_iter()
            .collect();
        self.client.get(POLICIES_BASE, &params).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn list_query_includes_the_filter_and_pagination() {
        assert_eq!(
            list_query_params(
                Some("k8s_cluster_name:k8s_deployment_name:k8s_namespace_name"),
                Some(50),
                Some("opaque-cursor")
            ),
            vec![
                (
                    "resource_type".to_string(),
                    "k8s_cluster_name:k8s_deployment_name:k8s_namespace_name".to_string()
                ),
                ("page_size".to_string(), "50".to_string()),
                ("page_token".to_string(), "opaque-cursor".to_string()),
            ]
        );
        assert!(list_query_params(None, None, None).is_empty());
    }

    #[test]
    fn deserialize_list_rules_response() {
        let response: ListRulesResponse = serde_json::from_value(json!({
            "rules": [{
                "id": "0193c2a4-5b6c-7d8e-9f01-23456789abcd",
                "name": "Production deployments",
                "resourceType": "k8s_cluster_name:k8s_deployment_name:k8s_namespace_name",
                "enabled": true,
                "ruleScope": {
                    "filters": [{
                        "source": "SCOPE_FILTER_SOURCE_ATTRIBUTE",
                        "key": "k8s_cluster_name",
                        "value": "prod-",
                        "operator": "SCOPE_FILTER_OPERATOR_PREFIX"
                    }],
                    "excluded": []
                },
                "policies": [{
                    "builtinPolicyId": "0193c2a4-5b6c-7d8e-9f01-23456789ab01",
                    "policyId": "0193c2a4-5b6c-7d8e-9f01-23456789ab02",
                    "policyCustomization": {
                        "semanticKey": "cpu_utilization_threshold",
                        "value": 0.9
                    }
                }]
            }],
            "nextPageToken": "next-cursor"
        }))
        .unwrap();

        assert_eq!(response.rules.len(), 1);
        assert_eq!(
            response.rules[0]["policies"][0]["policyCustomization"]["value"],
            0.9
        );
        assert_eq!(response.next_page_token.as_deref(), Some("next-cursor"));
    }

    #[test]
    fn deserialize_last_page_of_rules() {
        let response: ListRulesResponse =
            serde_json::from_value(json!({ "rules": [], "nextPageToken": "" })).unwrap();
        assert!(response.rules.is_empty());
        assert_eq!(response.next_page_token.as_deref(), Some(""));
    }

    #[test]
    fn deserialize_empty_list_rules_response() {
        let response: ListRulesResponse = serde_json::from_value(json!({})).unwrap();
        assert!(response.rules.is_empty());
        assert!(response.next_page_token.is_none());
    }

    #[test]
    fn deserialize_built_in_policies_response() {
        let response: ListBuiltInPoliciesResponse = serde_json::from_value(json!({
            "policies": [{
                "id": "0193c2a4-5b6c-7d8e-9f01-23456789ab01",
                "resourceType": "k8s_cluster_name:k8s_deployment_name:k8s_namespace_name",
                "name": "Deployment replicas unavailable",
                "description": "Fewer replicas are available than desired.",
                "enabled": true,
                "threshold": 0.9
            }]
        }))
        .unwrap();

        assert_eq!(response.policies.len(), 1);
        assert_eq!(response.policies[0]["threshold"], 0.9);
    }

    #[test]
    fn deserialize_empty_built_in_policies_response() {
        let response: ListBuiltInPoliciesResponse = serde_json::from_value(json!({})).unwrap();
        assert!(response.policies.is_empty());
    }

    #[test]
    fn rule_path_escapes_reserved_characters() {
        assert_eq!(
            rule_path("0193c2a4-5b6c-7d8e-9f01-23456789abcd"),
            format!("{RULES_BASE}/0193c2a4-5b6c-7d8e-9f01-23456789abcd")
        );
        assert_eq!(rule_path("a/b?c"), format!("{RULES_BASE}/a%2Fb%3Fc"));
    }
}
