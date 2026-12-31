use std::collections::HashMap;

use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::api_client::CxClient;
use crate::error::Result;

// ── Base paths ─────────────────────────────────────────────────────────────────

const CHATS_BASE: &str = "/api/v2/olly/v2/chats";
const ARTIFACTS_BASE: &str = "/api/v2/olly/artifacts";
const AUTOMATIONS_BASE: &str = "/api/v2/olly/automations";
const USER_FILES_BASE: &str = "/api/v2/olly/user-files";
const MODEL_ACCESS_BASE: &str = "/api/v2/olly/team-settings/model-access";
const INTERACTION_SOURCE_HEADER: (&str, &str) = ("interaction-source", "cli");

// ── Request types ──────────────────────────────────────────────────────────────

#[derive(Debug, Serialize)]
pub struct InputContentBlock {
    #[serde(rename = "type")]
    pub content_type: String,
    pub text: String,
}

impl InputContentBlock {
    pub fn text(text: &str) -> Self {
        Self {
            content_type: "input_text".to_string(),
            text: text.to_string(),
        }
    }
}

/// The body of the automation `shared` endpoint. The API
/// requires `entity_ids` for `specific_entities` and rejects them otherwise.
fn shared_options_body(shared_type: &str, entity_ids: &[String]) -> Value {
    let mut body = json!({ "shared_type": shared_type });
    if !entity_ids.is_empty() {
        body["shared_entity_ids"] = json!(entity_ids);
    }
    body
}

// ── Response types ─────────────────────────────────────────────────────────────
// Note: The Olly API uses snake_case for JSON fields (not camelCase like other CX APIs)

#[derive(Debug, Deserialize)]
pub struct SharedOptions {
    pub shared_type: Option<String>,
    pub shared_entity_ids: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
pub struct Chat {
    pub id: String,
    #[serde(default)]
    pub title: String,
    pub user_id: Option<String>,
    pub created_at: Option<String>,
    #[serde(rename = "type")]
    pub chat_type: Option<String>,
    pub shared_options: Option<SharedOptions>,
    pub metadata: Option<Value>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TextContentBlock {
    pub text: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FileContentBlock {
    pub file_id: Option<String>,
    pub filename: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentBlock {
    Text(TextContentBlock),
    File(FileContentBlock),
    #[serde(other)]
    Unknown,
}

impl ContentBlock {
    pub fn as_text(&self) -> Option<&str> {
        match self {
            ContentBlock::Text(t) => Some(&t.text),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Message {
    pub id: Option<String>,
    pub role: String,
    #[serde(default)]
    pub content: Vec<ContentBlock>,
}

impl Message {
    pub fn text_content(&self) -> String {
        self.content
            .iter()
            .filter_map(|c| c.as_text())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[derive(Debug, Deserialize)]
pub struct Interaction {
    pub id: String,
    pub chat_id: String,
    pub status: String,
    pub created_at: Option<String>,
    pub interaction_mode: Option<String>,
    pub model_choice: Option<String>,
    #[serde(default)]
    pub data_sources: Vec<Value>,
    pub feedback: Option<String>,
    pub feedback_description: Option<String>,
    #[serde(default)]
    pub responses: Option<Vec<Message>>,
}

impl Interaction {
    pub fn is_completed(&self) -> bool {
        self.status.eq_ignore_ascii_case("completed")
    }

    pub fn is_error(&self) -> bool {
        self.status.eq_ignore_ascii_case("error")
    }

    pub fn is_stopped(&self) -> bool {
        self.status.eq_ignore_ascii_case("stopped")
    }

    pub fn is_timed_out(&self) -> bool {
        self.status.eq_ignore_ascii_case("timed_out")
    }

    pub fn is_terminal(&self) -> bool {
        self.is_completed() || self.is_error() || self.is_stopped() || self.is_timed_out()
    }

    pub fn assistant_text(&self) -> Option<String> {
        self.responses.as_ref().and_then(|msgs| {
            let text: Vec<String> = msgs
                .iter()
                .filter(|m| m.role == "assistant")
                .map(|m| m.text_content())
                .filter(|t| !t.is_empty())
                .collect();
            if text.is_empty() {
                None
            } else {
                Some(text.join("\n\n"))
            }
        })
    }
}

#[derive(Debug, Deserialize)]
pub struct ChatWithMessages {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub messages: Vec<Message>,
    #[serde(default)]
    pub interactions: Vec<Interaction>,
}

#[derive(Debug, Deserialize)]
pub struct Artifact {
    pub id: Option<String>,
    pub download_url: Option<String>,
    pub filename: Option<String>,
    pub content_type: Option<String>,
    pub size: Option<u64>,
}

/// One row of `GET /artifacts/`. The list response carries no download URL or
/// query params; those come from `get_artifact`.
#[derive(Debug, Deserialize)]
pub struct ArtifactListItem {
    pub id: Option<String>,
    pub created_at: Option<String>,
    #[serde(rename = "type")]
    pub artifact_type: Option<String>,
    pub chat_id: Option<String>,
    pub chat_title: Option<String>,
    pub chat_type: Option<String>,
    pub interaction_id: Option<String>,
}

/// Values the server accepts for the `artifact_type` filter.
pub const ARTIFACT_TYPES: [&str; 7] = [
    "coralogix_dataprime",
    "coralogix_metrics",
    "kubernetes_query_results",
    "alert_watch_data",
    "github_file_content",
    "sandbox_generated_file",
    "schema_health_suggestions",
];

/// Filters for `list_artifacts`. `start` and `end` are ISO 8601 timestamps.
#[derive(Debug, Default)]
pub struct ArtifactListFilters {
    pub chat_id: Option<String>,
    pub artifact_type: Option<String>,
    pub start: Option<String>,
    pub end: Option<String>,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

/// An automation, as far as the CLI reads it. Commands print the API's
/// full JSON; this is for the text view.
#[derive(Debug, Clone, Deserialize)]
pub struct Automation {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub prompt: String,
    pub model_choice: Option<String>,
    pub reasoning_effort: Option<String>,
    pub kind: Option<String>,
    pub trigger: TaskTrigger,
    pub last_run_at: Option<String>,
    pub enabled: bool,
    pub notification: Option<TaskNotification>,
    pub metadata: Option<TaskMetadata>,
    pub shared_options: Option<TaskSharedOptions>,
    pub owner: Option<TaskOwner>,
    pub is_owner: Option<bool>,
}

/// When an automation runs. Neither interval makes it a one-off.
#[derive(Debug, Clone, Deserialize)]
pub struct TaskTrigger {
    /// Null on a one-off with no run left.
    pub next_run_at: Option<String>,
    pub interval_seconds: Option<u64>,
    pub interval_months: Option<u32>,
    /// A one-off task's extra run times.
    #[serde(default)]
    pub future_runs: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TaskNotification {
    #[serde(rename = "type")]
    pub notification_type: String,
    pub condition: Option<String>,
    #[serde(default)]
    pub connector_ids: Vec<String>,
    /// `notification_center` or `case`, on `olly_judges` and `on_condition`.
    pub delivery: Option<String>,
    pub case_priority_prompt: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TaskMetadata {
    pub dashboard_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TaskSharedOptions {
    pub shared_type: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TaskOwner {
    pub entity_id: Option<String>,
    pub email: Option<String>,
}

/// One run of an automation.
#[derive(Debug, Clone, Deserialize)]
pub struct AutomationRun {
    pub id: String,
    pub status: String,
    pub chat_id: Option<String>,
    pub interaction_id: Option<String>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub error_reason: Option<String>,
}

/// The attachment limits Olly currently enforces.
#[derive(Debug, Deserialize)]
pub struct UploadOptions {
    pub allowed_content_types: Vec<String>,
    /// Limit for one image or PDF.
    pub max_file_size_bytes: u64,
    /// Limit for one text file, and for all text files of one message together.
    pub max_plaintext_total_size_bytes: u64,
    pub max_files_per_message: usize,
    pub plaintext_content_types: Vec<String>,
}

/// Where to upload one file: a form POST of `fields`, then the file.
#[derive(Debug, Deserialize)]
pub struct PresignedPost {
    pub url: String,
    pub fields: HashMap<String, String>,
}

#[derive(Debug, Deserialize)]
pub struct UploadUrl {
    pub user_file_id: String,
    pub presigned_post: PresignedPost,
}

// ── API client ─────────────────────────────────────────────────────────────────

/// Olly API client.
/// Uses standard Bearer token authentication like other Coralogix APIs.
pub struct OllyApi {
    client: CxClient,
}

impl OllyApi {
    /// Create an Olly API client from the configured shared HTTP client.
    pub fn from_client(client: CxClient) -> Self {
        Self { client }
    }

    // ── Chats ──────────────────────────────────────────────────────────────────

    pub async fn create_chat(&self) -> Result<Chat> {
        self.client
            .post_empty(&format!("{CHATS_BASE}/"), &[("chat_type", "ai_connector")])
            .await
    }

    /// List chats, most recently active first. `metadata` is a JSON object
    /// the API matches by containment before it applies `skip` and `limit`.
    pub async fn list_chats(
        &self,
        limit: u32,
        skip: u32,
        chat_type: Option<&str>,
        metadata: Option<&str>,
    ) -> Result<Vec<Value>> {
        let (limit, skip) = (limit.to_string(), skip.to_string());
        let mut params = vec![("limit", limit.as_str()), ("skip", skip.as_str())];
        if let Some(chat_type) = chat_type {
            params.push(("chat_type", chat_type));
        }
        if let Some(metadata) = metadata {
            params.push(("metadata", metadata));
        }
        self.client.get(&format!("{CHATS_BASE}/"), &params).await
    }

    /// The full chat as the API returns it. Parse it into
    /// [`ChatWithMessages`] to walk the conversation.
    pub async fn get_chat(&self, chat_id: &str) -> Result<Value> {
        let path = format!("{CHATS_BASE}/{chat_id}");
        self.client
            .get(&path, &[("response_format", "content_blocks")])
            .await
    }

    pub async fn rename_chat(&self, chat_id: &str, title: &str) -> Result<()> {
        let path = format!("{CHATS_BASE}/{chat_id}/title");
        let _: Value = self.client.patch(&path, &json!({ "title": title })).await?;
        Ok(())
    }

    /// Delete a chat with its interactions, artifacts and uploaded files.
    /// Only the owner can delete; the API answers 404 for anyone else.
    pub async fn delete_chat(&self, chat_id: &str) -> Result<()> {
        let _: Value = self
            .client
            .delete(&format!("{CHATS_BASE}/{chat_id}"))
            .await?;
        Ok(())
    }

    /// Change who can see a chat. `shared_type` is `private`,
    /// `specific_entities` or `entire_organization`; the API requires
    /// `shared_entity_ids` for `specific_entities` and rejects them otherwise.
    pub async fn share_chat(
        &self,
        chat_id: &str,
        shared_type: &str,
        entity_ids: &[String],
    ) -> Result<()> {
        let path = format!("{CHATS_BASE}/{chat_id}/shared");
        let mut body = json!({ "shared_type": shared_type });
        if !entity_ids.is_empty() {
            body["shared_entity_ids"] = json!(entity_ids);
        }
        let _: Value = self.client.patch(&path, &body).await?;
        Ok(())
    }

    /// Stop an answer that is still running. The API answers 400 when the
    /// interaction has already finished.
    pub async fn stop_interaction(&self, chat_id: &str, interaction_id: &str) -> Result<()> {
        let path = format!("{CHATS_BASE}/{chat_id}/stop");
        self.client
            .post_raw(&path, &json!({ "interaction_id": interaction_id }))
            .await?;
        Ok(())
    }

    /// List the model aliases a chat can run on in this environment.
    pub async fn list_model_aliases(&self) -> Result<Vec<Value>> {
        self.client
            .get(&format!("{CHATS_BASE}/llm-gateway-aliases"), &[])
            .await
    }

    /// Send a message to an Olly chat.
    ///
    /// `agent_to_agent_mode` signals that the caller is an AI agent (not a
    /// human): when `true`, Olly acts as a sub-agent - shorter responses, no
    /// charts/tables, asks clarifying questions instead of guessing, and
    /// relies on the parent agent's broader context. Defaults to `false` in
    /// the CLI since `cx olly ask` is used directly by humans as well as by
    /// agents; LLM/agent callers should pass `--agent-to-agent-mode` to opt in.
    ///
    /// `timeout_seconds`: `Some` waits for the answer up to that long; `None`
    /// returns at once with an `in_progress` interaction.
    ///
    /// `model_choice` and `reasoning_effort`: `None` uses the API's default.
    #[allow(clippy::too_many_arguments)]
    pub async fn send_message(
        &self,
        chat_id: &str,
        content: &str,
        model_choice: Option<&str>,
        reasoning_effort: Option<&str>,
        timeout_seconds: Option<u32>,
        agent_to_agent_mode: bool,
        user_file_ids: &[String],
    ) -> Result<Interaction> {
        let path = format!("{CHATS_BASE}/{chat_id}/interactions/");
        let mut body = json!({
            "content": [InputContentBlock::text(content)],
            "interaction_mode": "skill",
            "should_block": timeout_seconds.is_some(),
            "agent_to_agent_mode": agent_to_agent_mode
        });
        if let Some(model) = model_choice {
            body["model_choice"] = json!(model);
        }
        if let Some(effort) = reasoning_effort {
            body["reasoning_effort"] = json!(effort);
        }
        if let Some(timeout) = timeout_seconds {
            body["timeout_seconds"] = json!(timeout);
        }
        if !user_file_ids.is_empty() {
            body["user_file_ids"] = json!(user_file_ids);
        }
        self.client
            .post_with_headers(&path, None, &body, &[INTERACTION_SOURCE_HEADER])
            .await
    }

    pub async fn get_interaction(
        &self,
        chat_id: &str,
        interaction_id: &str,
    ) -> Result<Interaction> {
        let path = format!("{CHATS_BASE}/{chat_id}/interactions/{interaction_id}");
        self.client.get(&path, &[]).await
    }

    // ── User files ─────────────────────────────────────────────────────────────

    pub async fn upload_options(&self) -> Result<UploadOptions> {
        self.client
            .get(&format!("{USER_FILES_BASE}/upload-options"), &[])
            .await
    }

    /// Register a file with Olly and get the storage URL to upload it to.
    /// The URL expires after 5 minutes.
    pub async fn create_upload_url(
        &self,
        file_name: &str,
        content_type: &str,
    ) -> Result<UploadUrl> {
        self.client
            .post(
                &format!("{USER_FILES_BASE}/upload-url"),
                &json!({ "file_name": file_name, "content_type": content_type }),
            )
            .await
    }

    // ── Artifacts ──────────────────────────────────────────────────────────────

    /// List artifacts, newest first. Only the filters that are set are sent.
    pub async fn list_artifacts(
        &self,
        filters: &ArtifactListFilters,
    ) -> Result<Vec<ArtifactListItem>> {
        let path = format!("{ARTIFACTS_BASE}/");
        let limit = filters.limit.map(|n| n.to_string());
        let offset = filters.offset.map(|n| n.to_string());
        let params: Vec<(&str, &str)> = [
            ("chat_id", filters.chat_id.as_deref()),
            ("artifact_type", filters.artifact_type.as_deref()),
            ("start_time", filters.start.as_deref()),
            ("end_time", filters.end.as_deref()),
            ("limit", limit.as_deref()),
            ("offset", offset.as_deref()),
        ]
        .into_iter()
        .filter_map(|(name, value)| value.map(|v| (name, v)))
        .collect();
        self.client.get(&path, &params).await
    }

    pub async fn get_artifact(&self, artifact_id: &str) -> Result<Artifact> {
        let path = format!("{ARTIFACTS_BASE}/{artifact_id}");
        self.client.get(&path, &[]).await
    }

    /// List the caller's tasks, or with `shared` the tasks other users shared
    /// with them. `dashboard_id` narrows to the tasks that watch one
    /// dashboard; that endpoint takes no `kind`.
    pub async fn list_automations(
        &self,
        kind: Option<&str>,
        shared: bool,
        dashboard_id: Option<&str>,
    ) -> Result<Vec<Value>> {
        let mut params = vec![("scope", if shared { "shared" } else { "owner" })];
        let path = match dashboard_id {
            Some(id) => format!("{AUTOMATIONS_BASE}/for-dashboard/{id}"),
            None => {
                if let Some(kind) = kind {
                    params.push(("kind", kind));
                }
                format!("{AUTOMATIONS_BASE}/")
            }
        };
        self.client.get(&path, &params).await
    }

    /// The task as the API returns it. Parse it into [`Automation`] to read
    /// its fields.
    pub async fn get_automation(&self, task_id: &str) -> Result<Value> {
        self.client
            .get(&format!("{AUTOMATIONS_BASE}/{task_id}"), &[])
            .await
    }

    /// Create a task from the API's create body. 409 means the per-user task
    /// quota is reached; 403 can also mean AI consent is off.
    pub async fn create_automation(&self, body: &Value) -> Result<Value> {
        self.client
            .post(&format!("{AUTOMATIONS_BASE}/"), body)
            .await
    }

    /// Change any of `title`, `prompt`, `model_choice`, `reasoning_effort` and
    /// `notification`. The API requires at least one.
    pub async fn update_automation(&self, task_id: &str, body: &Value) -> Result<Value> {
        self.client
            .patch(&format!("{AUTOMATIONS_BASE}/{task_id}"), body)
            .await
    }

    /// Replace the whole trigger. There is no endpoint for `enabled` alone.
    pub async fn set_automation_trigger(
        &self,
        task_id: &str,
        trigger: &Value,
        enabled: bool,
    ) -> Result<Value> {
        let path = format!("{AUTOMATIONS_BASE}/{task_id}/trigger");
        self.client
            .put(&path, &json!({"trigger": trigger, "enabled": enabled}))
            .await
    }

    /// Change who can see a task, its run history and its run chats.
    /// `shared_type` is `private`, `specific_entities` or `entire_organization`;
    /// the API requires `entity_ids` for `specific_entities` and rejects them
    /// otherwise.
    pub async fn share_automation(
        &self,
        task_id: &str,
        shared_type: &str,
        entity_ids: &[String],
    ) -> Result<Value> {
        let path = format!("{AUTOMATIONS_BASE}/{task_id}/shared");
        self.client
            .patch(&path, &shared_options_body(shared_type, entity_ids))
            .await
    }

    pub async fn delete_automation(&self, task_id: &str) -> Result<()> {
        let _: Value = self
            .client
            .delete(&format!("{AUTOMATIONS_BASE}/{task_id}"))
            .await?;
        Ok(())
    }

    /// Start a run now. The API answers 204 with no body, so the run's chat
    /// is only visible through [`Self::list_automation_runs`].
    pub async fn run_automation(&self, task_id: &str) -> Result<()> {
        let path = format!("{AUTOMATIONS_BASE}/{task_id}/manual-run");
        let _: Value = self.client.post_empty(&path, &[]).await?;
        Ok(())
    }

    /// A task's runs, newest first. The API does not page them.
    pub async fn list_automation_runs(&self, task_id: &str) -> Result<Vec<Value>> {
        let path = format!("{AUTOMATIONS_BASE}/{task_id}/automation-runs");
        self.client.get(&path, &[]).await
    }
}

// ── Rules ──────────────────────────────────────────────────────────────────────

const USER_RULES_BASE: &str = "/api/v2/olly/user-rules";
const TEAM_RULES_BASE: &str = "/api/v2/olly/team-rules";

/// Whose rules or skills a command acts on. Personal ones apply to the
/// caller's own chats; team ones apply to everyone on the team.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Personal,
    Team,
}

impl Scope {
    pub fn from_team_flag(team: bool) -> Self {
        if team {
            Self::Team
        } else {
            Self::Personal
        }
    }

    /// The word used for this scope in messages: `personal` or `team`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Personal => "personal",
            Self::Team => "team",
        }
    }

    fn rules_base(self) -> &'static str {
        match self {
            Self::Personal => USER_RULES_BASE,
            Self::Team => TEAM_RULES_BASE,
        }
    }

    fn skills_base(self) -> &'static str {
        match self {
            Self::Personal => "/api/v2/olly/skills/personal",
            Self::Team => "/api/v2/olly/skills/team",
        }
    }
}

/// Rules are returned as the API sends them: `{id, rule, enabled, created_at}`.
impl OllyApi {
    /// Team rules that are disabled are listed only for callers with
    /// `olly-team-rules:Manage`.
    pub async fn list_rules(&self, scope: Scope) -> Result<Vec<Value>> {
        self.client
            .get(&format!("{}/", scope.rules_base()), &[])
            .await
    }

    pub async fn get_rule(&self, scope: Scope, rule_id: &str) -> Result<Value> {
        let path = format!("{}/{rule_id}", scope.rules_base());
        self.client.get(&path, &[]).await
    }

    /// The API checks the text for prompt injection and foul language and
    /// answers 422 with its reason when the check fails.
    pub async fn create_rule(&self, scope: Scope, rule: &str) -> Result<Value> {
        self.client
            .post(
                &format!("{}/", scope.rules_base()),
                &json!({ "rule": rule }),
            )
            .await
    }

    /// Change the text, the enabled state, or both. The API rejects a body
    /// with neither.
    pub async fn update_rule(
        &self,
        scope: Scope,
        rule_id: &str,
        rule: Option<&str>,
        enabled: Option<bool>,
    ) -> Result<Value> {
        let path = format!("{}/{rule_id}", scope.rules_base());
        self.client
            .put(&path, &rule_update_body(rule, enabled))
            .await
    }

    pub async fn delete_rule(&self, scope: Scope, rule_id: &str) -> Result<()> {
        let path = format!("{}/{rule_id}", scope.rules_base());
        let _: Value = self.client.delete(&path).await?;
        Ok(())
    }
}

/// Only the fields that were given, so an enable or disable never resends
/// (and never re-validates) the rule text.
fn rule_update_body(rule: Option<&str>, enabled: Option<bool>) -> Value {
    let mut body = json!({});
    if let Some(rule) = rule {
        body["rule"] = json!(rule);
    }
    if let Some(enabled) = enabled {
        body["enabled"] = json!(enabled);
    }
    body
}

// ── Model restrictions ─────────────────────────────────────────────────────────

/// Whose model access rules: the team's users or its user groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessScope {
    Users,
    Groups,
}

impl AccessScope {
    /// The name in the URL path and in the output.
    pub fn path(self) -> &'static str {
        match self {
            Self::Users => "users",
            Self::Groups => "groups",
        }
    }
}

/// The tiers a rule can block. `rapid` can't be blocked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum BlockableTier {
    Deep,
    Balanced,
}

/// The one user or group a rule belongs to. Typed IDs keep any other text out
/// of the URL path, where it could reach another resource.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessSubject {
    User(Uuid),
    Group(u64),
}

impl AccessSubject {
    pub fn scope(&self) -> AccessScope {
        match self {
            Self::User(_) => AccessScope::Users,
            Self::Group(_) => AccessScope::Groups,
        }
    }

    /// The ID as the API returns it: a string for users, a number for groups.
    pub fn id(&self) -> Value {
        match self {
            Self::User(id) => json!(id.to_string()),
            Self::Group(id) => json!(id),
        }
    }

    fn path(&self) -> String {
        let scope = self.scope().path();
        match self {
            Self::User(id) => format!("{MODEL_ACCESS_BASE}/{scope}/{id}"),
            Self::Group(id) => format!("{MODEL_ACCESS_BASE}/{scope}/{id}"),
        }
    }
}

impl std::fmt::Display for AccessSubject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::User(id) => write!(f, "user {id}"),
            Self::Group(id) => write!(f, "group {id}"),
        }
    }
}

/// A rule is `{blocked_tiers}`. The API checks `team-ai-settings:Manage`.
impl OllyApi {
    /// Every user or group of the team, with `rule: null` for those without one.
    pub async fn list_model_access(&self, scope: AccessScope) -> Result<Vec<Value>> {
        let path = format!("{MODEL_ACCESS_BASE}/{}", scope.path());
        self.client.get(&path, &[]).await
    }

    /// Replace the rule. Returns the saved rule.
    pub async fn set_model_access(
        &self,
        subject: &AccessSubject,
        blocked_tiers: &[BlockableTier],
    ) -> Result<Value> {
        self.client
            .put(&subject.path(), &json!({ "blocked_tiers": blocked_tiers }))
            .await
    }

    /// Succeeds also when there is no rule, or no such user or group.
    pub async fn delete_model_access(&self, subject: &AccessSubject) -> Result<()> {
        let _: Value = self.client.delete(&subject.path()).await?;
        Ok(())
    }
}

// ── Skills ─────────────────────────────────────────────────────────────────────

/// The fields of a skill a write can set. `None` leaves a field out of the
/// request body.
#[derive(Debug, Default, Serialize)]
pub struct SkillFields<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manual: Option<bool>,
}

/// Skills are returned as the API sends them: `{id, name, description,
/// content, enabled, created_at, scope, manual}`. Team skills add
/// `updated_at`, `updated_by_display_name` and `extension_id`.
impl OllyApi {
    /// The list carries every skill's full content.
    pub async fn list_skills(&self, scope: Scope) -> Result<Vec<Value>> {
        self.client.get(scope.skills_base(), &[]).await
    }

    pub async fn get_skill(&self, scope: Scope, skill_id: &str) -> Result<Value> {
        let path = format!("{}/{skill_id}", scope.skills_base());
        self.client.get(&path, &[]).await
    }

    /// The API checks the content for prompt injection and foul language and
    /// answers 422 with its reason when the check fails. 409 means the name
    /// is taken or the quota of skills is reached.
    pub async fn create_skill(&self, scope: Scope, fields: &SkillFields<'_>) -> Result<Value> {
        self.client
            .post(scope.skills_base(), &serde_json::to_value(fields)?)
            .await
    }

    /// Change any of the fields. The API rejects a body with none.
    pub async fn update_skill(
        &self,
        scope: Scope,
        skill_id: &str,
        fields: &SkillFields<'_>,
    ) -> Result<Value> {
        let path = format!("{}/{skill_id}", scope.skills_base());
        self.client.put(&path, &serde_json::to_value(fields)?).await
    }

    pub async fn delete_skill(&self, scope: Scope, skill_id: &str) -> Result<()> {
        let path = format!("{}/{skill_id}", scope.skills_base());
        let _: Value = self.client.delete(&path).await?;
        Ok(())
    }
}

#[cfg(test)]
mod model_access_tests {
    use super::*;

    #[test]
    fn model_access_paths_name_the_scope_and_id() {
        assert_eq!(
            AccessSubject::User(Uuid::from_u128(1)).path(),
            "/api/v2/olly/team-settings/model-access/users/00000000-0000-0000-0000-000000000001"
        );
        assert_eq!(
            AccessSubject::Group(8).path(),
            "/api/v2/olly/team-settings/model-access/groups/8"
        );
    }
}

#[cfg(test)]
mod skills_tests {
    use super::*;

    #[test]
    fn skills_paths_follow_the_scope() {
        assert_eq!(
            Scope::Personal.skills_base(),
            "/api/v2/olly/skills/personal"
        );
        assert_eq!(Scope::Team.skills_base(), "/api/v2/olly/skills/team");
    }

    #[test]
    fn a_write_body_carries_only_the_given_fields() {
        let enable = SkillFields {
            enabled: Some(true),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_value(&enable).unwrap(),
            json!({"enabled": true})
        );
        let create = SkillFields {
            name: Some("Runbook"),
            description: Some("d"),
            content: Some("c"),
            manual: Some(true),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_value(&create).unwrap(),
            json!({"name": "Runbook", "description": "d", "content": "c", "manual": true})
        );
    }

    #[test]
    fn personal_and_team_skill_rows_deserialize() {
        let rows: Vec<Value> = serde_json::from_str(
            r#"[
              {"id":"11111111-1111-4111-8111-111111111111","name":"Runbook",
               "description":"d","content":"c","enabled":true,
               "created_at":"2026-11-24T11:54:16.594717Z","scope":"personal","manual":false},
              {"id":"22222222-2222-4222-8222-222222222222","name":"okta/reset",
               "description":"d","content":"c","enabled":false,
               "created_at":"2026-11-24T11:54:16.594717Z","scope":"team","manual":true,
               "updated_at":"2026-11-25T08:00:00Z","updated_by_display_name":null,
               "extension_id":"Okta"}
            ]"#,
        )
        .unwrap();
        assert_eq!(rows[0]["scope"], "personal");
        assert_eq!(rows[1]["extension_id"], "Okta");
    }
}

#[cfg(test)]
mod rules_tests {
    use super::*;

    #[test]
    fn scope_follows_the_team_flag() {
        assert_eq!(Scope::from_team_flag(false), Scope::Personal);
        assert_eq!(Scope::from_team_flag(true), Scope::Team);
        assert_eq!(Scope::Personal.rules_base(), "/api/v2/olly/user-rules");
        assert_eq!(Scope::Team.rules_base(), "/api/v2/olly/team-rules");
    }

    #[test]
    fn update_body_holds_only_the_given_fields() {
        assert_eq!(
            rule_update_body(Some("Answer in English"), None),
            json!({"rule": "Answer in English"})
        );
        assert_eq!(
            rule_update_body(None, Some(false)),
            json!({"enabled": false})
        );
        assert_eq!(
            rule_update_body(Some("x"), Some(true)),
            json!({"rule": "x", "enabled": true})
        );
    }
}

// ── Tests ──────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn automation_json() -> Value {
        json!({
            "id": "task-1",
            "team_id": "42",
            "title": "Daily errors",
            "prompt": "Summarize new errors",
            "model_choice": "gpt-5.2",
            "reasoning_effort": "medium",
            "trigger": {
                "type": "scheduled",
                "next_run_at": "2026-11-26T09:00:00Z",
                "interval_seconds": 86400,
                "interval_months": null,
                "future_runs": [],
                "schedule_type": "recurring"
            },
            "last_run_at": "2026-11-25T09:00:03Z",
            "enabled": true,
            "notification": {
                "type": "on_condition",
                "condition": "error rate above 5%",
                "connector_ids": ["conn-1"],
                "delivery": "notification_center",
                "case_priority_prompt": null
            },
            "kind": "watch_dashboard",
            "metadata": {
                "dashboard_url": "https://team.app.coralogix.com/#/dashboards/abc",
                "dashboard_id": "abc"
            },
            "shared_options": {"shared_type": "entire_organization", "shared_entity_ids": null},
            "owner": {"entity_id": "user-1", "email": "owner@example.com"},
            "is_owner": true,
            "created_at": "2026-11-19T08:00:00Z",
            "updated_at": "2026-11-19T08:00:00Z"
        })
    }

    #[test]
    fn deserialize_automation() {
        let task: Automation = serde_json::from_value(automation_json()).unwrap();
        assert_eq!(task.id, "task-1");
        assert_eq!(task.trigger.interval_seconds, Some(86400));
        assert_eq!(task.trigger.interval_months, None);
        assert_eq!(task.kind.as_deref(), Some("watch_dashboard"));
        let notification = task.notification.as_ref().unwrap();
        assert_eq!(notification.notification_type, "on_condition");
        assert_eq!(notification.connector_ids, ["conn-1"]);
        assert_eq!(
            notification.delivery.as_deref(),
            Some("notification_center")
        );
        assert_eq!(notification.case_priority_prompt, None);
        assert_eq!(
            task.owner.as_ref().unwrap().email.as_deref(),
            Some("owner@example.com")
        );
        assert_eq!(
            task.shared_options.as_ref().unwrap().shared_type.as_deref(),
            Some("entire_organization")
        );
    }

    #[test]
    fn deserialize_case_delivery_notification() {
        let notification: TaskNotification = serde_json::from_value(json!({
            "connector_ids": [],
            "delivery": "case",
            "case_priority_prompt": "P1 if checkout is down, otherwise P4",
            "type": "olly_judges"
        }))
        .unwrap();
        assert!(notification.connector_ids.is_empty());
        assert_eq!(notification.delivery.as_deref(), Some("case"));
        assert_eq!(
            notification.case_priority_prompt.as_deref(),
            Some("P1 if checkout is down, otherwise P4")
        );
    }

    #[test]
    fn deserialize_one_off_automation_with_nulls() {
        let task: Automation = serde_json::from_value(json!({
            "id": "task-2",
            "title": "Once",
            "prompt": "Check the deploy",
            "trigger": {
                "type": "scheduled",
                "next_run_at": null,
                "interval_seconds": null,
                "interval_months": null
            },
            "last_run_at": null,
            "enabled": false,
            "notification": null,
            "metadata": null
        }))
        .unwrap();
        assert!(!task.enabled);
        assert!(task.notification.is_none());
        assert!(task.trigger.next_run_at.is_none());
    }

    #[test]
    fn deserialize_automation_run() {
        let failed: AutomationRun = serde_json::from_value(json!({
            "id": "run-1",
            "automation_id": "task-1",
            "team_id": "42",
            "status": "failed",
            "chat_id": null,
            "interaction_id": null,
            "started_at": "2026-11-25T09:00:00Z",
            "finished_at": null,
            "error_reason": "quota_exceeded",
            "notification": null,
            "notification_verdict": null,
            "notification_message": null
        }))
        .unwrap();
        assert_eq!(failed.status, "failed");
        assert_eq!(failed.error_reason.as_deref(), Some("quota_exceeded"));
        assert!(failed.chat_id.is_none());

        let succeeded: AutomationRun = serde_json::from_value(json!({
            "id": "run-2",
            "status": "succeeded",
            "chat_id": "chat-9",
            "interaction_id": "int-9",
            "started_at": "2026-11-25T09:00:00Z",
            "finished_at": "2026-11-25T09:02:10Z",
            "notification_verdict": {"kind": "issue", "reason": "Error rate is 7%."}
        }))
        .unwrap();
        assert_eq!(succeeded.chat_id.as_deref(), Some("chat-9"));
        assert_eq!(succeeded.interaction_id.as_deref(), Some("int-9"));
    }

    #[test]
    fn shared_options_body_sends_entity_ids_only_when_given() {
        assert_eq!(
            shared_options_body("private", &[]),
            json!({"shared_type": "private"})
        );
        assert_eq!(
            shared_options_body("specific_entities", &["a".to_string()]),
            json!({"shared_type": "specific_entities", "shared_entity_ids": ["a"]})
        );
    }

    #[test]
    fn deserialize_chat_response() {
        let json = json!({
            "id": "chat-uuid-123",
            "title": "",
            "user_id": "user-456",
            "created_at": "2024-01-01T00:00:00Z",
            "shared_options": {
                "shared_type": "private",
                "shared_entity_ids": null
            },
            "type": "cli",
            "metadata": null
        });
        let chat: Chat = serde_json::from_value(json).unwrap();
        assert_eq!(chat.id, "chat-uuid-123");
        assert_eq!(chat.title, "");
        assert_eq!(chat.user_id.as_deref(), Some("user-456"));
        assert_eq!(chat.chat_type.as_deref(), Some("cli"));
    }

    #[test]
    fn deserialize_upload_options() {
        let options: UploadOptions = serde_json::from_value(json!({
            "allowed_content_types": ["image/png", "text/csv"],
            "max_file_size_bytes": 2097152,
            "max_plaintext_total_size_bytes": 204800,
            "max_files_per_message": 5,
            "plaintext_content_types": ["text/csv"]
        }))
        .unwrap();
        assert_eq!(options.max_file_size_bytes, 2097152);
        assert_eq!(options.max_plaintext_total_size_bytes, 204800);
        assert_eq!(options.max_files_per_message, 5);
        assert_eq!(options.plaintext_content_types, ["text/csv"]);
    }

    #[test]
    fn deserialize_upload_url() {
        let upload: UploadUrl = serde_json::from_value(json!({
            "user_file_id": "33333333-3333-4333-8333-333333333333",
            "presigned_post": {
                "url": "https://storage.example/bucket",
                "fields": {"key": "team/file", "policy": "abc"}
            }
        }))
        .unwrap();
        assert_eq!(upload.user_file_id, "33333333-3333-4333-8333-333333333333");
        assert_eq!(upload.presigned_post.url, "https://storage.example/bucket");
        assert_eq!(upload.presigned_post.fields["key"], "team/file");
    }

    #[test]
    fn deserialize_chat_minimal() {
        let json = json!({
            "id": "chat-123"
        });
        let chat: Chat = serde_json::from_value(json).unwrap();
        assert_eq!(chat.id, "chat-123");
        assert_eq!(chat.title, "");
    }

    #[test]
    fn deserialize_interaction_in_progress() {
        let json = json!({
            "id": "interaction-123",
            "chat_id": "chat-456",
            "created_at": "2024-01-01T00:00:00Z",
            "status": "IN_PROGRESS",
            "interaction_mode": "AGENTIC",
            "model_choice": "DEFAULT",
            "data_sources": [],
            "feedback": null,
            "feedback_description": null,
            "responses": null
        });
        let interaction: Interaction = serde_json::from_value(json).unwrap();
        assert_eq!(interaction.id, "interaction-123");
        assert_eq!(interaction.chat_id, "chat-456");
        assert_eq!(interaction.status, "IN_PROGRESS");
        assert!(!interaction.is_terminal());
        assert!(interaction.responses.is_none());
    }

    #[test]
    fn deserialize_interaction_completed() {
        let json = json!({
            "id": "interaction-123",
            "chat_id": "chat-456",
            "status": "COMPLETED",
            "responses": [
                {
                    "id": "msg-789",
                    "role": "assistant",
                    "content": [{"type": "text", "text": "Here are the alerts..."}]
                }
            ]
        });
        let interaction: Interaction = serde_json::from_value(json).unwrap();
        assert!(interaction.is_completed());
        assert!(interaction.is_terminal());
        assert_eq!(
            interaction.assistant_text().as_deref(),
            Some("Here are the alerts...")
        );
    }

    #[test]
    fn deserialize_interaction_error() {
        let json = json!({
            "id": "interaction-123",
            "chat_id": "chat-456",
            "status": "error",
            "responses": null
        });
        let interaction: Interaction = serde_json::from_value(json).unwrap();
        assert!(interaction.is_error());
        assert!(interaction.is_terminal());
    }

    #[test]
    fn deserialize_interaction_stopped() {
        let json = json!({
            "id": "interaction-123",
            "chat_id": "chat-456",
            "status": "stopped",
            "responses": null
        });
        let interaction: Interaction = serde_json::from_value(json).unwrap();
        assert!(interaction.is_stopped());
        assert!(interaction.is_terminal());
    }

    #[test]
    fn deserialize_interaction_timed_out_keeps_partial_answer() {
        let json = json!({
            "id": "interaction-123",
            "chat_id": "chat-456",
            "status": "timed_out",
            "responses": [
                {
                    "id": "msg-789",
                    "role": "assistant",
                    "content": [{"type": "text", "text": "So far I found..."}]
                }
            ]
        });
        let interaction: Interaction = serde_json::from_value(json).unwrap();
        assert!(interaction.is_timed_out());
        assert!(interaction.is_terminal());
        assert_eq!(
            interaction.assistant_text().as_deref(),
            Some("So far I found...")
        );
    }

    #[test]
    fn deserialize_message_with_text() {
        let json = json!({
            "id": "msg-123",
            "role": "assistant",
            "content": [
                {"type": "text", "text": "Hello!"},
                {"type": "text", "text": "How can I help?"}
            ]
        });
        let msg: Message = serde_json::from_value(json).unwrap();
        assert_eq!(msg.role, "assistant");
        assert_eq!(msg.text_content(), "Hello!\nHow can I help?");
    }

    #[test]
    fn deserialize_message_with_file() {
        let json = json!({
            "id": "msg-123",
            "role": "assistant",
            "content": [
                {"type": "text", "text": "Here's the chart:"},
                {"type": "file", "file_id": "file-456", "filename": "chart.png"}
            ]
        });
        let msg: Message = serde_json::from_value(json).unwrap();
        assert_eq!(msg.content.len(), 2);
        match &msg.content[1] {
            ContentBlock::File(f) => {
                assert_eq!(f.file_id.as_deref(), Some("file-456"));
                assert_eq!(f.filename.as_deref(), Some("chart.png"));
            }
            _ => panic!("Expected file content block"),
        }
    }

    #[test]
    fn deserialize_message_with_unknown_type() {
        let json = json!({
            "id": "msg-123",
            "role": "assistant",
            "content": [
                {"type": "text", "text": "Hello"},
                {"type": "some_new_type", "data": "whatever"}
            ]
        });
        let msg: Message = serde_json::from_value(json).unwrap();
        assert_eq!(msg.content.len(), 2);
        assert!(matches!(msg.content[1], ContentBlock::Unknown));
    }

    #[test]
    fn deserialize_chat_with_messages() {
        let json = json!({
            "id": "chat-123",
            "title": "My Chat",
            "messages": [
                {
                    "id": "msg-1",
                    "role": "user",
                    "content": [{"type": "text", "text": "Hello"}]
                },
                {
                    "id": "msg-2",
                    "role": "assistant",
                    "content": [{"type": "text", "text": "Hi there!"}]
                }
            ],
            "interactions": []
        });
        let chat: ChatWithMessages = serde_json::from_value(json).unwrap();
        assert_eq!(chat.id, "chat-123");
        assert_eq!(chat.title, "My Chat");
        assert_eq!(chat.messages.len(), 2);
    }

    #[test]
    fn deserialize_chat_get_response_as_returned_by_the_api() {
        let json = json!({
            "title": "Reply with 'OK'",
            "id": "chat-123",
            "entity_id": "user-1",
            "created_at": "2026-11-24T11:54:16.594717Z",
            "shared_options": {"shared_type": "private", "shared_entity_ids": null},
            "task_shared_options": null,
            "type": "ai_connector",
            "metadata": null,
            "execution_runtime": "default",
            "messages": [
                {"id": "m1", "role": "user", "content": [{"type": "text", "text": "Reply OK"}]},
                {"id": "m2", "role": "assistant", "content": [{"type": "text", "text": "OK"}]}
            ],
            "interactions": [{"id": "i1", "chat_id": "chat-123", "status": "COMPLETED"}]
        });
        let chat: ChatWithMessages = serde_json::from_value(json).unwrap();
        assert_eq!(chat.messages[0].role, "user");
        assert_eq!(chat.messages[1].text_content(), "OK");
        assert!(chat.interactions[0].is_completed());
    }

    #[test]
    fn deserialize_artifact() {
        let json = json!({
            "id": "artifact-123",
            "download_url": "https://storage.example.com/artifact-123?token=xyz",
            "filename": "chart.png",
            "content_type": "image/png",
            "size": 12345
        });
        let artifact: Artifact = serde_json::from_value(json).unwrap();
        assert_eq!(artifact.id.as_deref(), Some("artifact-123"));
        assert!(artifact.download_url.is_some());
        assert_eq!(artifact.filename.as_deref(), Some("chart.png"));
    }

    #[test]
    fn deserialize_artifact_minimal() {
        let json = json!({});
        let artifact: Artifact = serde_json::from_value(json).unwrap();
        assert!(artifact.id.is_none());
        assert!(artifact.download_url.is_none());
    }

    #[test]
    fn deserialize_artifact_list_item() {
        let json = json!({
            "id": "artifact-123",
            "created_at": "2026-01-02T03:04:05.000000Z",
            "is_user_managed": false,
            "chat_id": "chat-123",
            "type": "coralogix_metrics",
            "interaction_id": "interaction-123",
            "data_source_id": null,
            "chat_title": "Checkout latency",
            "chat_type": "api"
        });
        let item: ArtifactListItem = serde_json::from_value(json).unwrap();
        assert_eq!(item.id.as_deref(), Some("artifact-123"));
        assert_eq!(item.artifact_type.as_deref(), Some("coralogix_metrics"));
        assert_eq!(item.chat_id.as_deref(), Some("chat-123"));
        assert_eq!(item.chat_title.as_deref(), Some("Checkout latency"));
        assert_eq!(item.chat_type.as_deref(), Some("api"));
        assert_eq!(item.interaction_id.as_deref(), Some("interaction-123"));
        assert_eq!(
            item.created_at.as_deref(),
            Some("2026-01-02T03:04:05.000000Z")
        );
    }

    #[test]
    fn deserialize_artifact_list_item_minimal() {
        let item: ArtifactListItem = serde_json::from_value(json!({})).unwrap();
        assert!(item.id.is_none());
        assert!(item.artifact_type.is_none());
        assert!(item.chat_title.is_none());
    }

    #[test]
    fn input_content_block_serializes_correctly() {
        let block = InputContentBlock::text("Hello world");
        let json = serde_json::to_value(&block).unwrap();
        assert_eq!(json["type"], "input_text");
        assert_eq!(json["text"], "Hello world");
    }
}
