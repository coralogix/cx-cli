//! Experimental features. Until a feature is turned on by name, its commands
//! are hidden and do not run, and its skills are not installed. The names come
//! from `CX_EXPERIMENTAL` (comma-separated) and `experimental` in
//! `config.toml`; either turns a feature on. Unknown names are ignored, so a
//! list that still names a feature made public keeps working.
//!
//! To make a feature public, delete its entry and its hiding tests, and move
//! its skills from `skills-experimental/` to `skills/`, dropping their
//! `metadata.internal`: the published install does not show internal skills.

use anyhow::{bail, Result};

pub const ENV_VAR: &str = "CX_EXPERIMENTAL";

#[derive(Debug, PartialEq, Eq)]
pub struct Feature {
    pub name: &'static str,
    /// Top-level commands that are left out of help, `cx schema` and
    /// completions, and do not run, while the feature is off.
    pub commands: &'static [&'static str],
    /// Skills in `skills-experimental/` that `cx skills install` adds while
    /// the feature is on.
    pub skills: &'static [&'static str],
}

pub const FEATURES: &[Feature] = &[Feature {
    name: "agent-context",
    commands: &["context"],
    skills: &["cx-context"],
}];

/// The features turned on now, in table order.
pub fn enabled() -> Vec<&'static Feature> {
    let config = crate::config::load_config()
        .map(|c| c.experimental)
        .unwrap_or_default();
    enabled_in(FEATURES, std::env::var(ENV_VAR).ok().as_deref(), &config)
}

fn enabled_in<'a>(
    features: &'a [Feature],
    env: Option<&str>,
    config: &[String],
) -> Vec<&'a Feature> {
    let names: Vec<&str> = env
        .into_iter()
        .chain(config.iter().map(String::as_str))
        .flat_map(|list| list.split(','))
        .map(str::trim)
        .collect();
    features
        .iter()
        .filter(|f| names.iter().any(|n| n.eq_ignore_ascii_case(f.name)))
        .collect()
}

/// The commands of the features that are off.
pub fn hidden_commands(enabled: &[&Feature]) -> Vec<&'static str> {
    hidden_in(FEATURES, enabled)
}

fn hidden_in(features: &[Feature], enabled: &[&Feature]) -> Vec<&'static str> {
    features
        .iter()
        .filter(|f| !enabled.contains(f))
        .flat_map(|f| f.commands.iter().copied())
        .collect()
}

/// Refuses a top-level command whose feature is off.
pub fn check_command(command: &str) -> Result<()> {
    check_in(FEATURES, &enabled(), command)
}

fn check_in(features: &[Feature], enabled: &[&Feature], command: &str) -> Result<()> {
    let off = features
        .iter()
        .find(|f| f.commands.contains(&command) && !enabled.contains(f));
    if let Some(feature) = off {
        bail!(off_message(feature, command));
    }
    Ok(())
}

fn off_message(feature: &Feature, command: &str) -> String {
    let name = feature.name;
    let mut message = format!(
        "`cx {command}` is experimental and is turned off.\n\n\
         There are two ways to turn it on:\n  \
         - at the top of ~/.cx/config.toml: experimental = [\"{name}\"]\n  \
         - as an environment variable: {ENV_VAR}={name}"
    );
    if !feature.skills.is_empty() {
        let plural = if feature.skills.len() > 1 { "s" } else { "" };
        message.push_str(&format!(
            "\n\nWhen the feature is on, `cx skills install` also installs the {} agent skill{plural}.",
            feature.skills.join(", ")
        ));
    }
    message
}

/// The skills of the features that are on.
pub fn skills(enabled: &[&Feature]) -> Vec<&'static str> {
    enabled
        .iter()
        .flat_map(|f| f.skills.iter().copied())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &[Feature] = &[
        Feature {
            name: "one",
            commands: &["one-cmd"],
            skills: &["one-skill"],
        },
        Feature {
            name: "two",
            commands: &[],
            skills: &[],
        },
    ];

    fn on(env: Option<&str>, config: &[&str]) -> Vec<&'static str> {
        let config: Vec<String> = config.iter().map(|s| s.to_string()).collect();
        enabled_in(TABLE, env, &config)
            .into_iter()
            .map(|f| f.name)
            .collect()
    }

    #[test]
    fn nothing_listed_turns_nothing_on() {
        assert!(on(None, &[]).is_empty());
        assert!(on(Some(""), &[]).is_empty());
    }

    #[test]
    fn env_list_is_trimmed_and_ignores_case() {
        assert_eq!(on(Some(" , TWO ,One"), &[]), ["one", "two"]);
    }

    #[test]
    fn unknown_names_are_ignored() {
        assert_eq!(on(Some("three,two"), &[]), ["two"]);
        assert!(on(Some("tw"), &[]).is_empty());
    }

    #[test]
    fn config_alone_turns_a_feature_on() {
        assert_eq!(on(None, &["one"]), ["one"]);
    }

    #[test]
    fn env_and_config_add_up() {
        assert_eq!(on(Some("two"), &["one"]), ["one", "two"]);
    }

    #[test]
    fn off_features_hide_their_commands_and_on_features_give_their_skills() {
        let enabled = enabled_in(TABLE, Some("one"), &[]);
        assert!(hidden_in(TABLE, &enabled).is_empty());
        assert_eq!(skills(&enabled), ["one-skill"]);
        assert_eq!(hidden_in(TABLE, &[]), ["one-cmd"]);
        assert!(skills(&[]).is_empty());
    }

    #[test]
    fn a_command_is_refused_only_while_its_feature_is_off() {
        assert!(check_in(TABLE, &[], "one-cmd").is_err());
        assert!(check_in(TABLE, &enabled_in(TABLE, Some("two"), &[]), "one-cmd").is_err());
        assert!(check_in(TABLE, &enabled_in(TABLE, Some("one"), &[]), "one-cmd").is_ok());
        assert!(check_in(TABLE, &[], "logs").is_ok());
    }

    #[test]
    fn the_refusal_names_both_ways_to_turn_the_feature_on_and_its_skill() {
        assert_eq!(
            off_message(&TABLE[0], "one-cmd"),
            "`cx one-cmd` is experimental and is turned off.\n\
             \n\
             There are two ways to turn it on:\n  \
             - at the top of ~/.cx/config.toml: experimental = [\"one\"]\n  \
             - as an environment variable: CX_EXPERIMENTAL=one\n\
             \n\
             When the feature is on, `cx skills install` also installs the one-skill agent skill."
        );
        assert!(!off_message(&TABLE[1], "two-cmd").contains("cx skills install"));
    }

    #[test]
    fn every_feature_skill_is_in_skills_experimental() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        for skill in FEATURES.iter().flat_map(|f| f.skills) {
            let path = root
                .join("skills-experimental")
                .join(skill)
                .join("SKILL.md");
            assert!(path.is_file(), "missing {}", path.display());
        }
    }
}
