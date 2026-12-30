use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{anyhow, bail, Context, Result};
use colored::Colorize;
use serde_json::{json, Value};
use toon_format::encode_default as toon_encode;

pub mod api;
mod artifact;
mod chats;
mod files;
mod rules;
mod skills;

pub use chats::{
    run_chats_delete, run_chats_get, run_chats_list, run_chats_rename, run_chats_share,
    run_chats_stop, run_models, share_audience,
};

pub use rules::{
    read_rule_text, run_rules_create, run_rules_delete, run_rules_get, run_rules_list,
    run_rules_update,
};

pub use skills::{
    run_skills_create, run_skills_delete, run_skills_get, run_skills_list, run_skills_update,
    skill_input,
};

use api::{ArtifactListFilters, OllyApi, Scope};
use artifact::{decompress_gzip, download_content, file_extension};

mod automations;

pub use automations::{
    parse_every, parse_id, parse_start_at, run_tasks_create, run_tasks_delete, run_tasks_get,
    run_tasks_list, run_tasks_run, run_tasks_runs, run_tasks_set_enabled, run_tasks_set_schedule,
    run_tasks_share, run_tasks_update, ScheduleFlags, TaskContentFlags,
};

use crate::config::{AuthKind, OutputFormat};
use crate::error::CxError;
use crate::execution::ExecutionTarget;
use crate::render;
use crate::spill::{self, maybe_spill, SpillOutcome};

// ── Helpers shared by the subcommand modules ───────────────────────────────────

/// Longest free text shown in a `list` table cell. JSON output is never cut.
const TABLE_TEXT_CHARS: usize = 80;

/// Chats, rules and skills belong to one user or team, so `cx olly` takes one
/// profile.
fn single_api(targets: &[Arc<ExecutionTarget>]) -> Result<OllyApi> {
    if targets.len() > 1 {
        bail!("cx olly does not support multi-profile. Use a single profile with -p <profile>.");
    }
    Ok(OllyApi::from_client(targets[0].client.clone()))
}

fn str_field<'a>(row: &'a Value, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or("-")
}

fn enabled(row: &Value) -> String {
    render::bool_display(row.get("enabled").and_then(Value::as_bool))
}

/// One line, at most [`TABLE_TEXT_CHARS`] characters.
fn one_line_cut(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= TABLE_TEXT_CHARS {
        return line;
    }
    let cut: String = line.chars().take(TABLE_TEXT_CHARS - 1).collect();
    format!("{cut}…")
}

/// Personal rules and skills belong to a user, so the API refuses a team API
/// key with "A user identity is required. Team API keys are not supported for
/// this endpoint." Add the way out to that answer, and leave other 403s alone.
/// `noun` is the plural: `rules` or `skills`.
fn explain_personal_key(scope: Scope, noun: &str, err: CxError) -> CxError {
    match (scope, err) {
        (Scope::Personal, CxError::Permission(detail))
            if detail.contains("user identity is required") || detail.contains("Team API keys") =>
        {
            CxError::Permission(format!(
                "{detail}\nPersonal {noun} need a personal API key or a logged-in profile. \
                 A team API key cannot use them; pass --team to work with team {noun}."
            ))
        }
        (_, err) => err,
    }
}

// ── Subcommand runners ─────────────────────────────────────────────────────────

/// Send a message to the AI assistant.
///
/// Creates a new chat if `chat_id` is None, otherwise continues an existing chat.
/// `timeout` is how long to wait for the answer; `None` returns at once with
/// the IDs to pass to `cx olly interactions get`. `profile` is the profile the
/// user selected, if any; the no-wait hint repeats it. `files` are uploaded
/// and attached to the message.
#[allow(clippy::too_many_arguments)]
pub async fn run_ask(
    targets: &[Arc<ExecutionTarget>],
    message: &str,
    files: &[PathBuf],
    chat_id: Option<&str>,
    model: Option<&str>,
    reasoning_effort: Option<&str>,
    timeout: Option<u32>,
    agent_to_agent_mode: bool,
    profile: Option<&str>,
    output: OutputFormat,
) -> Result<()> {
    // Olly is single-profile only - chats belong to a specific user/team
    if targets.len() > 1 {
        bail!("cx olly does not support multi-profile. Use a single profile with -p <profile>.");
    }

    let target = &targets[0];
    let api = OllyApi::from_client(target.client.clone());

    // Before the chat is created, so that a bad file leaves no empty chat.
    let user_file_ids = upload_files(&api, target.cfg.auth_kind, files).await?;

    // Create a new chat if no chat_id provided
    let is_new_chat = chat_id.is_none();
    let chat_id = match chat_id {
        Some(id) => id.to_string(),
        None => {
            eprintln!("{}", "Creating new chat...".dimmed());
            let chat = api.create_chat().await?;
            chat.id
        }
    };

    // The chat belongs to one team, so hints repeat the profile the user chose.
    let profile = profile.map(|p| format!(" -p {p}")).unwrap_or_default();

    eprintln!("{}", "Sending message...".dimmed());
    let interaction = api
        .send_message(
            &chat_id,
            message,
            model,
            reasoning_effort,
            timeout,
            agent_to_agent_mode,
            &user_file_ids,
        )
        .await
        .map_err(|e| {
            if !is_new_chat {
                e.into()
            } else if is_rejected(&e) {
                // Otherwise each retry leaves another empty chat behind.
                anyhow!("{e}\nIf you retry, reuse the new chat: --chat-id {chat_id}")
            } else {
                anyhow!(
                    "{e}\nOlly may still be working on it. Check before you retry: \
                     cx olly chats get {chat_id}{profile}"
                )
            }
        })?;

    // Olly is single-profile only, so unlike other command groups this uses
    // the resolved target directly rather than looking one up by profile name.
    target
        .emit_console_link(|base| crate::console_url::olly_chat_url(base, &chat_id))
        .await;

    // Render based on output format
    match output {
        OutputFormat::Json => {
            let response = interaction_to_json(&interaction, &chat_id);
            render::render_json(&[response])?;
        }
        OutputFormat::Toon => {
            let response = interaction_to_json(&interaction, &chat_id);
            let toon = toon_encode(&[response])
                .map_err(|e| anyhow::anyhow!("TOON encoding failed: {e}"))?;
            println!("{toon}");
        }
        // Still running: with `--no-wait`, or when a blocking ask came back
        // before Olly finished. Asking again would start a second
        // investigation, so point at `interactions get` instead.
        OutputFormat::Text if !interaction.is_terminal() => {
            render_interaction_header(&chat_id, &interaction);
            println!();
            println!("{}", "Check on it with:".dimmed());
            println!(
                "  cx olly interactions get {chat_id} {}{profile}",
                interaction.id
            );
        }
        OutputFormat::Text => {
            render_ask_text(&chat_id, &interaction)?;
        }
    }

    Ok(())
}

/// Whether the API definitely refused the message, so Olly is not working on it.
fn is_rejected(error: &CxError) -> bool {
    match error {
        CxError::Auth(_) | CxError::Permission(_) => true,
        CxError::Api { status, .. } => (400..500).contains(status) && *status != 408,
        _ => false,
    }
}

/// Check the files and upload them. Returns the IDs to attach to the message.
async fn upload_files(
    api: &OllyApi,
    auth_kind: AuthKind,
    paths: &[PathBuf],
) -> Result<Vec<String>> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }

    let attachments = files::resolve_attachments(paths)?;
    let options = api
        .upload_options()
        .await
        .map_err(|e| attachments_refused(e, auth_kind))?;
    files::check_limits(&attachments, &options)?;

    let mut user_file_ids = Vec::with_capacity(attachments.len());
    for file in &attachments {
        eprintln!("{}", format!("Uploading {}...", file.file_name).dimmed());
        let failed = || format!("Failed to upload {}", file.path.display());
        // Read first, so a file that vanished is not registered with Olly.
        let bytes = tokio::fs::read(&file.path).await.with_context(failed)?;
        let upload = api
            .create_upload_url(&file.file_name, file.content_type)
            .await
            .map_err(|e| attachments_refused(e, auth_kind))
            .with_context(failed)?;
        files::upload_to_storage(&upload.presigned_post, file, bytes)
            .await
            .with_context(failed)?;
        user_file_ids.push(upload.user_file_id);
    }
    Ok(user_file_ids)
}

/// Olly's file endpoints reject API keys in regions that do not have the
/// change that accepts them yet. Say so, because the plain 401/403 text
/// points at the key's permissions.
fn attachments_refused(error: CxError, auth_kind: AuthKind) -> anyhow::Error {
    let refused = matches!(error, CxError::Auth(_) | CxError::Permission(_));
    if refused && auth_kind == AuthKind::ApiKey {
        anyhow::Error::new(error).context(
            "Olly refused this API key for file attachments. If the key has the \
             `olly:SendMessage` permission, this region does not accept API keys for \
             attachments yet: use a logged-in profile (`cx profiles add --oauth`).",
        )
    } else {
        error.into()
    }
}

/// Show the status of an interaction and, once Olly has produced one, the answer.
pub async fn run_interactions_get(
    targets: &[Arc<ExecutionTarget>],
    chat_id: &str,
    interaction_id: &str,
    output: OutputFormat,
) -> Result<()> {
    if targets.len() > 1 {
        bail!("cx olly does not support multi-profile. Use a single profile with -p <profile>.");
    }

    let target = &targets[0];
    let api = OllyApi::from_client(target.client.clone());

    eprintln!("{}", "Fetching interaction...".dimmed());
    let interaction = api.get_interaction(chat_id, interaction_id).await?;

    target
        .emit_console_link(|base| crate::console_url::olly_chat_url(base, chat_id))
        .await;

    match output {
        OutputFormat::Json => {
            render::render_json(&[interaction_to_json(&interaction, chat_id)])?;
        }
        OutputFormat::Toon => {
            let toon = toon_encode(&[interaction_to_json(&interaction, chat_id)])
                .map_err(|e| anyhow::anyhow!("TOON encoding failed: {e}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => {
            render_interaction_header(chat_id, &interaction);
            println!();
            match interaction.assistant_text() {
                Some(text) => println!("{text}"),
                None => println!("{}", no_answer_message(&interaction).yellow()),
            }
        }
    }

    Ok(())
}

/// Processed artifact content after download.
enum ProcessedContent {
    /// Valid JSON content - can use spill logic.
    Json(Vec<Value>),
    /// Any other content - saved to a file.
    File { path: std::path::PathBuf },
    /// The server sent no download URL.
    None,
}

/// Get an artifact and download its content.
pub async fn run_artifacts_get(
    targets: &[Arc<ExecutionTarget>],
    artifact_id: &str,
    output: OutputFormat,
    max_direct: Option<usize>,
    temp_dir: &str,
) -> Result<()> {
    // Olly is single-profile only
    if targets.len() > 1 {
        bail!("cx olly does not support multi-profile. Use a single profile with -p <profile>.");
    }

    let target = &targets[0];
    let api = OllyApi::from_client(target.client.clone());

    eprintln!("{}", "Fetching artifact...".dimmed());
    let artifact = api.get_artifact(artifact_id).await?;

    // Download content from the presigned URL
    let raw_content = match &artifact.download_url {
        Some(url) => {
            eprintln!("{}", "Downloading content...".dimmed());
            Some(download_content(url).await?)
        }
        None => None,
    };

    let processed = match raw_content {
        Some(raw) => process_artifact_content(&artifact, raw, artifact_id, temp_dir)?,
        None => ProcessedContent::None,
    };

    match output {
        OutputFormat::Json => {
            render_artifact_json(&artifact, &processed)?;
        }
        OutputFormat::Toon => {
            render_artifact_toon(&artifact, &processed, max_direct, temp_dir)?;
        }
        OutputFormat::Text => {
            render_artifact_text_output(&artifact, &processed, max_direct, temp_dir)?;
        }
    }

    Ok(())
}

/// A generated file is saved exactly as downloaded, even when it holds JSON or
/// gzip. The server stores every other type as gzipped JSON.
fn process_artifact_content(
    artifact: &api::Artifact,
    raw: Vec<u8>,
    artifact_id: &str,
    temp_dir: &str,
) -> Result<ProcessedContent> {
    let data = if artifact.artifact_type.as_deref() == Some(api::GENERATED_FILE_TYPE) {
        raw
    } else {
        let data = decompress_gzip(raw);
        match serde_json::from_slice::<Value>(&data) {
            // Wrap in array for maybe_spill compatibility
            Ok(Value::Array(rows)) => return Ok(ProcessedContent::Json(rows)),
            Ok(value) => return Ok(ProcessedContent::Json(vec![value])),
            Err(_) => data,
        }
    };
    let extension = file_extension(artifact.params.as_ref(), &data);
    let path = write_artifact_file(&data, artifact_id, extension, temp_dir)?;
    Ok(ProcessedContent::File { path })
}

/// Write artifact content to a temp file.
fn write_artifact_file(
    content: &[u8],
    artifact_id: &str,
    extension: &str,
    temp_dir: &str,
) -> Result<std::path::PathBuf> {
    let hash = short_hash_bytes(content);
    let filename = format!(
        "{}_artifact_{artifact_id}_{hash}.{extension}",
        spill::FILE_PREFIX
    );
    let path = Path::new(temp_dir).join(&filename);
    std::fs::write(&path, content)?;
    Ok(path)
}

/// Simple hash for temp file naming.
fn short_hash_bytes(bytes: &[u8]) -> String {
    const FNV_OFFSET: u64 = 14695981039346656037;
    const FNV_PRIME: u64 = 1099511628211;
    let mut hash: u64 = FNV_OFFSET;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    format!("{hash:016x}").chars().take(8).collect()
}

// ── Output rendering by format ────────────────────────────────────────────────

/// The artifact's fields as `-o json` and `-o toon` print them. The download
/// URL is left out: anyone who has it can read the content until it expires.
fn artifact_to_json(artifact: &api::Artifact) -> Value {
    let mut row = json!({
        "id": artifact.id,
        "type": artifact.artifact_type,
        "chat_id": artifact.chat_id,
        "interaction_id": artifact.interaction_id,
        "created_at": artifact.created_at,
        "is_owner": artifact.is_owner,
        "params": artifact.params,
    });
    if let Some(shared_options) = &artifact.shared_options {
        row["shared_options"] = shared_options.clone();
    }
    row
}

fn render_artifact_json(artifact: &api::Artifact, processed: &ProcessedContent) -> Result<()> {
    let mut row = artifact_to_json(artifact);
    match processed {
        ProcessedContent::Json(json_array) => row["content"] = json!(json_array),
        ProcessedContent::File { path } => row["file"] = json!(path.display().to_string()),
        ProcessedContent::None => row["content"] = Value::Null,
    }
    render::render_json(&[row])
}

fn render_artifact_toon(
    artifact: &api::Artifact,
    processed: &ProcessedContent,
    max_direct: Option<usize>,
    temp_dir: &str,
) -> Result<()> {
    let mut row = artifact_to_json(artifact);
    match processed {
        ProcessedContent::Json(json_array) => {
            match maybe_spill(json_array, max_direct, temp_dir)? {
                SpillOutcome::Direct(_) => row["content"] = json!(json_array),
                SpillOutcome::Spilled { path, count } => {
                    row["file"] = json!(path.display().to_string());
                    row["count"] = json!(count);
                }
            }
        }
        ProcessedContent::File { path } => row["file"] = json!(path.display().to_string()),
        ProcessedContent::None => row["content"] = Value::Null,
    }
    render::render_toon(&[row])
}

fn render_artifact_text_output(
    artifact: &api::Artifact,
    processed: &ProcessedContent,
    max_direct: Option<usize>,
    temp_dir: &str,
) -> Result<()> {
    // Print metadata header
    if let Some(id) = &artifact.id {
        println!("{} {}", "Artifact ID:".dimmed(), id.cyan());
    }
    for (label, value) in [
        ("Type:", &artifact.artifact_type),
        ("Chat ID:", &artifact.chat_id),
        ("Interaction ID:", &artifact.interaction_id),
        ("Created:", &artifact.created_at),
    ] {
        if let Some(value) = value {
            println!("{} {value}", label.dimmed());
        }
    }
    if artifact.is_owner.is_some() {
        let owner = render::bool_display(artifact.is_owner);
        println!("{} {owner}", "Owner:".dimmed());
    }
    if let Some(params) = &artifact.params {
        println!("{} {params}", "Params:".dimmed());
    }
    if let Some(options) = &artifact.shared_options {
        let ids: Vec<&str> = options["shared_entity_ids"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let shared_type = options["shared_type"].as_str().unwrap_or("-");
        print!("{} {shared_type}", "Shared with:".dimmed());
        if !ids.is_empty() {
            print!(" ({})", ids.join(", "));
        }
        println!();
    }
    println!();

    match processed {
        ProcessedContent::Json(json_array) => {
            // Use spill logic for JSON
            match maybe_spill(json_array, max_direct, temp_dir)? {
                SpillOutcome::Direct(json_str) => {
                    println!("{}", "Content:".green());
                    println!("{json_str}");
                }
                SpillOutcome::Spilled { path, count } => {
                    println!(
                        "{} {} ({} items)",
                        "Content written to:".green(),
                        path.display(),
                        count
                    );
                }
            }
        }
        ProcessedContent::File { path } => {
            println!("{} {}", "File saved to:".green(), path.display());
        }
        ProcessedContent::None => {
            println!("{}", "No content available.".yellow());
        }
    }

    Ok(())
}

/// List artifacts, newest first. `filters.start` and `filters.end` take the
/// CLI time forms (ISO 8601 or relative) and are sent as ISO 8601.
pub async fn run_artifacts_list(
    targets: &[Arc<ExecutionTarget>],
    mut filters: ArtifactListFilters,
    output: OutputFormat,
) -> Result<()> {
    // Olly is single-profile only
    if targets.len() > 1 {
        bail!("cx olly does not support multi-profile. Use a single profile with -p <profile>.");
    }

    filters.start = filters
        .start
        .as_deref()
        .map(crate::time::parse_timestamp_micros)
        .transpose()?;
    filters.end = filters
        .end
        .as_deref()
        .map(crate::time::parse_timestamp_micros)
        .transpose()?;

    let target = &targets[0];
    let api = OllyApi::from_client(target.client.clone());

    eprintln!("{}", "Fetching artifacts...".dimmed());
    let artifacts = api.list_artifacts(&filters).await?;

    match output {
        OutputFormat::Json => {
            let response: Vec<Value> = artifacts.iter().map(artifact_list_item_to_json).collect();
            render::render_json(&response)?;
        }
        OutputFormat::Toon => {
            let response: Vec<Value> = artifacts.iter().map(artifact_list_item_to_json).collect();
            let toon =
                toon_encode(&response).map_err(|e| anyhow::anyhow!("TOON encoding failed: {e}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => {
            render_artifacts_list_text(&artifacts)?;
        }
    }

    Ok(())
}

// ── Rendering helpers ──────────────────────────────────────────────────────────

fn interaction_to_json(interaction: &api::Interaction, chat_id: &str) -> Value {
    let mut response = json!({
        "chat_id": chat_id,
        "interaction_id": interaction.id,
        "status": interaction.status,
    });

    if let Some(text) = interaction.assistant_text() {
        response
            .as_object_mut()
            .unwrap()
            .insert("response".to_string(), Value::String(text));
    }

    if let Some(mode) = &interaction.interaction_mode {
        response
            .as_object_mut()
            .unwrap()
            .insert("interaction_mode".to_string(), Value::String(mode.clone()));
    }

    if let Some(model) = &interaction.model_choice {
        response
            .as_object_mut()
            .unwrap()
            .insert("model_choice".to_string(), Value::String(model.clone()));
    }

    response
}

fn render_ask_text(chat_id: &str, interaction: &api::Interaction) -> Result<()> {
    // Print chat info for follow-up
    println!("{} {}", "Chat ID:".dimmed(), chat_id.cyan());

    // Print status if not completed
    if !interaction.is_completed() {
        println!("{} {}", "Status:".dimmed(), interaction.status.yellow());
    }

    println!();

    // Print assistant response
    match interaction.assistant_text() {
        Some(text) => {
            println!("{text}");
        }
        None => println!("{}", no_answer_message(interaction).yellow()),
    }

    Ok(())
}

fn render_interaction_header(chat_id: &str, interaction: &api::Interaction) {
    println!("{} {}", "Chat ID:".dimmed(), chat_id.cyan());
    println!("{} {}", "Interaction ID:".dimmed(), interaction.id.cyan());
    println!("{} {}", "Status:".dimmed(), interaction.status);
}

fn no_answer_message(interaction: &api::Interaction) -> &'static str {
    if interaction.is_error() {
        "Generation encountered an error. There is no answer."
    } else if interaction.is_stopped() {
        "Generation was stopped."
    } else if interaction.is_timed_out() {
        "Olly timed out before it produced an answer."
    } else if interaction.is_terminal() {
        "No response received."
    } else {
        "No answer yet: Olly is still working. Run this command again to check."
    }
}

fn artifact_list_item_to_json(artifact: &api::ArtifactListItem) -> Value {
    json!({
        "id": artifact.id,
        "type": artifact.artifact_type,
        "chat_id": artifact.chat_id,
        "chat_title": artifact.chat_title,
        "chat_type": artifact.chat_type,
        "interaction_id": artifact.interaction_id,
        "created_at": artifact.created_at,
    })
}

fn render_artifacts_list_text(artifacts: &[api::ArtifactListItem]) -> Result<()> {
    use tabled::{builder::Builder, settings::Style};

    if artifacts.is_empty() {
        println!("{}", "No artifacts found.".yellow());
        return Ok(());
    }

    let dash = || "-".to_string();
    let mut builder = Builder::default();
    builder.push_record(["ID", "TYPE", "CHAT", "CREATED"]);
    for artifact in artifacts {
        builder.push_record([
            artifact.id.clone().unwrap_or_else(dash),
            artifact.artifact_type.clone().unwrap_or_else(dash),
            artifact
                .chat_title
                .clone()
                .or_else(|| artifact.chat_id.clone())
                .unwrap_or_else(dash),
            artifact.created_at.clone().unwrap_or_else(dash),
        ]);
    }

    let table = builder.build().with(Style::blank()).to_string();
    println!("{table}");

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachments_hint_is_only_for_api_key_profiles() {
        let refused = || CxError::Permission("no".into());
        let hint = "logged-in profile";
        let api_key = attachments_refused(refused(), AuthKind::ApiKey);
        assert!(format!("{api_key:#}").contains(hint));
        let oauth = attachments_refused(refused(), AuthKind::OAuth);
        assert!(!format!("{oauth:#}").contains(hint));
        let other = attachments_refused(CxError::Timeout, AuthKind::ApiKey);
        assert!(!format!("{other:#}").contains(hint));
    }
}
