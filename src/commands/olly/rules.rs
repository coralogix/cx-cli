use std::io::Read;
use std::sync::Arc;

use anyhow::{bail, Result};
use colored::Colorize;
use serde_json::Value;

use super::api::Scope;
use super::{enabled, one_line_cut, single_api, str_field};
use crate::config::OutputFormat;
use crate::error::CxError;
use crate::execution::ExecutionTarget;
use crate::render;

/// Personal rules need a user identity; see [`super::explain_personal_key`].
fn explain(scope: Scope, err: CxError) -> CxError {
    super::explain_personal_key(scope, "rules", err)
}

/// The text of `--rule`. `-` reads it from stdin.
pub fn read_rule_text(raw: &str) -> Result<String> {
    let text = if raw == "-" {
        let mut buf = String::new();
        std::io::stdin().read_to_string(&mut buf)?;
        buf
    } else {
        raw.to_string()
    };
    let text = text.trim();
    if text.is_empty() {
        bail!("The rule text is empty. Pass it with --rule <text>, or --rule - to read stdin.");
    }
    Ok(text.to_string())
}

/// Print one rule: the whole object for JSON and TOON, labelled lines and the
/// full text for humans.
fn render_rule(rule: Value, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => render::render_json_auto(&[rule]),
        OutputFormat::Toon => render::render_toon(&[rule]),
        OutputFormat::Text => {
            println!("ID: {}", str_field(&rule, "id"));
            println!("Enabled: {}", enabled(&rule));
            println!("Created: {}", str_field(&rule, "created_at"));
            println!("\n{}", str_field(&rule, "rule"));
            Ok(())
        }
    }
}

/// After a write, JSON and TOON get the rule the API returned. Text mode has
/// already printed the status line.
fn render_written(rule: Value, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Text => Ok(()),
        _ => render_rule(rule, output),
    }
}

pub async fn run_rules_list(
    targets: &[Arc<ExecutionTarget>],
    scope: Scope,
    output: OutputFormat,
) -> Result<()> {
    let api = single_api(targets)?;
    eprintln!(
        "{}",
        format!("Fetching {} rules...", scope.label()).dimmed()
    );
    let rules = api.list_rules(scope).await.map_err(|e| explain(scope, e))?;

    match output {
        OutputFormat::Json => render::render_json(&rules)?,
        OutputFormat::Toon => render::render_toon(&rules)?,
        OutputFormat::Text => {
            if rules.is_empty() {
                render::print_no_results(&format!("No {} rules found.", scope.label()));
                return Ok(());
            }
            let rows = rules
                .iter()
                .map(|rule| {
                    // `render_table` expects the profile name first and drops
                    // it for a single profile.
                    vec![
                        String::new(),
                        str_field(rule, "id").to_string(),
                        enabled(rule),
                        str_field(rule, "created_at").to_string(),
                        one_line_cut(str_field(rule, "rule")),
                    ]
                })
                .collect();
            render::render_table(&["ID", "ENABLED", "CREATED", "RULE"], rows, false);
        }
    }
    Ok(())
}

pub async fn run_rules_get(
    targets: &[Arc<ExecutionTarget>],
    scope: Scope,
    rule_id: &str,
    output: OutputFormat,
) -> Result<()> {
    let api = single_api(targets)?;
    let rule = api
        .get_rule(scope, rule_id)
        .await
        .map_err(|e| explain(scope, e))?;
    render_rule(rule, output)
}

pub async fn run_rules_create(
    targets: &[Arc<ExecutionTarget>],
    scope: Scope,
    text: &str,
    output: OutputFormat,
) -> Result<()> {
    let api = single_api(targets)?;
    let rule = api
        .create_rule(scope, text)
        .await
        .map_err(|e| explain(scope, e))?;
    eprintln!(
        "{}",
        format!("Created {} rule {}.", scope.label(), str_field(&rule, "id")).green()
    );
    render_written(rule, output)
}

/// `update` passes the new text; `enable` and `disable` pass `enabled`.
pub async fn run_rules_update(
    targets: &[Arc<ExecutionTarget>],
    scope: Scope,
    rule_id: &str,
    text: Option<&str>,
    enabled: Option<bool>,
    output: OutputFormat,
) -> Result<()> {
    let api = single_api(targets)?;
    let rule = api
        .update_rule(scope, rule_id, text, enabled)
        .await
        .map_err(|e| explain(scope, e))?;
    let verb = match enabled {
        Some(true) => "Enabled",
        Some(false) => "Disabled",
        None => "Updated",
    };
    eprintln!(
        "{}",
        format!("{verb} {} rule {rule_id}.", scope.label()).green()
    );
    render_written(rule, output)
}

pub async fn run_rules_delete(
    targets: &[Arc<ExecutionTarget>],
    scope: Scope,
    rule_id: &str,
) -> Result<()> {
    single_api(targets)?
        .delete_rule(scope, rule_id)
        .await
        .map_err(|e| explain(scope, e))?;
    eprintln!(
        "{}",
        format!("Deleted {} rule {rule_id}.", scope.label()).green()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_text_is_trimmed_and_blank_is_rejected() {
        assert_eq!(read_rule_text("  be brief \n").unwrap(), "be brief");
        assert!(read_rule_text("   ").is_err());
    }

    #[test]
    fn personal_permission_errors_name_the_key_type() {
        let team_key =
            "A user identity is required. Team API keys are not supported for this endpoint.";
        let personal = explain(Scope::Personal, CxError::Permission(team_key.into()));
        assert!(personal.to_string().contains("personal API key"));
        let other = explain(Scope::Personal, CxError::Permission("Forbidden".into()));
        assert_eq!(other.to_string(), "Permission denied: Forbidden");
        let team = explain(Scope::Team, CxError::Permission(team_key.into()));
        assert_eq!(team.to_string(), format!("Permission denied: {team_key}"));
    }
}
