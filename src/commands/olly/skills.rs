//! `cx olly skills`: the skills Olly itself loads in chats. These are stored
//! in Olly; they are not the cx agent skills that `cx skills install` puts on
//! disk for a coding agent.

use std::collections::BTreeMap;
use std::io::Read;
use std::sync::Arc;

use anyhow::{bail, Context, Result};
use colored::Colorize;
use serde_json::Value;

use super::api::{Scope, SkillFields};
use super::{enabled, one_line_cut, single_api, str_field};
use crate::config::OutputFormat;
use crate::error::CxError;
use crate::execution::ExecutionTarget;
use crate::render;
use crate::spill::{maybe_spill, SpillOutcome};

// Olly's limits, counted in characters (`common/schemas/skills_schema.py`).
const NAME_MAX_CHARS: usize = 64;
const DESCRIPTION_MAX_CHARS: usize = 1_200;
const CONTENT_MAX_CHARS: usize = 40_960;

/// Which kind of update ran. A 403 on a team skill means an extension's
/// skill only when the update changes a field.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Write {
    /// `update` with at least one of name, description, content and manual.
    Edit,
    /// `enable` or `disable`.
    Toggle,
}

/// The text of `flag`'s file. `-` reads it from stdin.
fn read_input(flag: &str, path: &str) -> Result<String> {
    if path == "-" {
        let mut buf = String::new();
        std::io::stdin().read_to_string(&mut buf)?;
        return Ok(buf);
    }
    std::fs::read_to_string(path).with_context(|| format!("Cannot read {flag} '{path}'"))
}

/// The content of `--content-file`, sent as it is in the file, so the skill
/// reads back exactly as written.
fn read_skill_content(path: &str) -> Result<String> {
    let content = read_input("--content-file", path)?;
    if split_frontmatter(&content).is_some() {
        bail!(
            "--content-file '{path}' starts with a frontmatter block. Pass the file with \
             --skill-file to take the name and description from the block, or remove the \
             block and pass them as --name and --description."
        );
    }
    Ok(content)
}

/// The text fields of a skill, from the flags or from an agent `SKILL.md`.
#[derive(Debug, PartialEq, Eq)]
pub struct SkillInput {
    pub name: Option<String>,
    pub description: Option<String>,
    pub content: Option<String>,
}

/// The fields for `create` and `update`, checked against Olly's limits.
/// `--name` and `--description` win over the frontmatter of `--skill-file`.
pub fn skill_input(
    name: Option<String>,
    description: Option<String>,
    content_file: Option<&str>,
    skill_file: Option<&str>,
) -> Result<SkillInput> {
    let Some(path) = skill_file else {
        let content = content_file.map(read_skill_content).transpose()?;
        check_skill_fields(name.as_deref(), description.as_deref(), content.as_deref())?;
        return Ok(SkillInput {
            name,
            description,
            content,
        });
    };
    let file = read_skill_file(path)?;
    let input = SkillInput {
        name: name.or(file.name),
        description: description.or(file.description),
        content: file.content,
    };
    check_skill_fields(
        input.name.as_deref(),
        input.description.as_deref(),
        input.content.as_deref(),
    )
    .with_context(|| format!("Cannot use --skill-file '{path}'"))?;
    Ok(input)
}

/// Read `--skill-file`: the name and description come from the frontmatter and
/// the content is the body. A frontmatter field Olly cannot store is an error,
/// so nothing is dropped silently; `metadata` only warns.
fn read_skill_file(path: &str) -> Result<SkillInput> {
    let text = read_input("--skill-file", path)?;
    let (file, has_metadata) =
        parse_skill_file(&text).with_context(|| format!("Cannot use --skill-file '{path}'"))?;
    if has_metadata {
        eprintln!(
            "{}",
            "Warning: `metadata` in the frontmatter is not uploaded. Olly has no field for it."
                .yellow()
        );
    }
    Ok(file)
}

fn parse_skill_file(text: &str) -> Result<(SkillInput, bool)> {
    let Some((block, body)) = split_frontmatter(text) else {
        bail!(
            "it does not start with a frontmatter block (`---` lines around `name` and \
             `description`). For plain content use --content-file with --name and --description."
        );
    };
    let mut fields: BTreeMap<String, serde_yaml::Value> =
        serde_yaml::from_str(block).context("the frontmatter is not valid YAML")?;
    let mut text_field = |key: &str| match fields.remove(key) {
        None => Ok(None),
        Some(serde_yaml::Value::String(value)) => Ok(Some(value.trim().to_string())),
        Some(_) => bail!("`{key}` in the frontmatter is not text. Put it in quotes."),
    };
    let name = text_field("name")?;
    let description = text_field("description")?;
    let has_metadata = fields.remove("metadata").is_some();
    if !fields.is_empty() {
        let unsupported: Vec<String> = fields.keys().map(|key| format!("`{key}`")).collect();
        bail!(
            "the frontmatter has fields Olly does not support: {}. Only `name` and \
             `description` are uploaded. Remove the others from the file.",
            unsupported.join(", ")
        );
    }
    let file = SkillInput {
        name,
        description,
        content: Some(body.trim_start().to_string()),
    };
    Ok((file, has_metadata))
}

/// Split a text whose first line is `---`, closed by a later `---` line, into
/// the block between the two lines and the text after them.
fn split_frontmatter(text: &str) -> Option<(&str, &str)> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.split_inclusive('\n');
    let start = lines.next().filter(|l| l.trim_end() == "---")?.len();
    let mut end = start;
    for line in lines {
        if line.trim_end() == "---" {
            return Some((&text[start..end], &text[end + line.len()..]));
        }
        end += line.len();
    }
    None
}

/// Check the fields against Olly's limits before any request, so a field that
/// is too long fails here with its name and limit and not as a 422.
fn check_skill_fields(
    name: Option<&str>,
    description: Option<&str>,
    content: Option<&str>,
) -> Result<()> {
    if let Some(name) = name {
        // Olly trims the name and joins runs of spaces before it checks the
        // characters, so the hyphen rule applies to the trimmed name.
        let trimmed = name.trim_matches(' ');
        let chars = name.chars().count();
        if trimmed.is_empty() {
            bail!("--name is empty. A skill name has 1 to {NAME_MAX_CHARS} characters.");
        }
        if chars > NAME_MAX_CHARS {
            bail!("--name is too long: {chars} characters. The limit is {NAME_MAX_CHARS}.");
        }
        if !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == ' ')
        {
            bail!(
                "--name '{name}' is invalid. A skill name may contain only \
                 letters (a-z, A-Z), digits, hyphens and spaces."
            );
        }
        if trimmed.starts_with('-') || trimmed.ends_with('-') {
            bail!("--name '{name}' is invalid. A skill name must not start or end with a hyphen.");
        }
    }
    if let Some(description) = description {
        let chars = description.chars().count();
        if chars == 0 {
            bail!(
                "--description is empty. A skill description has 1 to \
                 {DESCRIPTION_MAX_CHARS} characters."
            );
        }
        if chars > DESCRIPTION_MAX_CHARS {
            bail!(
                "--description is too long: {chars} characters. \
                 The limit is {DESCRIPTION_MAX_CHARS}."
            );
        }
    }
    if let Some(content) = content {
        let chars = content.chars().count();
        if content.trim().is_empty() {
            bail!(
                "The skill content is blank. \
                 It needs 1 to {CONTENT_MAX_CHARS} characters."
            );
        }
        if chars > CONTENT_MAX_CHARS {
            bail!(
                "The skill content is too long: {chars} characters. \
                 The limit is {CONTENT_MAX_CHARS}."
            );
        }
    }
    Ok(())
}

/// Turn the API's generic answers into ones that say what to do.
/// `skill_id` is the ID the command acted on (`get`, `update`, `enable`,
/// `disable` and `delete`).
///
/// - 403 for a team API key on personal skills: see
///   [`super::explain_personal_key`].
/// - 409 "Resource already exists": the name is taken. Olly's quota answer is
///   also a 409, but with its own text, which is passed on as it is.
/// - 404 "Resource not found" for an ID: Olly looks the ID up only in the
///   scope of the call, so the skill may be in the other scope.
/// - 403 "Access denied" when editing a team skill: an extension's skill can
///   only be turned on or off, or deleted.
fn explain(scope: Scope, write: Option<Write>, skill_id: Option<&str>, err: CxError) -> CxError {
    let kind = scope.label();
    match (skill_id, err) {
        (
            _,
            CxError::Api {
                status: 409,
                message,
            },
        ) if message == "Resource already exists" => CxError::Api {
            status: 409,
            message: format!(
                "A {kind} skill with this name already exists (names are compared \
                 without case, and a space counts as a hyphen)."
            ),
        },
        (
            Some(id),
            CxError::Api {
                status: 404,
                message,
            },
        ) if message == "Resource not found" => {
            let hint = match scope {
                Scope::Personal => format!(
                    "If it is a team skill, pass --team (check with `cx olly skills get {id} --team`)."
                ),
                Scope::Team => format!(
                    "If it is a personal skill, leave out --team (check with `cx olly skills get {id}`)."
                ),
            };
            CxError::Api {
                status: 404,
                message: format!("No {kind} Olly skill has ID {id}. {hint}"),
            }
        }
        (_, CxError::Permission(detail))
            if write == Some(Write::Edit) && scope == Scope::Team && detail == "Access denied" =>
        {
            CxError::Permission(format!(
                "{detail}\nIf this skill is managed by a Coralogix Extension (it has an \
                 extension_id in `cx olly skills list --team -o json | jq '.[] | {{id, name, \
                 extension_id}}'`), it can only be enabled, disabled or deleted. Copy it to a \
                 new skill to change it."
            ))
        }
        (_, err) => super::explain_personal_key(scope, "skills", err),
    }
}

/// After a write, JSON and TOON get the skill the API returned. Text mode has
/// already printed the status line.
fn render_written(skill: Value, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Text => Ok(()),
        OutputFormat::Json => render::render_json_auto(&[skill]),
        OutputFormat::Toon => render::render_toon(&[skill]),
    }
}

pub async fn run_skills_list(
    targets: &[Arc<ExecutionTarget>],
    scope: Scope,
    include_content: bool,
    output: OutputFormat,
    max_direct: Option<usize>,
    temp_dir: &str,
) -> Result<()> {
    let api = single_api(targets)?;
    eprintln!(
        "{}",
        format!("Fetching {} Olly skills...", scope.label()).dimmed()
    );
    let mut skills = api
        .list_skills(scope)
        .await
        .map_err(|e| explain(scope, None, None, e))?;
    if !include_content {
        // The API has no parameter for this, so the content is dropped here.
        for skill in &mut skills {
            if let Some(fields) = skill.as_object_mut() {
                fields.remove("content");
            }
        }
    }

    match output {
        OutputFormat::Json => render::render_json(&skills)?,
        // With --include-content the list can pass 1 MB.
        // TOON output goes to an agent's context, so it spills to a file over
        // the size limit. JSON stays on stdout, where it is piped to `jq`.
        OutputFormat::Toon => match maybe_spill(&skills, max_direct, temp_dir)? {
            SpillOutcome::Spilled { path, count } => println!(
                "{count} {} Olly skills are too large to print. Written to: {}",
                scope.label(),
                path.display()
            ),
            SpillOutcome::Direct(_) => render::render_toon(&skills)?,
        },
        OutputFormat::Text => {
            if skills.is_empty() {
                render::print_no_results(&format!("No {} Olly skills found.", scope.label()));
                return Ok(());
            }
            let rows = skills
                .iter()
                .map(|skill| {
                    // `render_table` expects the profile name first and drops
                    // it for a single profile.
                    vec![
                        String::new(),
                        str_field(skill, "id").to_string(),
                        str_field(skill, "name").to_string(),
                        enabled(skill),
                        str_field(skill, "created_at").to_string(),
                        one_line_cut(str_field(skill, "description")),
                    ]
                })
                .collect();
            render::render_table(
                &["ID", "NAME", "ENABLED", "CREATED", "DESCRIPTION"],
                rows,
                false,
            );
        }
    }
    Ok(())
}

/// Print one skill with its full content.
pub async fn run_skills_get(
    targets: &[Arc<ExecutionTarget>],
    scope: Scope,
    skill_id: &str,
    output: OutputFormat,
) -> Result<()> {
    let skill = single_api(targets)?
        .get_skill(scope, skill_id)
        .await
        .map_err(|e| explain(scope, None, Some(skill_id), e))?;
    match output {
        OutputFormat::Json => render::render_json_auto(&[skill]),
        OutputFormat::Toon => render::render_toon(&[skill]),
        OutputFormat::Text => {
            println!("ID: {}", str_field(&skill, "id"));
            println!("Name: {}", str_field(&skill, "name"));
            println!("Enabled: {}", enabled(&skill));
            println!("Manual: {}", skill["manual"].as_bool().unwrap_or(false));
            println!("Created: {}", str_field(&skill, "created_at"));
            println!("Description: {}", str_field(&skill, "description"));
            if let Some(extension) = skill["extension_id"].as_str() {
                println!("Extension: {extension}");
            }
            println!("\n{}", str_field(&skill, "content"));
            Ok(())
        }
    }
}

pub async fn run_skills_create(
    targets: &[Arc<ExecutionTarget>],
    scope: Scope,
    fields: &SkillFields<'_>,
    output: OutputFormat,
) -> Result<()> {
    let api = single_api(targets)?;
    let skill = api
        .create_skill(scope, fields)
        .await
        .map_err(|e| explain(scope, None, None, e))?;
    eprintln!(
        "{}",
        format!(
            "Created {} Olly skill '{}' ({}).",
            scope.label(),
            str_field(&skill, "name"),
            str_field(&skill, "id")
        )
        .green()
    );
    render_written(skill, output)
}

/// `update` passes name, description, content or manual; `enable` and `disable` pass
/// only `enabled`.
pub async fn run_skills_update(
    targets: &[Arc<ExecutionTarget>],
    scope: Scope,
    skill_id: &str,
    fields: &SkillFields<'_>,
    output: OutputFormat,
) -> Result<()> {
    let api = single_api(targets)?;
    let (write, verb) = match fields.enabled {
        Some(true) => (Write::Toggle, "Enabled"),
        Some(false) => (Write::Toggle, "Disabled"),
        None => (Write::Edit, "Updated"),
    };
    let skill = api
        .update_skill(scope, skill_id, fields)
        .await
        .map_err(|e| explain(scope, Some(write), Some(skill_id), e))?;
    eprintln!(
        "{}",
        format!("{verb} {} Olly skill {skill_id}.", scope.label()).green()
    );
    render_written(skill, output)
}

pub async fn run_skills_delete(
    targets: &[Arc<ExecutionTarget>],
    scope: Scope,
    skill_id: &str,
) -> Result<()> {
    single_api(targets)?
        .delete_skill(scope, skill_id)
        .await
        .map_err(|e| explain(scope, None, Some(skill_id), e))?;
    eprintln!(
        "{}",
        format!("Deleted {} Olly skill {skill_id}.", scope.label()).green()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn err_of(name: Option<&str>, description: Option<&str>, content: Option<&str>) -> String {
        check_skill_fields(name, description, content)
            .unwrap_err()
            .to_string()
    }

    #[test]
    fn fields_inside_the_limits_pass() {
        let name = "a".repeat(NAME_MAX_CHARS);
        let description = "é".repeat(DESCRIPTION_MAX_CHARS);
        let content = "é".repeat(CONTENT_MAX_CHARS);
        check_skill_fields(Some(&name), Some(&description), Some(&content)).unwrap();
        check_skill_fields(Some("  My Runbook-2 "), None, None).unwrap();
        check_skill_fields(None, None, None).unwrap();
    }

    #[test]
    fn each_limit_names_its_field_and_number() {
        let long_name = err_of(Some(&"a".repeat(65)), None, None);
        assert!(
            long_name.contains("--name") && long_name.contains("65") && long_name.contains("64")
        );
        let long_description = err_of(None, Some(&"d".repeat(1_201)), None);
        assert!(long_description.contains("--description") && long_description.contains("1200"));
        let long_content = err_of(None, None, Some(&"c".repeat(40_961)));
        assert!(long_content.contains("content") && long_content.contains("40960"));
    }

    #[test]
    fn empty_and_malformed_fields_are_rejected() {
        assert!(err_of(Some("   "), None, None).contains("--name is empty"));
        assert!(err_of(Some("run_book"), None, None).contains("only"));
        assert!(err_of(Some("rünbook"), None, None).contains("only"));
        assert!(err_of(Some("-runbook"), None, None).contains("hyphen"));
        assert!(err_of(Some(" runbook- "), None, None).contains("hyphen"));
        assert!(err_of(None, Some(""), None).contains("--description is empty"));
        assert!(err_of(None, None, Some(" \n\t")).contains("blank"));
    }

    fn conflict() -> CxError {
        CxError::Api {
            status: 409,
            message: "Resource already exists".into(),
        }
    }

    #[test]
    fn a_generic_conflict_means_the_name_is_taken() {
        let create = explain(Scope::Team, None, None, conflict()).to_string();
        assert_eq!(
            create,
            "API request failed (409): A team skill with this name already exists \
             (names are compared without case, and a space counts as a hyphen)."
        );
        let update = explain(Scope::Personal, Some(Write::Edit), Some("x"), conflict()).to_string();
        assert!(update.contains("name already exists") && !update.contains("limit"));
    }

    #[test]
    fn not_found_points_at_the_other_scope() {
        let missing = || CxError::Api {
            status: 404,
            message: "Resource not found".into(),
        };
        let personal = explain(Scope::Personal, None, Some("abc"), missing()).to_string();
        assert_eq!(
            personal,
            "API request failed (404): No personal Olly skill has ID abc. \
             If it is a team skill, pass --team (check with `cx olly skills get abc --team`)."
        );
        let team = explain(Scope::Team, Some(Write::Toggle), Some("abc"), missing()).to_string();
        assert!(
            team.contains(
                "No team Olly skill has ID abc. If it is a personal skill, leave out --team"
            ),
            "{team}"
        );
        // Without an ID (list) the answer is passed on as it is.
        let list = explain(Scope::Personal, None, None, missing()).to_string();
        assert_eq!(list, "API request failed (404): Resource not found");
    }

    #[test]
    fn ollys_own_conflict_and_validation_reasons_pass_through() {
        let quota =
            "You can have at most 30 skills. Delete an existing skill before creating a new one.";
        let err = CxError::Api {
            status: 409,
            message: quota.into(),
        };
        let text = explain(Scope::Personal, None, None, err).to_string();
        assert_eq!(text, format!("API request failed (409): {quota}"));
    }

    #[test]
    fn forbidden_answers_get_the_hint_that_fits() {
        let team_key =
            "A user identity is required. Team API keys are not supported for this endpoint.";
        let personal = explain(
            Scope::Personal,
            None,
            None,
            CxError::Permission(team_key.into()),
        );
        assert!(personal
            .to_string()
            .contains("Personal skills need a personal API key"));

        let denied = || CxError::Permission("Access denied".into());
        let edit = explain(Scope::Team, Some(Write::Edit), Some("x"), denied()).to_string();
        assert!(edit.contains("Coralogix Extension"), "{edit}");
        let toggle = explain(Scope::Team, Some(Write::Toggle), Some("x"), denied()).to_string();
        assert_eq!(toggle, "Permission denied: Access denied");
        let personal_edit =
            explain(Scope::Personal, Some(Write::Edit), Some("x"), denied()).to_string();
        assert_eq!(personal_edit, "Permission denied: Access denied");
    }

    #[test]
    fn table_text_is_one_line_and_cut_at_the_limit() {
        assert_eq!(one_line_cut("Answer\nin  English"), "Answer in English");
        let cut = one_line_cut(&"é".repeat(200));
        assert_eq!(cut.chars().count(), 80);
        assert!(cut.ends_with('…'));
    }

    #[test]
    fn frontmatter_is_found_only_as_a_closed_block_at_the_top() {
        assert_eq!(
            split_frontmatter("---\nname: x\n---\nBody\n---\nmore"),
            Some(("name: x\n", "Body\n---\nmore"))
        );
        assert_eq!(
            split_frontmatter("---\r\nname: x\r\n---\r\nBody"),
            Some(("name: x\r\n", "Body"))
        );
        assert_eq!(
            split_frontmatter("\u{feff}---\nname: x\n---\nBody"),
            Some(("name: x\n", "Body"))
        );
        assert_eq!(split_frontmatter("---\n---"), Some(("", "")));
        assert_eq!(split_frontmatter("Body\n---\nmore"), None);
        assert_eq!(split_frontmatter("---\nno closing line"), None);
        assert_eq!(split_frontmatter("# Title\n\nBody"), None);
        assert_eq!(split_frontmatter(""), None);
    }

    #[test]
    fn a_skill_file_gives_its_name_description_and_body() {
        let (file, has_metadata) = parse_skill_file(
            "---\nname: runbook\ndescription: >\n  Steps for\n  incidents\n---\n\n# Body\n",
        )
        .unwrap();
        assert_eq!(
            file,
            SkillInput {
                name: Some("runbook".into()),
                description: Some("Steps for incidents".into()),
                content: Some("# Body\n".into()),
            }
        );
        assert!(!has_metadata);

        let (file, has_metadata) =
            parse_skill_file("---\nmetadata:\n  version: 1\n---\nBody").unwrap();
        assert_eq!((file.name, file.description), (None, None));
        assert!(has_metadata);
    }

    #[test]
    fn a_skill_file_olly_cannot_store_in_full_is_rejected() {
        let err = |text: &str| format!("{:#}", parse_skill_file(text).unwrap_err());
        assert!(err("# Just a body").contains("frontmatter block"));
        assert!(err("---\nname: [x\n---\nBody").contains("not valid YAML"));
        assert!(err("---\nname: 123\n---\nBody").contains("`name` in the frontmatter is not text"));
        let unsupported = err("---\nname: x\nlicense: MIT\nallowed-tools: Bash\n---\nBody");
        assert!(
            unsupported.contains("`allowed-tools`, `license`"),
            "{unsupported}"
        );
    }

    #[test]
    fn a_content_file_with_frontmatter_is_rejected() {
        let path = std::env::temp_dir().join(format!("cx-skill-fm-{}.md", std::process::id()));
        std::fs::write(&path, "---\nname: x\ndescription: y\n---\nBody\n").unwrap();
        let err = read_skill_content(path.to_str().unwrap()).unwrap_err();
        std::fs::remove_file(&path).unwrap();
        assert!(err.to_string().contains("frontmatter"));
    }

    #[test]
    fn a_missing_content_file_names_the_path() {
        let err = read_skill_content("/no/such/SKILL.md").unwrap_err();
        assert!(format!("{err:#}").contains("/no/such/SKILL.md"));
    }
}
