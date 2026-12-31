use std::collections::HashSet;

use serde::Deserialize;
use serde_json::Value;

use crate::error::Result;

use crate::api_client::CxClient;

// --- Response types ---

/// The Team Groups API documents numeric IDs (e.g. `groupId: 101`) but some responses send
/// them as strings; accept either so deserialization doesn't break on conforming responses.
fn deserialize_opt_id_string<'de, D>(
    deserializer: D,
) -> std::result::Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum IdValue {
        String(String),
        Number(i64),
    }

    Ok(
        Option::<IdValue>::deserialize(deserializer)?.map(|v| match v {
            IdValue::String(s) => s,
            IdValue::Number(n) => n.to_string(),
        }),
    )
}

/// The role a group grants, as the API returns it on every group.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupRole {
    #[serde(default, deserialize_with = "deserialize_opt_id_string")]
    pub role_id: Option<String>,
    pub name: Option<String>,
}

/// The scope a group is limited to; the API returns only its ID.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupScope {
    #[serde(default, deserialize_with = "deserialize_opt_id_string")]
    pub scope_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamGroup {
    #[serde(default, deserialize_with = "deserialize_opt_id_string")]
    pub group_id: Option<String>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub team_id: Option<i64>,
    pub role: Option<GroupRole>,
    pub scope: Option<GroupScope>,
    pub group_type: Option<String>,
    pub group_origin: Option<String>,
    pub external_id: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

impl TeamGroup {
    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or("-")
    }

    pub fn display_description(&self) -> &str {
        self.description.as_deref().unwrap_or("-")
    }

    /// Name of the group's role, or an empty string when it has none.
    pub fn role_name(&self) -> &str {
        self.role
            .as_ref()
            .and_then(|r| r.name.as_deref())
            .unwrap_or("")
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListTeamGroupsResponse {
    #[serde(default)]
    pub groups: Vec<TeamGroup>,
    pub next_page_token: Option<String>,
    pub total_count: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetTeamGroupResponse {
    pub group: Option<TeamGroup>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetTeamGroupByNameResponse {
    pub group: Option<TeamGroup>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTeamGroupResponse {
    pub group: Option<TeamGroup>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTeamGroupResponse {
    pub group: Option<TeamGroup>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteTeamGroupResponse {
    #[serde(default, deserialize_with = "deserialize_opt_id_string")]
    pub group_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetGroupUsersResponse {
    #[serde(default)]
    pub users: Vec<Value>,
    pub next_page_token: Option<String>,
    pub total_count: Option<i64>,
}

// --- API ---

/// Pick the token for the next page, or `None` to stop. Stops on an empty page, a missing
/// or empty token, or a token we already followed (the server ignored `pageToken` or
/// cycles), so paging never loops forever.
fn next_token(
    next: Option<String>,
    page_len: usize,
    seen_tokens: &mut HashSet<String>,
) -> Option<String> {
    match next {
        Some(t) if page_len > 0 && !t.is_empty() && seen_tokens.insert(t.clone()) => Some(t),
        _ => None,
    }
}

/// Query params for one page: `pageToken` to continue, `pageSize` to override the server default.
fn page_params<'p>(
    page_token: Option<&'p str>,
    page_size: &'p Option<String>,
) -> Vec<(&'p str, &'p str)> {
    let mut params = Vec::new();
    if let Some(t) = page_token {
        params.push(("pageToken", t));
    }
    if let Some(s) = page_size {
        params.push(("pageSize", s.as_str()));
    }
    params
}

const TEAM_GROUPS_BASE: &str = "/mgmt/openapi/5/aaa/team-groups/v2";

pub struct TeamGroupsApi<'a> {
    client: &'a CxClient,
}

impl<'a> TeamGroupsApi<'a> {
    pub fn new(client: &'a CxClient) -> Self {
        Self { client }
    }

    /// List one page of team groups.
    pub async fn list_page(
        &self,
        page_token: Option<&str>,
        page_size: Option<u32>,
    ) -> Result<ListTeamGroupsResponse> {
        let page_size = page_size.map(|s| s.to_string());
        self.client
            .get(TEAM_GROUPS_BASE, &page_params(page_token, &page_size))
            .await
    }

    /// List all team groups, following `nextPageToken` across every page.
    /// `page_size` sets the groups per request; `None` uses the server default.
    pub async fn list_all(&self, page_size: Option<u32>) -> Result<Vec<TeamGroup>> {
        let mut groups = Vec::new();
        let mut page_token: Option<String> = None;
        let mut seen_tokens = HashSet::new();
        loop {
            let resp = self.list_page(page_token.as_deref(), page_size).await?;
            let page_len = resp.groups.len();
            groups.extend(resp.groups);
            match next_token(resp.next_page_token, page_len, &mut seen_tokens) {
                Some(next) => page_token = Some(next),
                None => break,
            }
        }
        Ok(groups)
    }

    /// Get a team group by ID.
    pub async fn get_by_id(&self, group_id: &str) -> Result<GetTeamGroupResponse> {
        let path = format!("{TEAM_GROUPS_BASE}/id/{group_id}");
        self.client.get(&path, &[]).await
    }

    /// Get a team group by name.
    pub async fn get_by_name(&self, name: &str) -> Result<GetTeamGroupByNameResponse> {
        let path = format!("{TEAM_GROUPS_BASE}/name/{name}");
        self.client.get(&path, &[]).await
    }

    /// Get users in a team group.
    ///
    /// Management API v5 serves this at `/users/list`. `/users` is the retired v4 route.
    pub async fn get_users_page(
        &self,
        group_id: &str,
        page_token: Option<&str>,
        page_size: Option<u32>,
    ) -> Result<GetGroupUsersResponse> {
        let path = format!("{TEAM_GROUPS_BASE}/{group_id}/users/list");
        let page_size = page_size.map(|s| s.to_string());
        self.client
            .get(&path, &page_params(page_token, &page_size))
            .await
    }

    /// Get all users in a team group, following `nextPageToken` across every page.
    /// `page_size` sets the users per request; `None` uses the server default.
    pub async fn get_all_users(
        &self,
        group_id: &str,
        page_size: Option<u32>,
    ) -> Result<Vec<Value>> {
        let mut users = Vec::new();
        let mut page_token: Option<String> = None;
        let mut seen_tokens = HashSet::new();
        loop {
            let resp = self
                .get_users_page(group_id, page_token.as_deref(), page_size)
                .await?;
            let page_len = resp.users.len();
            users.extend(resp.users);
            match next_token(resp.next_page_token, page_len, &mut seen_tokens) {
                Some(next) => page_token = Some(next),
                None => break,
            }
        }
        Ok(users)
    }

    /// Create a new team group.
    pub async fn create(&self, body: &Value) -> Result<CreateTeamGroupResponse> {
        self.client.post(TEAM_GROUPS_BASE, body).await
    }

    /// Update a team group.
    pub async fn update(&self, group_id: &str, body: &Value) -> Result<UpdateTeamGroupResponse> {
        let path = format!("{TEAM_GROUPS_BASE}/{group_id}");
        self.client.put(&path, body).await
    }

    /// Delete a team group.
    pub async fn delete(&self, group_id: &str) -> Result<DeleteTeamGroupResponse> {
        let path = format!("{TEAM_GROUPS_BASE}/{group_id}");
        self.client.delete(&path).await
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
            "groups": [
                {
                    "groupId": "101",
                    "name": "Engineering",
                    "description": "Eng team",
                    "teamId": 1234,
                    "createdAt": "2024-01-01T00:00:00Z"
                },
                {
                    "groupId": "102",
                    "name": "DevOps"
                }
            ],
            "totalCount": 2
        });

        let resp: ListTeamGroupsResponse = serde_json::from_value(json).unwrap();
        assert_eq!(resp.groups.len(), 2);
        assert_eq!(resp.groups[0].display_name(), "Engineering");
        assert_eq!(resp.groups[0].display_description(), "Eng team");
        assert_eq!(resp.groups[1].display_name(), "DevOps");
        assert_eq!(resp.total_count, Some(2));
    }

    #[test]
    fn deserialize_empty_list() {
        let json = json!({});
        let resp: ListTeamGroupsResponse = serde_json::from_value(json).unwrap();
        assert!(resp.groups.is_empty());
    }

    #[test]
    fn deserialize_get_response() {
        let json = json!({
            "group": {
                "groupId": "101",
                "name": "Engineering",
                "description": "Eng team"
            }
        });
        let resp: GetTeamGroupResponse = serde_json::from_value(json).unwrap();
        assert_eq!(resp.group.unwrap().display_name(), "Engineering");
    }

    #[test]
    fn deserialize_get_by_name_response() {
        let json = json!({
            "group": {
                "groupId": "101",
                "name": "Engineering"
            }
        });
        let resp: GetTeamGroupByNameResponse = serde_json::from_value(json).unwrap();
        assert_eq!(resp.group.unwrap().display_name(), "Engineering");
    }

    #[test]
    fn deserialize_create_response() {
        let json = json!({
            "group": { "groupId": "201", "name": "New Group" }
        });
        let resp: CreateTeamGroupResponse = serde_json::from_value(json).unwrap();
        assert_eq!(resp.group.unwrap().group_id, Some("201".to_string()));
    }

    #[test]
    fn deserialize_update_response() {
        let json = json!({
            "group": { "groupId": "101", "name": "Updated Group" }
        });
        let resp: UpdateTeamGroupResponse = serde_json::from_value(json).unwrap();
        assert_eq!(resp.group.unwrap().display_name(), "Updated Group");
    }

    #[test]
    fn deserialize_delete_response() {
        let json = json!({ "groupId": "101" });
        let resp: DeleteTeamGroupResponse = serde_json::from_value(json).unwrap();
        assert_eq!(resp.group_id, Some("101".to_string()));
    }

    #[test]
    fn deserialize_numeric_group_ids() {
        let json = json!({
            "groups": [
                { "groupId": 101, "name": "Engineering" }
            ]
        });
        let resp: ListTeamGroupsResponse = serde_json::from_value(json).unwrap();
        assert_eq!(resp.groups[0].group_id, Some("101".to_string()));

        let delete_json = json!({ "groupId": 101 });
        let resp: DeleteTeamGroupResponse = serde_json::from_value(delete_json).unwrap();
        assert_eq!(resp.group_id, Some("101".to_string()));
    }

    #[test]
    fn deserialize_group_users_response() {
        let json = json!({
            "users": [
                { "userId": "uid-001", "username": "alice@example.com" }
            ],
            "totalCount": 1
        });
        let resp: GetGroupUsersResponse = serde_json::from_value(json).unwrap();
        assert_eq!(resp.users.len(), 1);
        assert_eq!(resp.total_count, Some(1));
    }

    #[test]
    fn display_missing_fields() {
        let group = TeamGroup {
            group_id: None,
            name: None,
            description: None,
            team_id: None,
            role: None,
            scope: None,
            group_type: None,
            group_origin: None,
            external_id: None,
            created_at: None,
            updated_at: None,
        };
        assert_eq!(group.display_name(), "-");
        assert_eq!(group.display_description(), "-");
        assert_eq!(group.role_name(), "");
    }

    #[test]
    fn deserialize_group_role_and_scope() {
        let json = json!({
            "group": {
                "groupId": 7,
                "name": "Ops",
                "role": { "roleId": 104, "name": "Reader", "description": "d" },
                "scope": { "scopeId": "scope-7" }
            }
        });
        let resp: GetTeamGroupResponse = serde_json::from_value(json).unwrap();
        let group = resp.group.unwrap();
        let role = group.role.as_ref().unwrap();
        assert_eq!(role.role_id.as_deref(), Some("104"));
        assert_eq!(group.role_name(), "Reader");
        assert_eq!(group.scope.unwrap().scope_id.as_deref(), Some("scope-7"));
    }
}
