pub mod api;

use std::sync::Arc;

use anyhow::Result;
use colored::Colorize;
use serde_json::Value;
use toon_format::encode_default as toon_encode;

use crate::config::OutputFormat;
use crate::execution::{fan_out, report_errors_and_collect_successes, ExecutionTarget};
use crate::paged_list::{
    self, field_text, render_paged_list, render_write_results, validate_page_token_for_profiles,
    Page, PagedList,
};
use crate::render;
use api::ConfigurationOverlaysApi;

fn read_from_file(path: &str) -> Result<Value> {
    let raw = if path == "-" {
        eprintln!(
            "{}",
            "Reading configuration overlay definition from stdin...".dimmed()
        );
        use std::io::Read;
        let mut buf = String::new();
        std::io::stdin().read_to_string(&mut buf)?;
        buf
    } else {
        eprintln!(
            "{}",
            format!("Reading configuration overlay definition from {path}...").dimmed()
        );
        std::fs::read_to_string(path)?
    };
    Ok(serde_json::from_str(&raw)?)
}

fn overlay_row(overlay: &Value, profile: &str) -> Vec<String> {
    vec![
        profile.to_string(),
        field_text(overlay.get("id")),
        field_text(overlay.get("name")),
        field_text(overlay.get("priorityOrder")),
        field_text(overlay.get("active")),
        field_text(overlay.get("archived")),
        field_text(overlay.get("version")),
        overlay
            .pointer("/custom/targets")
            .and_then(Value::as_array)
            .map(|targets| targets.len().to_string())
            .unwrap_or_default(),
        overlay
            .get("schedules")
            .and_then(Value::as_array)
            .map(|schedules| schedules.len().to_string())
            .unwrap_or_default(),
    ]
}

fn next_page_command(
    profile: &str,
    include_archived: bool,
    page_size: Option<u16>,
    page_token: &str,
) -> String {
    let options = if include_archived {
        vec!["--include-archived".to_string()]
    } else {
        Vec::new()
    };
    paged_list::next_page_command(
        profile,
        &["configuration-overlays", "list"],
        options,
        page_size,
        page_token,
    )
}

pub async fn run_list(
    targets: &[Arc<ExecutionTarget>],
    include_archived: bool,
    page_size: Option<u16>,
    page_token: Option<&str>,
    output: OutputFormat,
) -> Result<()> {
    validate_page_token_for_profiles(targets.len(), page_token)?;
    eprintln!("{}", "Fetching configuration overlays...".dimmed());
    let include_profile = targets.len() > 1;
    let page_token = page_token.map(str::to_string);
    let per_profile = fan_out(targets, |target| {
        let page_token = page_token.clone();
        async move {
            let api = ConfigurationOverlaysApi::new(&target.client);
            Ok(api
                .list(include_archived, page_size, page_token.as_deref())
                .await?)
        }
    })
    .await;

    let pages = report_errors_and_collect_successes(per_profile)?
        .into_iter()
        .map(|(profile, response)| Page {
            profile,
            items: response.overlays,
            next_page_token: response.next_page_token,
        })
        .collect();
    render_paged_list(
        &PagedList {
            key: "overlays",
            noun: "configuration overlays",
            repeated_options: "--include-archived and --page-size",
            headers: &[
                "ID",
                "Name",
                "Priority",
                "Active",
                "Archived",
                "Version",
                "Targets",
                "Schedules",
            ],
        },
        pages,
        include_profile,
        output,
        overlay_row,
        |profile, token| next_page_command(profile, include_archived, page_size, token),
    )
}

pub async fn run_get(
    targets: &[Arc<ExecutionTarget>],
    id: &str,
    include_archived: bool,
    output: OutputFormat,
) -> Result<()> {
    eprintln!(
        "{}",
        format!("Fetching configuration overlay {id}...").dimmed()
    );
    let include_profile = targets.len() > 1;
    let id = id.to_string();
    let per_profile = fan_out(targets, |target| {
        let id = id.clone();
        async move {
            let api = ConfigurationOverlaysApi::new(&target.client);
            Ok(api.get(&id, include_archived).await?)
        }
    })
    .await;

    let mut results = Vec::new();
    for (profile, mut overlay) in report_errors_and_collect_successes(per_profile)? {
        if include_profile {
            render::tag_get_result(&mut overlay, &profile);
        }
        results.push(overlay);
    }
    match output {
        OutputFormat::Json => render::render_json_auto(&results)?,
        OutputFormat::Toon => {
            let toon = toon_encode(&results)
                .map_err(|error| anyhow::anyhow!("TOON encoding failed: {error}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => render::render_get_text(
            &results,
            include_profile,
            "Configuration overlay not found.",
            None::<&dyn Fn(&Value)>,
        )?,
    }
    Ok(())
}

pub async fn run_create(
    targets: &[Arc<ExecutionTarget>],
    from_file: &str,
    output: OutputFormat,
) -> Result<()> {
    let body = read_from_file(from_file)?;
    eprintln!("{}", "Creating configuration overlay...".dimmed());
    let include_profile = targets.len() > 1;
    let per_profile = fan_out(targets, |target| {
        let body = body.clone();
        async move {
            let api = ConfigurationOverlaysApi::new(&target.client);
            Ok(api.create(&body).await?)
        }
    })
    .await;
    render_write_results(
        per_profile,
        include_profile,
        output,
        "Created",
        "configuration overlay",
    )
}

pub async fn run_update(
    targets: &[Arc<ExecutionTarget>],
    id: &str,
    update_mask: &str,
    from_file: &str,
    output: OutputFormat,
) -> Result<()> {
    let body = read_from_file(from_file)?;
    eprintln!(
        "{}",
        format!("Updating configuration overlay {id}...").dimmed()
    );
    let id = id.to_string();
    let update_mask = update_mask.to_string();
    let include_profile = targets.len() > 1;
    let per_profile = fan_out(targets, |target| {
        let body = body.clone();
        let id = id.clone();
        let update_mask = update_mask.clone();
        async move {
            let api = ConfigurationOverlaysApi::new(&target.client);
            Ok(api.update(&id, &update_mask, &body).await?)
        }
    })
    .await;
    render_write_results(
        per_profile,
        include_profile,
        output,
        "Updated",
        "configuration overlay",
    )
}

pub async fn run_archive(targets: &[Arc<ExecutionTarget>], id: &str) -> Result<()> {
    eprintln!(
        "{}",
        format!("Archiving configuration overlay {id}...").dimmed()
    );
    let id = id.to_string();
    let per_profile = fan_out(targets, |target| {
        let id = id.clone();
        async move {
            let api = ConfigurationOverlaysApi::new(&target.client);
            api.archive(&id).await?;
            Ok(())
        }
    })
    .await;
    for (profile, ()) in report_errors_and_collect_successes(per_profile)? {
        eprintln!(
            "{}",
            format!("Configuration overlay archived in profile '{profile}'.").green()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::next_page_command;

    #[test]
    fn continuation_command_keeps_profile_and_page_options() {
        assert_eq!(
            next_page_command("staging profile", true, Some(25), "opaque-token"),
            "cx --profile 'staging profile' configuration-overlays list --include-archived --page-size 25 --page-token 'opaque-token'"
        );
    }
}
