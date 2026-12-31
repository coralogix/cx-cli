use std::sync::Arc;

use anyhow::Result;
use colored::Colorize;
use serde_json::{json, Value};

use super::api::{AccessScope, AccessSubject, BlockableTier};
use super::{single_api, str_field};
use crate::config::{AuthKind, OutputFormat};
use crate::console_url::olly_model_restrictions_url;
use crate::error::CxError;
use crate::execution::ExecutionTarget;
use crate::render;

/// The plain 403 text does not say which permission is missing, or that a
/// region without cx-olly#1606 refuses every API key.
fn explain(err: CxError, auth_kind: AuthKind) -> CxError {
    let CxError::Permission(detail) = err else {
        return err;
    };
    let mut message =
        format!("{detail}\nModel restrictions need the team-ai-settings:Manage permission.");
    if auth_kind == AuthKind::ApiKey {
        message.push_str(
            " If this API key has it, the region may not accept API keys here yet: \
             use a logged-in profile (`cx profiles add --oauth`).",
        );
    }
    CxError::Permission(message)
}

fn blocked_tiers(rule: &Value) -> String {
    let tiers: Vec<&str> = rule["blocked_tiers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if tiers.is_empty() {
        "none (every model allowed)".to_string()
    } else {
        tiers.join(", ")
    }
}

/// The API lists every user and group of the team; show those with a rule.
pub async fn run_model_restrictions_list(
    targets: &[Arc<ExecutionTarget>],
    output: OutputFormat,
) -> Result<()> {
    let api = single_api(targets)?;
    let target = &targets[0];
    eprintln!("{}", "Fetching model restrictions...".dimmed());
    let restricted = |rows: Vec<Value>| -> Vec<Value> {
        rows.into_iter().filter(|r| !r["rule"].is_null()).collect()
    };
    let (users, groups) = tokio::try_join!(
        api.list_model_access(AccessScope::Users),
        api.list_model_access(AccessScope::Groups),
    )
    .map_err(|e| explain(e, target.cfg.auth_kind))?;
    let (users, mut groups) = (restricted(users), restricted(groups));
    // Strings, as in `cx iam groups list`, so that the two can be joined.
    for group in &mut groups {
        if let Value::Number(id) = &group["group_id"] {
            group["group_id"] = json!(id.to_string());
        }
    }
    let result = json!({ "users": users, "groups": groups });

    match output {
        OutputFormat::Json => render::render_json_auto(&[result])?,
        OutputFormat::Toon => render::render_toon(&[result])?,
        OutputFormat::Text if users.is_empty() && groups.is_empty() => {
            render::print_no_results("No model restrictions found.");
        }
        OutputFormat::Text => {
            // `render_table` expects the profile name first and drops it for a
            // single profile.
            let row = |scope: &str, id: String, name: &str, rule: &Value| {
                vec![
                    String::new(),
                    scope.to_string(),
                    id,
                    name.to_string(),
                    blocked_tiers(rule),
                ]
            };
            let rows = users
                .iter()
                .map(|u| {
                    let id = str_field(u, "user_id").to_string();
                    row("user", id, str_field(u, "email"), &u["rule"])
                })
                .chain(groups.iter().map(|g| {
                    let id = str_field(g, "group_id").to_string();
                    row("group", id, str_field(g, "group_name"), &g["rule"])
                }))
                .collect();
            render::render_table(&["SCOPE", "ID", "NAME", "BLOCKED"], rows, false);
        }
    }
    target.emit_console_link(olly_model_restrictions_url).await;
    Ok(())
}

/// JSON and TOON get the subject with its rule. Text mode has already printed
/// the status line.
async fn render_written(
    target: &ExecutionTarget,
    subject: &AccessSubject,
    rule: Value,
    output: OutputFormat,
) -> Result<()> {
    let result = json!({ "scope": subject.scope().path(), "id": subject.id(), "rule": rule });
    match output {
        OutputFormat::Json => render::render_json_auto(&[result])?,
        OutputFormat::Toon => render::render_toon(&[result])?,
        OutputFormat::Text => {}
    }
    target.emit_console_link(olly_model_restrictions_url).await;
    Ok(())
}

pub async fn run_model_restrictions_set(
    targets: &[Arc<ExecutionTarget>],
    subject: &AccessSubject,
    tiers: &[BlockableTier],
    output: OutputFormat,
) -> Result<()> {
    let api = single_api(targets)?;
    let target = &targets[0];
    let rule = api
        .set_model_access(subject, tiers)
        .await
        .map_err(|e| explain(e, target.cfg.auth_kind))?;
    let note = match subject {
        AccessSubject::User(_) => "; their groups' rules no longer apply to them",
        AccessSubject::Group(_) => "",
    };
    eprintln!(
        "{}",
        format!(
            "The rule of {subject} now blocks: {}{note}.",
            blocked_tiers(&rule)
        )
        .green()
    );
    render_written(target, subject, rule, output).await
}

pub async fn run_model_restrictions_delete(
    targets: &[Arc<ExecutionTarget>],
    subject: &AccessSubject,
    output: OutputFormat,
) -> Result<()> {
    let api = single_api(targets)?;
    let target = &targets[0];
    api.delete_model_access(subject)
        .await
        .map_err(|e| explain(e, target.cfg.auth_kind))?;
    // The API also succeeds when there was no rule, so don't claim one was deleted.
    eprintln!(
        "{}",
        format!("No model restriction on {subject} now.").green()
    );
    render_written(target, subject, Value::Null, output).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_403_names_the_permission_and_only_api_keys_get_the_login_hint() {
        let refused = || CxError::Permission("Forbidden".into());
        let api_key = explain(refused(), AuthKind::ApiKey).to_string();
        let oauth = explain(refused(), AuthKind::OAuth).to_string();
        for message in [&api_key, &oauth] {
            assert!(message.contains("Forbidden"), "{message}");
            assert!(message.contains("team-ai-settings:Manage"), "{message}");
        }
        assert!(api_key.contains("logged-in profile"), "{api_key}");
        assert!(!oauth.contains("logged-in profile"), "{oauth}");
    }
}
