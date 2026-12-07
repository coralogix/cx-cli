use std::sync::Arc;

use anyhow::Result;
use colored::Colorize;

use super::api::{self, TeamSettings};
use super::get::author_display;
use super::write::Confirmation;
use super::{print_raw, single_target};
use crate::config::OutputFormat;
use crate::execution::ExecutionTarget;
use crate::safety::confirm_destructive;

pub fn render_settings(settings: &TeamSettings) -> String {
    let yes_no = |on: bool| if on { "yes" } else { "no" };
    let state = if settings.enabled {
        "Agent context is enabled for this team."
    } else {
        "Agent context is not enabled for this team."
    };
    let mut lines = vec![
        state.to_string(),
        format!(
            "Enabled by Coralogix: {}",
            yes_no(settings.coralogix_enabled)
        ),
        format!("Enabled by the team: {}", yes_no(settings.team_enabled)),
    ];
    match (&settings.updated_at, &settings.updated_by) {
        (Some(at), Some(by)) => lines.push(format!(
            "The team's setting was last changed {at} by {}.",
            author_display(by)
        )),
        (Some(at), None) => lines.push(format!("The team's setting was last changed {at}.")),
        (None, Some(by)) => lines.push(format!(
            "The team's setting was last changed by {}.",
            author_display(by)
        )),
        (None, None) => {}
    }
    if !settings.coralogix_enabled {
        lines.push("Ask Coralogix support to enable it for this team.".to_string());
    } else if !settings.team_enabled {
        lines.push("Enable it with: cx context settings update --enabled true".to_string());
    }
    lines.join("\n")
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
        _ => print_raw(&reply.raw, output),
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
        _ => print_raw(&reply.raw, output),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::context::api::Author;

    fn settings(coralogix: bool, team: bool) -> TeamSettings {
        TeamSettings {
            enabled: coralogix && team,
            coralogix_enabled: coralogix,
            team_enabled: team,
            updated_at: None,
            updated_by: None,
        }
    }

    #[test]
    fn off_by_coralogix_points_to_support() {
        for team in [false, true] {
            let text = render_settings(&settings(false, team));
            assert!(
                text.starts_with(
                    "Agent context is not enabled for this team.\nEnabled by Coralogix: no\n"
                ),
                "{text}"
            );
            assert!(
                text.ends_with("Ask Coralogix support to enable it for this team."),
                "{text}"
            );
            assert!(!text.contains("settings update"), "{text}");
        }
    }

    #[test]
    fn off_by_the_team_shows_the_command() {
        assert_eq!(
            render_settings(&settings(true, false)),
            "Agent context is not enabled for this team.\nEnabled by Coralogix: yes\nEnabled by the team: no\nEnable it with: cx context settings update --enabled true"
        );
    }

    #[test]
    fn enabled_shows_who_changed_the_team_setting() {
        let mut on = settings(true, true);
        on.updated_at = Some("2026-12-07T10:11:12.345Z".into());
        on.updated_by = Some(Author {
            user_id: None,
            name: None,
            credential: "team_api_key".into(),
        });
        assert_eq!(
            render_settings(&on),
            "Agent context is enabled for this team.\nEnabled by Coralogix: yes\nEnabled by the team: yes\nThe team's setting was last changed 2026-12-07T10:11:12.345Z by team_api_key."
        );
        on.updated_by = None;
        let text = render_settings(&on);
        assert!(
            text.ends_with("last changed 2026-12-07T10:11:12.345Z."),
            "{text}"
        );
    }
}
