pub mod api;

use std::sync::Arc;

use anyhow::{bail, Result};
use colored::Colorize;
use serde_json::{json, Map, Value};
use toon_format::encode_default as toon_encode;

use crate::config::OutputFormat;
use crate::execution::{fan_out, report_errors_and_collect_successes, ExecutionTarget};
use crate::render;
use api::ConfigurationGroupsApi;

fn read_from_file(path: &str) -> Result<Value> {
    let raw = if path == "-" {
        eprintln!(
            "{}",
            "Reading configuration group definition from stdin...".dimmed()
        );
        use std::io::Read;
        let mut buf = String::new();
        std::io::stdin().read_to_string(&mut buf)?;
        buf
    } else {
        eprintln!(
            "{}",
            format!("Reading configuration group definition from {path}...").dimmed()
        );
        std::fs::read_to_string(path)?
    };
    Ok(serde_json::from_str(&raw)?)
}

fn field_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(value)) => value.clone(),
        Some(Value::Null) | None => String::new(),
        Some(value) => value.to_string(),
    }
}

fn group_row(group: &Value, profile: &str) -> Vec<String> {
    vec![
        profile.to_string(),
        field_text(group.get("id")),
        field_text(group.get("name")),
        field_text(group.get("priorityOrder")),
        field_text(group.pointer("/family/active")),
        field_text(group.get("archived")),
        field_text(group.pointer("/family/version")),
        agent_counts_text(group),
    ]
}

/// One-line agent counts of the family, or "-" when the API returned none
/// (an inactive family has none). Unmanaged agents show only when there are any.
fn agent_counts_text(group: &Value) -> String {
    let Some(counts) = group
        .pointer("/family/agentStatusCounts")
        .and_then(Value::as_object)
    else {
        return "-".to_string();
    };
    counts_text(counts, &["applied", "applying", "failed", "unmanaged"])
}

/// Render `counts` in the order of `keys`: the first key always, the others
/// only when they are not zero.
fn counts_text(counts: &Map<String, Value>, keys: &[&str]) -> String {
    keys.iter()
        .enumerate()
        .filter_map(|(index, key)| {
            let count = field_text(counts.get(*key));
            let count = if count.is_empty() {
                "0"
            } else {
                count.as_str()
            };
            (index == 0 || count != "0").then(|| format!("{count} {}", count_label(key)))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn count_label(key: &str) -> &str {
    match key {
        "inProgress" => "in progress",
        key => key,
    }
}

/// Summary lines (label, value) shown above the JSON of `get`. A line is left
/// out when the API returned nothing for it.
fn summary_lines(group: &Value) -> Vec<(&'static str, String)> {
    let mut lines = vec![
        ("Name", field_text(group.get("name"))),
        ("ID", field_text(group.get("id"))),
        ("Active", field_text(group.pointer("/family/active"))),
    ];
    if group.pointer("/family/agentStatusCounts").is_some() {
        lines.push(("Agents", agent_counts_text(group)));
    }
    if let Some(upgrade) = group.pointer("/family/upgrade").and_then(Value::as_object) {
        let mode = match upgrade.get("batched") {
            Some(batched) => format!(
                "batched, {}% per batch",
                field_text(batched.get("stepPercent"))
            ),
            None => upgrade.keys().next().cloned().unwrap_or_default(),
        };
        lines.push(("Upgrade", mode));
    }
    if let Some(rollout) = group.pointer("/family/rollout").and_then(Value::as_object) {
        let mut text = counts_text(rollout, &["succeeded", "inProgress", "pending", "failed"]);
        let total = field_text(rollout.get("estimatedTotalAgents"));
        if !total.is_empty() {
            text.push_str(&format!(" (of about {total})"));
        }
        lines.push(("Rollout", text));
    }
    if let Some(selector) = group
        .pointer("/family/preset/agentSelectorOverride")
        .and_then(Value::as_object)
        .filter(|selector| !selector.is_empty())
    {
        let text = selector
            .iter()
            .map(|(key, value)| format!("{key}={}", field_text(Some(value))))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(("Agent selector override", text));
    }
    lines.retain(|(_, value)| !value.is_empty());
    lines
}

fn tag_profile(group: &mut Value, include_profile: bool, profile: &str) {
    if include_profile {
        if let Value::Object(object) = group {
            object.insert("profile".to_string(), Value::String(profile.to_string()));
        }
    }
}

fn next_page_command(
    profile: &str,
    include_archived: bool,
    page_size: Option<u16>,
    page_token: &str,
) -> String {
    fn quote(value: &str) -> String {
        format!("'{}'", value.replace('\'', "'\\''"))
    }

    let mut args = vec![
        "cx".to_string(),
        "--profile".to_string(),
        quote(profile),
        "configuration-groups".to_string(),
        "list".to_string(),
    ];
    if include_archived {
        args.push("--include-archived".to_string());
    }
    if let Some(page_size) = page_size {
        args.extend(["--page-size".to_string(), page_size.to_string()]);
    }
    args.extend(["--page-token".to_string(), quote(page_token)]);
    args.join(" ")
}

fn validate_page_token_for_profiles(profile_count: usize, page_token: Option<&str>) -> Result<()> {
    if profile_count > 1 && page_token.is_some() {
        bail!(
            "`--page-token` is profile-specific. Continue with a separate `--profile <name>` command for each profile's token."
        );
    }
    Ok(())
}

pub async fn run_list(
    targets: &[Arc<ExecutionTarget>],
    include_archived: bool,
    page_size: Option<u16>,
    page_token: Option<&str>,
    output: OutputFormat,
) -> Result<()> {
    validate_page_token_for_profiles(targets.len(), page_token)?;
    eprintln!("{}", "Fetching configuration groups...".dimmed());
    let include_profile = targets.len() > 1;
    let page_token = page_token.map(str::to_string);
    let per_profile = fan_out(targets, |target| {
        let page_token = page_token.clone();
        async move {
            let api = ConfigurationGroupsApi::new(&target.client);
            Ok(api
                .list(include_archived, page_size, page_token.as_deref())
                .await?)
        }
    })
    .await;

    let mut all_json = Vec::new();
    let mut all_rows = Vec::new();
    let mut next_page_tokens = Map::new();
    for (profile, response) in report_errors_and_collect_successes(per_profile)? {
        if let Some(token) = response.next_page_token.filter(|token| !token.is_empty()) {
            next_page_tokens.insert(profile.clone(), Value::String(token));
        }
        for mut group in response.groups {
            tag_profile(&mut group, include_profile, &profile);
            all_rows.push(group_row(&group, &profile));
            all_json.push(group);
        }
    }

    if !next_page_tokens.is_empty() {
        eprintln!(
            "{}",
            "More configuration groups are available. Continue separately for each profile, reusing the same --include-archived and --page-size options; next-page tokens are included in JSON and TOON output."
                .yellow()
        );
    }

    match output {
        OutputFormat::Json | OutputFormat::Toon => {
            let mut response = json!({ "groups": all_json });
            if !next_page_tokens.is_empty() {
                response["next_page_tokens"] = Value::Object(next_page_tokens);
            }
            if output == OutputFormat::Json {
                render::render_json_auto(&[response])?;
            } else {
                let toon = toon_encode(&response)
                    .map_err(|error| anyhow::anyhow!("TOON encoding failed: {error}"))?;
                println!("{toon}");
            }
        }
        OutputFormat::Text => {
            if all_rows.is_empty() {
                render::print_no_results("No configuration groups found.");
                return Ok(());
            }
            render::render_table(
                &[
                    "ID", "Name", "Priority", "Active", "Archived", "Version", "Agents",
                ],
                all_rows,
                include_profile,
            );
            for (profile, token) in next_page_tokens {
                let token = token
                    .as_str()
                    .expect("next-page tokens are stored as strings");
                eprintln!(
                    "{}",
                    format!(
                        "Next page for profile '{profile}': {}",
                        next_page_command(&profile, include_archived, page_size, token)
                    )
                    .dimmed()
                );
            }
        }
    }
    Ok(())
}

pub async fn run_get(
    targets: &[Arc<ExecutionTarget>],
    id: &str,
    include_archived: bool,
    output: OutputFormat,
) -> Result<()> {
    eprintln!(
        "{}",
        format!("Fetching configuration group {id}...").dimmed()
    );
    let include_profile = targets.len() > 1;
    let id = id.to_string();
    let per_profile = fan_out(targets, |target| {
        let id = id.clone();
        async move {
            let api = ConfigurationGroupsApi::new(&target.client);
            Ok(api.get(&id, include_archived).await?)
        }
    })
    .await;

    let mut results = Vec::new();
    for (profile, mut group) in report_errors_and_collect_successes(per_profile)? {
        if include_profile {
            render::tag_get_result(&mut group, &profile);
        }
        results.push(group);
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
            "Configuration group not found.",
            Some(&|group| {
                for (label, value) in summary_lines(group) {
                    println!("{}: {value}", label.bold());
                }
            }),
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
    eprintln!("{}", "Creating configuration group...".dimmed());
    let include_profile = targets.len() > 1;
    let per_profile = fan_out(targets, |target| {
        let body = body.clone();
        async move {
            let api = ConfigurationGroupsApi::new(&target.client);
            Ok(api.create(&body).await?)
        }
    })
    .await;
    collect_write_results(
        per_profile,
        include_profile,
        output,
        "Created",
        "configuration group",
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
        format!("Updating configuration group {id}...").dimmed()
    );
    let id = id.to_string();
    let update_mask = update_mask.to_string();
    let include_profile = targets.len() > 1;
    let per_profile = fan_out(targets, |target| {
        let body = body.clone();
        let id = id.clone();
        let update_mask = update_mask.clone();
        async move {
            let api = ConfigurationGroupsApi::new(&target.client);
            Ok(api.update(&id, &update_mask, &body).await?)
        }
    })
    .await;
    collect_write_results(
        per_profile,
        include_profile,
        output,
        "Updated",
        "configuration group",
    )
}

fn collect_write_results(
    per_profile: Vec<(String, Result<Value>)>,
    include_profile: bool,
    output: OutputFormat,
    verb: &str,
    kind: &str,
) -> Result<()> {
    let mut results = Vec::new();
    for (profile, mut value) in report_errors_and_collect_successes(per_profile)? {
        let name = value.get("name").and_then(Value::as_str);
        let id = value.get("id").and_then(Value::as_str);
        render::print_created(verb, kind, name, id, &profile);
        tag_profile(&mut value, include_profile, &profile);
        results.push(value);
    }
    match output {
        OutputFormat::Json => render::render_json_auto(&results)?,
        OutputFormat::Toon => {
            let toon = toon_encode(&results)
                .map_err(|error| anyhow::anyhow!("TOON encoding failed: {error}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => {}
    }
    Ok(())
}

pub async fn run_archive(targets: &[Arc<ExecutionTarget>], id: &str) -> Result<()> {
    eprintln!(
        "{}",
        format!("Archiving configuration group {id}...").dimmed()
    );
    let id = id.to_string();
    let per_profile = fan_out(targets, |target| {
        let id = id.clone();
        async move {
            let api = ConfigurationGroupsApi::new(&target.client);
            api.archive(&id).await?;
            Ok(())
        }
    })
    .await;
    for (profile, ()) in report_errors_and_collect_successes(per_profile)? {
        eprintln!(
            "{}",
            format!("Configuration group archived in profile '{profile}'.").green()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        agent_counts_text, group_row, next_page_command, summary_lines,
        validate_page_token_for_profiles,
    };
    use serde_json::json;

    fn counts(applying: &str, failed: &str, applied: &str, unmanaged: &str) -> serde_json::Value {
        json!({"family": {"agentStatusCounts": {
            "applying": applying, "failed": failed, "applied": applied, "unmanaged": unmanaged
        }}})
    }

    #[test]
    fn agent_counts_show_applied_and_every_nonzero_status() {
        assert_eq!(
            agent_counts_text(&counts("3", "1", "46", "2")),
            "46 applied, 3 applying, 1 failed, 2 unmanaged"
        );
        assert_eq!(
            agent_counts_text(&counts("0", "1", "0", "0")),
            "0 applied, 1 failed"
        );
        assert_eq!(agent_counts_text(&counts("0", "0", "0", "0")), "0 applied");
    }

    #[test]
    fn agent_counts_are_a_dash_when_the_api_returns_none() {
        assert_eq!(
            agent_counts_text(&json!({"family": {"active": false}})),
            "-"
        );
        assert_eq!(agent_counts_text(&json!({})), "-");
        assert_eq!(group_row(&json!({"id": "g"}), "p").last().unwrap(), "-");
    }

    #[test]
    fn summary_shows_upgrade_rollout_counts_and_selector_override() {
        let group = json!({
            "id": "group-1",
            "name": "Production",
            "family": {
                "active": true,
                "agentStatusCounts": {"applying": "0", "failed": "0", "applied": "48", "unmanaged": "0"},
                "upgrade": {"batched": {"stepPercent": 25}},
                "rollout": {"estimatedTotalAgents": "100", "pending": "40", "inProgress": "10", "succeeded": "48", "failed": "2"},
                "preset": {"agentSelectorOverride": {"cx.cluster.name": "eu2", "team": "a"}}
            }
        });
        let expected = [
            ("Name", "Production"),
            ("ID", "group-1"),
            ("Active", "true"),
            ("Agents", "48 applied"),
            ("Upgrade", "batched, 25% per batch"),
            (
                "Rollout",
                "48 succeeded, 10 in progress, 40 pending, 2 failed (of about 100)",
            ),
            ("Agent selector override", "cx.cluster.name=eu2, team=a"),
        ];
        assert_eq!(
            summary_lines(&group),
            expected.map(|(label, value)| (label, value.to_string()))
        );
    }

    #[test]
    fn summary_leaves_out_what_the_api_did_not_set() {
        // The API returns an empty map when a preset has no override.
        let group = json!({
            "id": "group-1",
            "name": "Production",
            "family": {
                "active": false,
                "upgrade": {"simple": {}},
                "preset": {"agentSelectorOverride": {}}
            }
        });
        let labels: Vec<_> = summary_lines(&group).into_iter().collect();
        assert_eq!(
            labels,
            [
                ("Name", "Production".to_string()),
                ("ID", "group-1".to_string()),
                ("Active", "false".to_string()),
                ("Upgrade", "simple".to_string()),
            ]
        );
    }

    #[test]
    fn continuation_command_keeps_profile_and_page_options() {
        assert_eq!(
            next_page_command("staging profile", true, Some(25), "opaque-token"),
            "cx --profile 'staging profile' configuration-groups list --include-archived --page-size 25 --page-token 'opaque-token'"
        );
    }

    #[test]
    fn page_token_is_rejected_for_multi_profile_lists() {
        let error = validate_page_token_for_profiles(2, Some("profile-a-token")).unwrap_err();
        assert!(error.to_string().contains("profile-specific"));
        assert!(validate_page_token_for_profiles(1, Some("token")).is_ok());
        assert!(validate_page_token_for_profiles(2, None).is_ok());
    }
}
