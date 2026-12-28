//! Shared pieces of the commands that list one page per profile with a
//! `--page-token`, and that write one resource per profile.

use anyhow::{bail, Result};
use colored::Colorize;
use serde_json::{json, Map, Value};
use toon_format::encode_default as toon_encode;

use crate::config::OutputFormat;
use crate::execution::report_errors_and_collect_successes;
use crate::render;

/// A JSON field as table text: a string as it is, nothing for a missing field.
pub fn field_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(value)) => value.clone(),
        Some(Value::Null) | None => String::new(),
        Some(value) => value.to_string(),
    }
}

/// Adds the `profile` key to a JSON object when several profiles are merged.
pub fn tag_profile(value: &mut Value, include_profile: bool, profile: &str) {
    if include_profile {
        if let Value::Object(object) = value {
            object.insert("profile".to_string(), Value::String(profile.to_string()));
        }
    }
}

/// Quotes a value for a POSIX shell.
pub fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// A page token belongs to one profile, so it cannot go to several.
pub fn validate_page_token_for_profiles(
    profile_count: usize,
    page_token: Option<&str>,
) -> Result<()> {
    if profile_count > 1 && page_token.is_some() {
        bail!(
            "`--page-token` is profile-specific. Continue with a separate `--profile <name>` command for each profile's token."
        );
    }
    Ok(())
}

/// The command that fetches the next page: `cx --profile <profile> <command>
/// <options> [--page-size N] --page-token <token>`. `options` are the list's
/// own flags, already quoted.
pub fn next_page_command(
    profile: &str,
    command: &[&str],
    options: Vec<String>,
    page_size: Option<u16>,
    page_token: &str,
) -> String {
    let mut args = vec![
        "cx".to_string(),
        "--profile".to_string(),
        shell_quote(profile),
    ];
    args.extend(command.iter().map(|part| part.to_string()));
    args.extend(options);
    if let Some(page_size) = page_size {
        args.extend(["--page-size".to_string(), page_size.to_string()]);
    }
    args.extend(["--page-token".to_string(), shell_quote(page_token)]);
    args.join(" ")
}

/// One profile's page of a list.
pub struct Page {
    pub profile: String,
    pub items: Vec<Value>,
    pub next_page_token: Option<String>,
}

/// How one list command names and shows its items.
pub struct PagedList<'a> {
    /// The key of the items in JSON and TOON output, e.g. `rules`.
    pub key: &'a str,
    /// The items in plural, e.g. `health rules`.
    pub noun: &'a str,
    /// The options the next-page command must repeat, e.g. `filter and --page-size`.
    pub repeated_options: &'a str,
    /// The table headers, without the profile column.
    pub headers: &'a [&'a str],
}

/// Prints the pages of a list in the chosen format. `row` builds the table
/// row of one item, and `next_page` the command for a profile and its token.
pub fn render_paged_list(
    list: &PagedList,
    pages: Vec<Page>,
    include_profile: bool,
    output: OutputFormat,
    row: impl Fn(&Value, &str) -> Vec<String>,
    next_page: impl Fn(&str, &str) -> String,
) -> Result<()> {
    let mut all_json = Vec::new();
    let mut all_rows = Vec::new();
    let mut next_page_tokens = Map::new();
    for page in pages {
        if let Some(token) = page.next_page_token.filter(|token| !token.is_empty()) {
            next_page_tokens.insert(page.profile.clone(), Value::String(token));
        }
        for mut item in page.items {
            tag_profile(&mut item, include_profile, &page.profile);
            all_rows.push(row(&item, &page.profile));
            all_json.push(item);
        }
    }

    if !next_page_tokens.is_empty() {
        eprintln!(
            "{}",
            format!(
                "More {} are available. Continue separately for each profile, reusing the same {} options; next-page tokens are included in JSON and TOON output.",
                list.noun, list.repeated_options
            )
            .yellow()
        );
    }

    match output {
        OutputFormat::Json | OutputFormat::Toon => {
            let mut response = json!({ list.key: all_json });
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
                render::print_no_results(&format!("No {} found.", list.noun));
                return Ok(());
            }
            render::render_table(list.headers, all_rows, include_profile);
            for (profile, token) in next_page_tokens {
                let token = token
                    .as_str()
                    .expect("next-page tokens are stored as strings");
                eprintln!(
                    "{}",
                    format!(
                        "Next page for profile '{profile}': {}",
                        next_page(&profile, token)
                    )
                    .dimmed()
                );
            }
        }
    }
    Ok(())
}

/// Reports what each profile wrote, and prints the stored resources in JSON
/// or TOON. `verb` and `kind` make the line, e.g. `Created health rule`.
pub fn render_write_results(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_text_shows_strings_plain_and_nothing_for_a_missing_field() {
        assert_eq!(field_text(Some(&json!("prod"))), "prod");
        assert_eq!(field_text(Some(&json!(true))), "true");
        assert_eq!(field_text(Some(&json!(3))), "3");
        assert_eq!(field_text(Some(&Value::Null)), "");
        assert_eq!(field_text(None), "");
    }

    #[test]
    fn tag_profile_adds_the_key_only_for_several_profiles() {
        let mut tagged = json!({"id": "1"});
        tag_profile(&mut tagged, true, "prod");
        assert_eq!(tagged, json!({"id": "1", "profile": "prod"}));

        let mut untagged = json!({"id": "1"});
        tag_profile(&mut untagged, false, "prod");
        assert_eq!(untagged, json!({"id": "1"}));
    }

    #[test]
    fn next_page_command_quotes_the_profile_and_the_token() {
        assert_eq!(
            next_page_command(
                "it's staging",
                &["things", "list"],
                vec!["--all".to_string()],
                Some(25),
                "opaque-token"
            ),
            "cx --profile 'it'\\''s staging' things list --all --page-size 25 --page-token 'opaque-token'"
        );
        assert_eq!(
            next_page_command("default", &["things", "list"], Vec::new(), None, "t"),
            "cx --profile 'default' things list --page-token 't'"
        );
    }

    #[test]
    fn page_token_is_rejected_for_several_profiles() {
        let error = validate_page_token_for_profiles(2, Some("profile-a-token")).unwrap_err();
        assert!(error.to_string().contains("profile-specific"));
        assert!(validate_page_token_for_profiles(1, Some("token")).is_ok());
        assert!(validate_page_token_for_profiles(2, None).is_ok());
    }
}
