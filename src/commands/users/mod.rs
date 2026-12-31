pub mod api;

use std::sync::Arc;

use anyhow::Result;
use colored::Colorize;
use serde_json::{json, Value};
use toon_format::encode_default as toon_encode;

use crate::config::OutputFormat;
use crate::execution::{fan_out, report_errors_and_collect_successes, ExecutionTarget};
use crate::render;
use api::{User, UsersApi};

fn user_to_json(user: &User, include_profile: bool, profile: &str) -> Value {
    let mut v = json!({
        "user_id": user.user_id,
        "user_account_id": user.user_account_id,
        "name": user.display_name(),
        "email": user.display_username(),
        "status": user.display_status(),
        "group_ids": user.group_ids,
    });
    if include_profile {
        if let Value::Object(ref mut m) = v {
            m.insert("profile".to_string(), Value::String(profile.to_string()));
        }
    }
    v
}

fn read_from_file(path: &str) -> Result<Value> {
    let raw = if path == "-" {
        eprintln!("{}", "Reading user definition from stdin...".dimmed());
        use std::io::Read;
        let mut buf = String::new();
        std::io::stdin().read_to_string(&mut buf)?;
        buf
    } else {
        eprintln!(
            "{}",
            format!("Reading user definition from {path}...").dimmed()
        );
        std::fs::read_to_string(path)?
    };
    Ok(serde_json::from_str(&raw)?)
}

/// Case-insensitive substring match on the user's name or email.
/// `query_lower` must already be lowercase. Uses the raw fields, not the
/// `display_*` helpers, whose "-" placeholder would match `--query -`.
fn matches_query(user: &User, query_lower: &str) -> bool {
    let name = format!(
        "{} {}",
        user.first_name.as_deref().unwrap_or(""),
        user.last_name.as_deref().unwrap_or("")
    );
    [name.trim(), user.username.as_deref().unwrap_or("")]
        .iter()
        .any(|field| field.to_lowercase().contains(query_lower))
}

/// `--query` is filtered here, not by the API: the endpoint has no
/// substring search (its `username` param is an exact email match), so a
/// query walks every page, like `--all`.
pub async fn run_search(
    targets: &[Arc<ExecutionTarget>],
    query: Option<&str>,
    status: Option<&str>,
    page_size: Option<u32>,
    page_token: Option<&str>,
    all: bool,
    output: OutputFormat,
) -> Result<()> {
    eprintln!("{}", "Searching users...".dimmed());
    let include_profile = targets.len() > 1;

    let query_lower = query.map(str::to_lowercase);
    let walk_all = all || query.is_some();
    // pageSize is required — the server returns an empty list without it.
    let page_size = page_size.unwrap_or(api::MAX_PAGE_SIZE).to_string();
    let status = status.map(String::from);
    let page_token = page_token.map(String::from);

    let per_profile = fan_out(targets, |t| {
        let page_size = page_size.clone();
        let status = status.clone();
        let page_token = page_token.clone();
        async move {
            let api = UsersApi::new(&t.client);
            let team_id = crate::identity::resolve_team_id(&t.client).await?;
            let mut params = vec![("pageSize", page_size.as_str())];
            if let Some(ref s) = status {
                params.push(("status", s.as_str()));
            }
            if walk_all {
                return Ok((api.search_all(&team_id, &params).await?, None));
            }
            if let Some(ref pt) = page_token {
                params.push(("pageToken", pt.as_str()));
            }
            let resp = api.search_with_params(&team_id, &params).await?;
            Ok((resp.users, resp.next_page_token))
        }
    })
    .await;

    let mut all_json: Vec<Value> = Vec::new();
    let mut all_items: Vec<(String, User)> = Vec::new();
    for (profile, (users, next_page_token)) in report_errors_and_collect_successes(per_profile)? {
        let users: Vec<User> = users
            .into_iter()
            .filter(|u| query_lower.as_deref().is_none_or(|q| matches_query(u, q)))
            .collect();
        // The API omits nextPageToken on the last page.
        if let Some(next) = next_page_token {
            let scope = if include_profile {
                format!("[{profile}] ")
            } else {
                String::new()
            };
            eprintln!(
                "{}",
                format!(
                    "{scope}More users are available: rerun with --page-token {next}, or use --all."
                )
                .dimmed()
            );
        }
        // One static team-members page link per profile - printed to stderr
        // only. Not embedded in -o json/-o agents: unlike other list
        // commands, this link isn't any individual user's own link, so
        // tagging one arbitrary row with it is misleading rather than
        // helpful. Skip printing entirely when the profile's result is
        // empty, since there's nothing to view.
        if !users.is_empty() {
            crate::execution::emit_console_link_for_profile(targets, &profile, |b| {
                crate::console_url::iam_users_url(b)
            })
            .await;
        }
        for user in users {
            let user_json = user_to_json(&user, include_profile, &profile);
            all_json.push(user_json);
            all_items.push((profile.clone(), user));
        }
    }

    match output {
        OutputFormat::Json => render::render_json(&all_json)?,
        OutputFormat::Toon => {
            // A list in a row makes TOON print every field of every user on
            // its own line, which doubles the output. One cell keeps the table.
            for (row, (_, user)) in all_json.iter_mut().zip(&all_items) {
                row["group_ids"] = json!(user.joined_group_ids());
            }
            let toon =
                toon_encode(&all_json).map_err(|e| anyhow::anyhow!("TOON encoding failed: {e}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => {
            if all_items.is_empty() {
                render::print_no_results("No users found.");
                return Ok(());
            }
            let rows: Vec<Vec<String>> = all_items
                .iter()
                .map(|(profile, user)| {
                    vec![
                        profile.clone(),
                        user.user_id.clone().unwrap_or_default(),
                        user.display_name(),
                        user.display_username().to_string(),
                        String::new(), // Role not available in search response
                        user.display_status().to_string(),
                        user.display_group_ids(),
                    ]
                })
                .collect();
            render::render_table(
                &["User ID", "Name", "Email", "Role", "Status", "Group IDs"],
                rows,
                include_profile,
            );
        }
    }
    Ok(())
}

pub async fn run_get(
    targets: &[Arc<ExecutionTarget>],
    user_id: &str,
    output: OutputFormat,
) -> Result<()> {
    eprintln!("{}", format!("Fetching user {user_id}...").dimmed());
    let include_profile = targets.len() > 1;
    let user_id = user_id.to_string();

    let per_profile = fan_out(targets, |t| {
        let user_id = user_id.clone();
        async move {
            let api = UsersApi::new(&t.client);
            let team_id = crate::identity::resolve_team_id(&t.client).await?;
            let team_id = team_id.as_str();
            Ok(api.get(team_id, &user_id).await?)
        }
    })
    .await;

    let mut all_results: Vec<Value> = Vec::new();
    for (profile, mut val) in report_errors_and_collect_successes(per_profile)? {
        if include_profile {
            render::tag_get_result(&mut val, &profile);
        }
        crate::execution::emit_console_link_for_profile(targets, &profile, |b| {
            crate::console_url::iam_users_url(b)
        })
        .await;
        all_results.push(val);
    }

    match output {
        OutputFormat::Json => render::render_json_auto(&all_results)?,
        OutputFormat::Toon => {
            let toon = toon_encode(&all_results)
                .map_err(|e| anyhow::anyhow!("TOON encoding failed: {e}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => {
            render::render_get_text(
                &all_results,
                include_profile,
                "User not found.",
                None::<&dyn Fn(&Value)>,
            )?;
        }
    }
    Ok(())
}

pub async fn run_create(
    targets: &[Arc<ExecutionTarget>],
    from_file: &str,
    output: OutputFormat,
) -> Result<()> {
    let body = read_from_file(from_file)?;
    eprintln!("{}", "Creating user(s)...".dimmed());

    let per_profile = fan_out(targets, |t| {
        let body = body.clone();
        async move {
            let api = UsersApi::new(&t.client);
            let team_id = crate::identity::resolve_team_id(&t.client).await?;
            let team_id = team_id.as_str();
            api.create(team_id, &body).await?;
            Ok(())
        }
    })
    .await;

    for (profile, ()) in report_errors_and_collect_successes(per_profile)? {
        eprintln!(
            "{}",
            format!("Created user(s) in profile '{profile}'.").green()
        );
        crate::execution::emit_console_link_for_profile(targets, &profile, |b| {
            crate::console_url::iam_users_url(b)
        })
        .await;
    }

    match output {
        OutputFormat::Json | OutputFormat::Toon | OutputFormat::Text => {}
    }
    Ok(())
}

pub async fn run_update(
    targets: &[Arc<ExecutionTarget>],
    from_file: &str,
    output: OutputFormat,
) -> Result<()> {
    let body = read_from_file(from_file)?;
    eprintln!("{}", "Updating user(s)...".dimmed());

    let per_profile = fan_out(targets, |t| {
        let body = body.clone();
        async move {
            let api = UsersApi::new(&t.client);
            let team_id = crate::identity::resolve_team_id(&t.client).await?;
            let team_id = team_id.as_str();
            Ok(api.update(team_id, &body).await?)
        }
    })
    .await;

    let mut all_results: Vec<Value> = Vec::new();
    for (profile, resp) in report_errors_and_collect_successes(per_profile)? {
        eprintln!(
            "{}",
            format!(
                "Updated {} user(s) in profile '{profile}'.",
                resp.user_account_ids.len()
            )
            .green()
        );
        let mut v = json!({ "user_account_ids": resp.user_account_ids });
        if targets.len() > 1 {
            if let Value::Object(ref mut m) = v {
                m.insert("profile".to_string(), Value::String(profile.to_string()));
            }
        }
        crate::execution::emit_console_link_for_profile(
            targets,
            &profile,
            crate::console_url::iam_users_url,
        )
        .await;
        all_results.push(v);
    }

    match output {
        OutputFormat::Json => render::render_json_auto(&all_results)?,
        OutputFormat::Toon => {
            let toon = toon_encode(&all_results)
                .map_err(|e| anyhow::anyhow!("TOON encoding failed: {e}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => {}
    }
    Ok(())
}

pub async fn run_set_status(
    targets: &[Arc<ExecutionTarget>],
    user_ids: &[String],
    status: &str,
) -> Result<()> {
    eprintln!(
        "{}",
        format!(
            "Setting status '{}' for {} user(s)...",
            status,
            user_ids.len()
        )
        .dimmed()
    );
    let body = json!({ "userAccountIds": user_ids, "status": status });

    let per_profile = fan_out(targets, |t| {
        let body = body.clone();
        async move {
            let api = UsersApi::new(&t.client);
            let team_id = crate::identity::resolve_team_id(&t.client).await?;
            let team_id = team_id.as_str();
            api.update_statuses(team_id, &body).await?;
            Ok(())
        }
    })
    .await;
    for (profile, ()) in report_errors_and_collect_successes(per_profile)? {
        eprintln!(
            "{}",
            format!("Updated user status in profile '{profile}'.").green()
        );
        crate::execution::emit_console_link_for_profile(targets, &profile, |b| {
            crate::console_url::iam_users_url(b)
        })
        .await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_matches_name_or_email_ignoring_case() {
        let user: User = serde_json::from_value(json!({
            "username": "aviv@example.com",
            "firstName": "Aviv",
            "lastName": "Gold"
        }))
        .unwrap();
        assert!(matches_query(&user, "aviv g"));
        assert!(matches_query(&user, "gold"));
        assert!(matches_query(&user, "@example"));
        assert!(!matches_query(&user, "zzzz"));

        // A user with no name must not match the "-" display placeholder.
        let nameless: User = serde_json::from_value(json!({ "username": "a@b.c" })).unwrap();
        assert!(!matches_query(&nameless, "-"));
    }
}
