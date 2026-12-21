use serde::Deserialize;
use serde_json::{Map, Value};

use crate::error::Result;

use crate::api_client::CxClient;
use crate::serde_helpers::string_or_number;

// --- Response types ---

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Connector {
    #[serde(default, deserialize_with = "string_or_number")]
    pub id: Option<String>,
    pub name: Option<String>,
    #[serde(rename = "type")]
    pub connector_type: Option<String>,
    pub enabled: Option<bool>,
    pub create_time: Option<String>,
    pub update_time: Option<String>,
    #[serde(default)]
    pub connector_config: Option<ConnectorConfig>,
}

#[derive(Debug, Default, Deserialize)]
pub struct ConnectorConfig {
    #[serde(default)]
    pub fields: Vec<ConfigField>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigField {
    #[serde(default)]
    pub field_name: String,
    /// Kept as a raw value: only string fields are read, and a non-string
    /// one (in a connector type we don't read) must not break `list`.
    #[serde(default)]
    pub value: Value,
}

impl Connector {
    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or("-")
    }

    pub fn display_type(&self) -> String {
        self.connector_type
            .as_deref()
            .map(|s| s.strip_prefix("CONNECTOR_TYPE_").unwrap_or(s).to_string())
            .unwrap_or_else(|| "-".to_string())
    }

    /// A config field's value when it is a fixed string: `None` when it is
    /// missing, empty or a Liquid template (`{{` / `{%`).
    fn fixed_field(&self, name: &str) -> Option<&str> {
        let value = self
            .connector_config
            .as_ref()?
            .fields
            .iter()
            .find(|f| f.field_name == name)?
            .value
            .as_str()?;
        (!value.is_empty() && !value.contains("{{") && !value.contains("{%")).then_some(value)
    }

    /// Who the connector notifies, read like Olly's `list_connectors`:
    /// `emails` for EMAIL, `channel` (with `#`) for SLACK, `team_id` and
    /// `channel_id` for MICROSOFT_TEAMS. `None` for other types and when the
    /// target is missing or a template, since there is nothing to match on.
    pub fn recipients(&self) -> Option<Map<String, Value>> {
        let mut out = Map::new();
        match self.display_type().as_str() {
            "EMAIL" => {
                let raw = self.fixed_field("emailAddresses")?;
                // Stored as a JSON array inside a string; an older plain
                // value is taken as the only address.
                let emails = match serde_json::from_str::<Value>(raw) {
                    Ok(Value::Array(items)) => items
                        .into_iter()
                        .map(|v| v.as_str().map(str::to_string))
                        .collect::<Option<Vec<_>>>()?,
                    Ok(_) => return None,
                    Err(_) => vec![raw.to_string()],
                };
                if emails.is_empty() {
                    return None;
                }
                out.insert("emails".into(), emails.into());
            }
            "SLACK" => {
                let channel = self.fixed_field("channel")?;
                let channel = if channel.starts_with('#') {
                    channel.to_string()
                } else {
                    format!("#{channel}")
                };
                out.insert("channel".into(), channel.into());
            }
            "MICROSOFT_TEAMS" => {
                out.insert("team_id".into(), self.fixed_field("teamId")?.into());
                out.insert("channel_id".into(), self.fixed_field("channelId")?.into());
            }
            _ => return None,
        }
        Some(out)
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListConnectorsResponse {
    #[serde(default)]
    pub connectors: Vec<Connector>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetConnectorResponse {
    pub connector: Option<Connector>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateConnectorResponse {
    pub connector: Option<Connector>,
}

#[derive(Debug, Deserialize)]
pub struct DeleteConnectorResponse {}

// --- API ---

const CONNECTORS_BASE: &str = "/mgmt/openapi/5/notifications/notification-center/v1/connectors";
/// Entity types are a sibling of the connectors collection, not nested under
/// it. A `GET .../connectors/entity-types` is answered with 404 "Connector
/// with id entity-types not found".
const ENTITY_TYPES_BASE: &str = "/mgmt/openapi/5/notifications/notification-center/v1/entity-types";

/// Path of the entity-subtypes listing for one entity type (e.g. `ALERTS`).
pub fn entity_subtypes_path(entity_type: &str) -> String {
    format!("{ENTITY_TYPES_BASE}/{entity_type}/entity-subtypes")
}

pub struct ConnectorsApi<'a> {
    client: &'a CxClient,
}

impl<'a> ConnectorsApi<'a> {
    pub fn new(client: &'a CxClient) -> Self {
        Self { client }
    }

    pub async fn list(&self) -> Result<ListConnectorsResponse> {
        self.client.get(CONNECTORS_BASE, &[]).await
    }

    pub async fn get(&self, id: &str) -> Result<Value> {
        let path = format!("{CONNECTORS_BASE}/{id}");
        self.client.get(&path, &[]).await
    }

    pub async fn create(&self, body: &Value) -> Result<CreateConnectorResponse> {
        self.client.post(CONNECTORS_BASE, body).await
    }

    pub async fn replace(&self, body: &Value) -> Result<Value> {
        self.client.put(CONNECTORS_BASE, body).await
    }

    pub async fn delete(&self, id: &str) -> Result<DeleteConnectorResponse> {
        let path = format!("{CONNECTORS_BASE}/{id}");
        self.client.delete(&path).await
    }

    pub async fn get_type_summaries(&self) -> Result<Value> {
        let path = format!("{CONNECTORS_BASE}/types/summaries");
        self.client.get(&path, &[]).await
    }

    pub async fn list_entity_types(&self) -> Result<Value> {
        self.client.get(ENTITY_TYPES_BASE, &[]).await
    }

    pub async fn list_entity_subtypes(&self, entity_type: &str) -> Result<Value> {
        self.client
            .get(&entity_subtypes_path(entity_type), &[])
            .await
    }
}

// --- Tests ---

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn deserialize_list_response() {
        let json = json!({
            "connectors": [
                {
                    "id": "conn-001",
                    "name": "Slack Notifications",
                    "type": "CONNECTOR_TYPE_SLACK",
                    "enabled": true,
                    "createTime": "2024-01-01T00:00:00Z"
                },
                {
                    "id": "conn-002",
                    "name": "PagerDuty",
                    "type": "CONNECTOR_TYPE_PAGERDUTY",
                    "enabled": false
                }
            ]
        });

        let resp: ListConnectorsResponse = serde_json::from_value(json).unwrap();
        assert_eq!(resp.connectors.len(), 2);
        assert_eq!(resp.connectors[0].display_name(), "Slack Notifications");
        assert_eq!(resp.connectors[0].display_type(), "SLACK");
        assert_eq!(resp.connectors[0].enabled, Some(true));
        assert_eq!(resp.connectors[1].display_type(), "PAGERDUTY");
    }

    #[test]
    fn deserialize_empty_list() {
        let json = json!({});
        let resp: ListConnectorsResponse = serde_json::from_value(json).unwrap();
        assert!(resp.connectors.is_empty());
    }

    #[test]
    fn deserialize_get_response() {
        let json = json!({
            "connector": {
                "id": "conn-001",
                "name": "Slack Notifications"
            }
        });
        let resp: GetConnectorResponse = serde_json::from_value(json).unwrap();
        assert_eq!(resp.connector.unwrap().id.as_deref(), Some("conn-001"));
    }

    #[test]
    fn deserialize_create_response() {
        let json = json!({
            "connector": { "id": "conn-new", "name": "New Connector" }
        });
        let resp: CreateConnectorResponse = serde_json::from_value(json).unwrap();
        assert_eq!(resp.connector.unwrap().id.as_deref(), Some("conn-new"));
    }

    #[test]
    fn deserialize_delete_response() {
        let json = json!({});
        let _resp: DeleteConnectorResponse = serde_json::from_value(json).unwrap();
    }

    #[test]
    fn entity_subtypes_path_is_sibling_of_connectors() {
        assert_eq!(
            entity_subtypes_path("ALERTS"),
            "/mgmt/openapi/5/notifications/notification-center/v1/entity-types/ALERTS/entity-subtypes"
        );
        assert!(!ENTITY_TYPES_BASE.starts_with(CONNECTORS_BASE));
    }

    #[test]
    fn deserialize_entity_types_empty() {
        let json = json!({});
        let _resp: Value = serde_json::from_value(json).unwrap();
    }

    #[test]
    fn display_missing_fields() {
        let conn = Connector {
            id: None,
            name: None,
            connector_type: None,
            enabled: None,
            create_time: None,
            update_time: None,
            connector_config: None,
        };
        assert_eq!(conn.display_name(), "-");
        assert_eq!(conn.display_type(), "-");
    }

    fn connector(kind: &str, fields: Value) -> Connector {
        serde_json::from_value(json!({
            "id": "c1",
            "name": "n",
            "type": kind,
            "connectorConfig": { "fields": fields }
        }))
        .unwrap()
    }

    #[test]
    fn email_recipients_from_json_array_string() {
        let c = connector(
            "EMAIL",
            json!([{ "fieldName": "emailAddresses", "value": "[\"a@x.io\",\"b@x.io\"]" }]),
        );
        assert_eq!(
            c.recipients().unwrap()["emails"],
            json!(["a@x.io", "b@x.io"])
        );
    }

    #[test]
    fn email_plain_value_is_the_only_address() {
        let c = connector(
            "EMAIL",
            json!([{ "fieldName": "emailAddresses", "value": "a@x.io" }]),
        );
        assert_eq!(c.recipients().unwrap()["emails"], json!(["a@x.io"]));
    }

    #[test]
    fn email_empty_or_non_string_array_has_no_recipients() {
        for value in ["[]", "[1]", "{}", ""] {
            let c = connector(
                "EMAIL",
                json!([{ "fieldName": "emailAddresses", "value": value }]),
            );
            assert!(c.recipients().is_none(), "value {value:?}");
        }
    }

    #[test]
    fn slack_channel_gets_one_hash() {
        for value in ["alerts", "#alerts"] {
            let c = connector(
                "SLACK",
                json!([
                    { "fieldName": "integrationId", "value": "i1" },
                    { "fieldName": "channel", "value": value }
                ]),
            );
            assert_eq!(c.recipients().unwrap()["channel"], "#alerts");
        }
    }

    #[test]
    fn teams_needs_team_and_channel() {
        let c = connector(
            "MICROSOFT_TEAMS",
            json!([
                { "fieldName": "teamId", "value": "t1" },
                { "fieldName": "channelId", "value": "19:c1@thread.tacv2" }
            ]),
        );
        let r = c.recipients().unwrap();
        assert_eq!(r["team_id"], "t1");
        assert_eq!(r["channel_id"], "19:c1@thread.tacv2");
        let c = connector(
            "MICROSOFT_TEAMS",
            json!([{ "fieldName": "teamId", "value": "t1" }]),
        );
        assert!(c.recipients().is_none());
    }

    #[test]
    fn templates_and_other_types_have_no_recipients() {
        for value in ["{{ alert.channel }}", "{% if x %}a{% endif %}"] {
            let c = connector("SLACK", json!([{ "fieldName": "channel", "value": value }]));
            assert!(c.recipients().is_none(), "value {value:?}");
        }
        let c = connector(
            "GENERIC_HTTPS",
            json!([{ "fieldName": "url", "value": "https://example.com" }]),
        );
        assert!(c.recipients().is_none());
        let c = connector(
            "CONNECTOR_TYPE_SLACK",
            json!([{ "fieldName": "channel", "value": "ops" }]),
        );
        assert_eq!(c.recipients().unwrap()["channel"], "#ops");
    }

    #[test]
    fn non_string_field_value_still_deserializes() {
        let c = connector(
            "SLACK",
            json!([
                { "fieldName": "replyInThread", "value": true },
                { "fieldName": "channel", "value": "ops" }
            ]),
        );
        assert_eq!(c.recipients().unwrap()["channel"], "#ops");
    }
}
