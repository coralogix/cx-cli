use std::sync::Arc;

use anyhow::Result;
use colored::Colorize;
use serde_json::Value;

use super::api::{self, TeamSettings};
use super::get::author_display;
use super::write::Confirmation;
use super::{print_raw, single_target};
use crate::config::OutputFormat;
use crate::execution::ExecutionTarget;
use crate::safety::confirm_destructive;

pub fn render_settings(settings: &TeamSettings) -> String {
    let state = if settings.enabled {
        "Agent context is enabled for this team."
    } else {
        "Agent context is disabled for this team."
    };
    let mut lines = vec![state.to_string()];
    match (&settings.updated_at, &settings.updated_by) {
        (Some(at), Some(by)) => {
            lines.push(format!("Last changed {at} by {}.", author_display(by)));
        }
        (Some(at), None) => lines.push(format!("Last changed {at}.")),
        (None, Some(by)) => lines.push(format!("Last changed by {}.", author_display(by))),
        (None, None) => {}
    }
    // Only when the command can work.
    if !settings.enabled && settings.available {
        lines.push("Enable it with: cx context settings update --enabled true".to_string());
    }
    lines.join("\n")
}

/// The settings as shown to the user: on or off, and who last changed it.
fn shown(raw: &Value) -> Value {
    let mut shown = raw.clone();
    if let Some(fields) = shown.as_object_mut() {
        fields.remove("available");
    }
    shown
}

/// An overriding API key belongs to a team the profile name does not identify.
fn team_of(target: &ExecutionTarget) -> String {
    if target.cfg.credentials_overridden {
        "the API key given with --api-key or CX_API_KEY".to_string()
    } else {
        format!("profile '{}'", target.profile_name)
    }
}

pub async fn run_settings_get(
    targets: &[Arc<ExecutionTarget>],
    output: OutputFormat,
) -> Result<()> {
    let target = single_target(targets)?;
    eprintln!("{}", "Reading agent context settings...".dimmed());
    let reply = api::settings(&target.client).await?;
    match output {
        OutputFormat::Text => {
            println!("{}", render_settings(&reply.data));
            Ok(())
        }
        _ => print_raw(&shown(&reply.raw), output),
    }
}

pub async fn run_settings_update(
    targets: &[Arc<ExecutionTarget>],
    enabled: bool,
    confirmation: Confirmation,
    output: OutputFormat,
) -> Result<()> {
    let target = single_target(targets)?;
    let action = if enabled { "on" } else { "off" };
    confirm_destructive(
        &format!(
            "Turn agent context {action} for the whole team of {}?",
            team_of(target)
        ),
        confirmation.yes,
        confirmation.agent_mode,
    )?;
    eprintln!("{}", "Updating agent context settings...".dimmed());
    let reply = api::update_settings(&target.client, enabled).await?;
    match output {
        OutputFormat::Text => {
            println!("{}", render_settings(&reply.data));
            Ok(())
        }
        _ => print_raw(&shown(&reply.raw), output),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::commands::context::api::Author;

    fn settings(enabled: bool, available: bool) -> TeamSettings {
        TeamSettings {
            enabled,
            available,
            updated_at: None,
            updated_by: None,
        }
    }

    #[test]
    fn disabled_and_not_available_says_only_disabled() {
        assert_eq!(
            render_settings(&settings(false, false)),
            "Agent context is disabled for this team."
        );
    }

    #[test]
    fn disabled_and_available_shows_the_command() {
        assert_eq!(
            render_settings(&settings(false, true)),
            "Agent context is disabled for this team.\nEnable it with: cx context settings update --enabled true"
        );
    }

    #[test]
    fn enabled_shows_who_changed_it() {
        let mut on = settings(true, true);
        on.updated_at = Some("2026-12-07T10:11:12.345Z".into());
        on.updated_by = Some(Author {
            user_id: None,
            name: None,
            credential: "team_api_key".into(),
        });
        assert_eq!(
            render_settings(&on),
            "Agent context is enabled for this team.\nLast changed 2026-12-07T10:11:12.345Z by team_api_key."
        );
        on.updated_by = None;
        let text = render_settings(&on);
        assert!(
            text.ends_with("Last changed 2026-12-07T10:11:12.345Z."),
            "{text}"
        );
    }

    #[test]
    fn structured_output_does_not_carry_availability() {
        let raw =
            json!({ "enabled": false, "available": false, "updated_at": null, "updated_by": null });
        assert_eq!(
            shown(&raw),
            json!({ "enabled": false, "updated_at": null, "updated_by": null })
        );
    }
}
