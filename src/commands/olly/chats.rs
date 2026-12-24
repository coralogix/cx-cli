use std::sync::Arc;

use anyhow::{bail, Result};
use colored::Colorize;
use serde_json::Value;

use super::api::ChatWithMessages;
use super::single_api;
use crate::config::OutputFormat;
use crate::execution::ExecutionTarget;
use crate::render;
use crate::spill::{maybe_spill, SpillOutcome};

fn str_field<'a>(row: &'a Value, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or("-")
}

/// List chats, most recently active first.
pub async fn run_chats_list(
    targets: &[Arc<ExecutionTarget>],
    chat_type: Option<&str>,
    metadata: Option<&str>,
    limit: u32,
    offset: u32,
    output: OutputFormat,
) -> Result<()> {
    let api = single_api(targets)?;
    eprintln!("{}", "Fetching chats...".dimmed());
    let chats = api.list_chats(limit, offset, chat_type, metadata).await?;

    match output {
        OutputFormat::Json => render::render_json(&chats)?,
        OutputFormat::Toon => render::render_toon(&chats)?,
        OutputFormat::Text => {
            if chats.is_empty() {
                render::print_no_results("No chats found.");
                return Ok(());
            }
            let rows = chats
                .iter()
                .map(|chat| {
                    // `render_table` expects the profile name first and drops
                    // it for a single profile.
                    ["", "id", "title", "type", "created_at"]
                        .map(|key| str_field(chat, key).to_string())
                        .to_vec()
                })
                .collect();
            render::render_table(&["ID", "TITLE", "TYPE", "CREATED"], rows, false);
            // The API sorts by last activity but returns only `created_at`.
            eprintln!("{}", "Sorted by last activity, newest first.".dimmed());
        }
    }
    Ok(())
}

/// Show a chat with its messages.
pub async fn run_chats_get(
    targets: &[Arc<ExecutionTarget>],
    chat_id: &str,
    output: OutputFormat,
    max_direct: Option<usize>,
    temp_dir: &str,
) -> Result<()> {
    let api = single_api(targets)?;
    eprintln!("{}", "Fetching chat...".dimmed());
    let chat = api.get_chat(chat_id).await?;

    if matches!(output, OutputFormat::Json) {
        return render::render_json_auto(&[chat]);
    }
    let rows = [chat];
    if let SpillOutcome::Spilled { path, .. } = maybe_spill(&rows, max_direct, temp_dir)? {
        println!("Chat is too large to print. Written to: {}", path.display());
        return Ok(());
    }
    let [chat] = rows;
    if matches!(output, OutputFormat::Toon) {
        return render::render_toon(&[chat]);
    }
    print!("{}", format_conversation(&serde_json::from_value(chat)?));
    Ok(())
}

/// The conversation as text: who said what, in order.
fn format_conversation(chat: &ChatWithMessages) -> String {
    let mut out = format!("{} {}\n", "Chat ID:".dimmed(), chat.id.cyan());
    if !chat.title.is_empty() {
        out.push_str(&format!("{} {}\n", "Title:".dimmed(), chat.title));
    }
    if chat.messages.is_empty() {
        out.push_str(&format!("\n{}\n", "No messages.".yellow()));
    }
    for message in &chat.messages {
        let text = message.text_content();
        let text = if text.is_empty() {
            "(no text content)"
        } else {
            &text
        };
        out.push_str(&format!("\n{}\n{text}\n", message.role.bold()));
    }
    out
}

/// Change a chat's title.
pub async fn run_chats_rename(
    targets: &[Arc<ExecutionTarget>],
    chat_id: &str,
    title: &str,
) -> Result<()> {
    single_api(targets)?.rename_chat(chat_id, title).await?;
    eprintln!("{}", format!("Renamed chat {chat_id}.").green());
    Ok(())
}

/// Delete a chat.
pub async fn run_chats_delete(targets: &[Arc<ExecutionTarget>], chat_id: &str) -> Result<()> {
    single_api(targets)?.delete_chat(chat_id).await?;
    eprintln!("{}", format!("Deleted chat {chat_id}.").green());
    Ok(())
}

/// Who a chat is shared with, as shown to the user: `with`, plus the entity
/// IDs when there are any, so a typo in an ID can be seen before sharing.
pub fn share_audience(with: &str, entity_ids: &[String]) -> String {
    if entity_ids.is_empty() {
        with.to_string()
    } else {
        format!("{with} ({})", entity_ids.join(", "))
    }
}

/// Change who can see a chat. `with` is the CLI value: `private`, `org` or
/// `entities`.
pub async fn run_chats_share(
    targets: &[Arc<ExecutionTarget>],
    chat_id: &str,
    with: &str,
    entity_ids: &[String],
) -> Result<()> {
    let shared_type = match with {
        "private" => "private",
        "org" => "entire_organization",
        "entities" => "specific_entities",
        other => bail!("unknown --with value '{other}'"),
    };
    single_api(targets)?
        .share_chat(chat_id, shared_type, entity_ids)
        .await?;
    eprintln!(
        "{}",
        format!(
            "Chat {chat_id} is now shared with: {}.",
            share_audience(with, entity_ids)
        )
        .green()
    );
    Ok(())
}

/// Stop an answer that is still running.
pub async fn run_chats_stop(
    targets: &[Arc<ExecutionTarget>],
    chat_id: &str,
    interaction_id: &str,
) -> Result<()> {
    single_api(targets)?
        .stop_interaction(chat_id, interaction_id)
        .await?;
    eprintln!(
        "{}",
        format!("Stopped interaction {interaction_id}.").green()
    );
    Ok(())
}

/// List the model aliases `cx olly ask --model` accepts in this region.
pub async fn run_models(targets: &[Arc<ExecutionTarget>], output: OutputFormat) -> Result<()> {
    let api = single_api(targets)?;
    let mut aliases = api.list_model_aliases().await?;

    match output {
        OutputFormat::Json => render::render_json(&aliases)?,
        OutputFormat::Toon => {
            // Agents don't need the old names: the API's 400 suggests the alias.
            for alias in aliases.iter_mut().filter_map(Value::as_object_mut) {
                alias.remove("replaces");
            }
            render::render_toon(&aliases)?;
        }
        OutputFormat::Text => {
            if aliases.is_empty() {
                render::print_no_results("No models found.");
                return Ok(());
            }
            let rows = aliases
                .iter()
                .map(|alias| {
                    let mut row = ["", "name", "display_name", "served_model", "tier"]
                        .map(|key| str_field(alias, key).to_string())
                        .to_vec();
                    row.push(format_efforts(alias));
                    row
                })
                .collect();
            render::render_table(
                &[
                    "ALIAS",
                    "MODEL",
                    "SERVED MODEL",
                    "TIER",
                    "REASONING EFFORTS",
                ],
                rows,
                false,
            );
        }
    }
    Ok(())
}

/// The efforts a model accepts, with its default marked: `low, medium (default)`.
fn format_efforts(alias: &Value) -> String {
    let default = alias
        .get("default_reasoning_effort")
        .and_then(Value::as_str);
    let efforts: Vec<String> = alias
        .get("reasoning_efforts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|effort| match default {
            Some(d) if d == effort => format!("{effort} (default)"),
            _ => effort.to_string(),
        })
        .collect();
    if efforts.is_empty() {
        return "-".to_string();
    }
    efforts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn efforts_mark_the_default_and_dash_when_the_model_does_not_reason() {
        let alias = json!({
            "reasoning_efforts": ["low", "medium"],
            "default_reasoning_effort": "medium"
        });
        assert_eq!(format_efforts(&alias), "low, medium (default)");
        let alias = json!({"reasoning_efforts": [], "default_reasoning_effort": null});
        assert_eq!(format_efforts(&alias), "-");
    }

    #[test]
    fn conversation_lists_messages_in_order_with_roles() {
        colored::control::set_override(false);
        let chat: ChatWithMessages = serde_json::from_value(json!({
            "id": "chat-1",
            "title": "Checkout latency",
            "messages": [
                {"role": "user", "content": [{"type": "text", "text": "Why is it slow?"}]},
                {"role": "assistant", "content": [{"type": "text", "text": "A deploy at 10:02."}]},
                {"role": "user", "content": [{"type": "file", "file_id": "f1"}]}
            ]
        }))
        .unwrap();
        assert_eq!(
            format_conversation(&chat),
            "Chat ID: chat-1\nTitle: Checkout latency\n\
             \nuser\nWhy is it slow?\n\
             \nassistant\nA deploy at 10:02.\n\
             \nuser\n(no text content)\n"
        );
    }
}
