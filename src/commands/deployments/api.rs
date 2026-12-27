//! HTTP client for the ops-events gateway (`POST /v1/ops-events`).

use serde::Deserialize;
use serde_json::Value;

use crate::api_client::CxClient;
use crate::error::Result;

/// REST path of `OpsEventsIngestService.CreateOpsEvent` (grpc-gateway).
pub const OPS_EVENTS_PATH: &str = "/v1/ops-events";

/// `CreateOpsEventResponse`: the id the gateway gives the event.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateOpsEventResponse {
    pub id: Option<String>,
}

/// The ingress (send-your-data) base URL for a profile's API endpoint.
///
/// Coralogix serves ingest on the host whose `api` label is replaced by
/// `ingress`: `api.eu2.coralogix.com` -> `ingress.eu2.coralogix.com`,
/// `api.gov1.coralogixgov.us` -> `ingress.gov1.coralogixgov.us`, and for IBM
/// Cloud Logs `<id>.api.<region>.logs.cloud.ibm.com` ->
/// `<id>.ingress.<region>.logs.cloud.ibm.com`. The ingress host skips the
/// team's IP access list, like every send-your-data endpoint. The gov and IBM
/// hosts follow the same pattern but are not confirmed for ops-events yet, so
/// the help tells those users to pass `--ingress-url`. A host without
/// an `api` label (BYOC, private link) needs `--ingress-url`.
pub fn ingress_endpoint(api_endpoint: &str) -> std::result::Result<String, IngressError> {
    let trimmed = api_endpoint.trim().trim_end_matches('/');
    let no_label = || IngressError::NoApiLabel(api_endpoint.to_string());
    if trimmed.is_empty() {
        return Err(no_label());
    }
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let mut url = url::Url::parse(&with_scheme).map_err(|_| no_label())?;
    let host = match url.host() {
        Some(url::Host::Domain(host)) => host.to_ascii_lowercase(),
        _ => return Err(no_label()),
    };
    let mut labels: Vec<&str> = host.split('.').collect();
    let api = labels
        .iter()
        .position(|label| *label == "api")
        .ok_or_else(no_label)?;
    labels[api] = "ingress";
    url.set_host(Some(&labels.join(".")))
        .map_err(|_| no_label())?;
    url.set_path("");
    url.set_query(None);
    Ok(url.as_str().trim_end_matches('/').to_string())
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum IngressError {
    #[error(
        "cannot find the ingress host for '{0}': it has no `api.` label. \
         Pass --ingress-url https://ingress.<your domain>"
    )]
    NoApiLabel(String),
}

pub struct OpsEventsApi<'a> {
    client: &'a CxClient,
}

impl<'a> OpsEventsApi<'a> {
    pub fn new(client: &'a CxClient) -> Self {
        Self { client }
    }

    pub async fn create(&self, body: &Value) -> Result<CreateOpsEventResponse> {
        self.client.post(OPS_EVENTS_PATH, body).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn deserialize_create_response() {
        let resp: CreateOpsEventResponse =
            serde_json::from_value(json!({ "id": "550e8400-e29b-41d4-a716-446655440000" }))
                .expect("deserializes");
        assert_eq!(
            resp.id.as_deref(),
            Some("550e8400-e29b-41d4-a716-446655440000")
        );
    }

    #[test]
    fn deserialize_create_response_without_id() {
        let resp: CreateOpsEventResponse = serde_json::from_value(json!({})).expect("deserializes");
        assert!(resp.id.is_none());
    }

    #[test]
    fn ingress_replaces_the_api_label() {
        assert_eq!(
            ingress_endpoint("https://api.eu2.coralogix.com").as_deref(),
            Ok("https://ingress.eu2.coralogix.com")
        );
    }
}
