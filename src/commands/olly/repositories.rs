use anyhow::{bail, Result};
use serde_json::{json, Value};

use super::api::OllyApi;
use crate::config::AuthKind;
use crate::error::CxError;

const MAX_REPOSITORIES: usize = 5;

/// Parse one `--repo` value. The API matches names exactly, so the case is kept.
pub fn parse_repository(raw: &str) -> Result<String, String> {
    let valid = raw
        .split_once('/')
        .is_some_and(|(org, name)| is_organization(org) && is_repository_name(name));
    if valid {
        Ok(raw.to_string())
    } else {
        Err("expected org/repo, for example acme/checkout (not a bare name or a URL)".to_string())
    }
}

fn is_organization(org: &str) -> bool {
    !org.is_empty()
        && org
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

/// The characters the Olly API accepts. Rejects `.` and `..`.
fn is_repository_name(name: &str) -> bool {
    name.chars().any(|c| c != '.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// Check the limit, then drop exact repeats.
pub fn unique_repositories(repositories: &[String]) -> Result<Vec<String>> {
    if repositories.len() > MAX_REPOSITORIES {
        bail!(
            "Too many repositories: {}. Olly accepts up to {MAX_REPOSITORIES} per message.",
            repositories.len()
        );
    }
    let mut unique: Vec<String> = Vec::new();
    for repository in repositories {
        if !unique.contains(repository) {
            unique.push(repository.clone());
        }
    }
    Ok(unique)
}

/// The `data_sources` entry for the message, once every repository is checked.
pub async fn github_data_source(
    api: &OllyApi,
    auth_kind: AuthKind,
    repositories: &[String],
) -> Result<Value> {
    let github = api
        .github_data_source()
        .await
        .map_err(|e| connection_refused(e, auth_kind))?;
    let Some(github) = github else {
        bail!("GitHub is not connected. Connect it on the Olly AI Connectors page.");
    };
    if github.config.is_data_source_expired {
        bail!("The GitHub connection expired. Reconnect GitHub on the Olly AI Connectors page.");
    }

    let names: Vec<&str> = repositories
        .iter()
        .filter_map(|repository| repository.split_once('/'))
        .map(|(_, name)| name)
        .collect();
    let reachable = api.list_github_repositories(&github.id, &names).await?;
    let unreachable: Vec<&str> = repositories
        .iter()
        .filter(|repository| !reachable.iter().any(|r| r.full_name == **repository))
        .map(String::as_str)
        .collect();
    if !unreachable.is_empty() {
        bail!(
            "Not found in the connected GitHub organization '{}', or the Olly integration \
             can't access it: {}. Use the exact org/repo from GitHub, or extend the \
             integration on the Olly AI Connectors page.",
            github.config.github_organization_name,
            unreachable.join(", ")
        );
    }

    Ok(json!({
        "type": "github",
        "data_source_id": github.id,
        "repositories": names,
    }))
}

/// A GitHub connection belongs to a user, so a team API key gets a 403 here.
fn connection_refused(error: CxError, auth_kind: AuthKind) -> anyhow::Error {
    if matches!(error, CxError::Permission(_)) && auth_kind == AuthKind::ApiKey {
        anyhow::Error::new(error).context(
            "Olly reads repositories through your own GitHub connection, so --repo needs a \
             logged-in profile (`cx profiles add --oauth`) or a personal API key with Olly \
             permissions. A team API key does not work.",
        )
    } else {
        error.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_repository_accepts_only_org_and_repo() {
        for valid in ["acme/checkout", "Acme-1/Web.App_2", "acme/.github"] {
            assert_eq!(parse_repository(valid).as_deref(), Ok(valid));
        }
        for invalid in [
            "",
            "checkout",
            "/checkout",
            "acme/",
            "acme/.",
            "acme/..",
            "acme/checkout/tree",
            "acme/check out",
            "https://github.com/acme/checkout",
            "git@github.com:acme/checkout",
        ] {
            assert!(parse_repository(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn unique_repositories_drops_repeats_and_limits_the_count() {
        let repos = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let repeated = repos(&["acme/b", "acme/a", "acme/b"]);
        assert_eq!(
            unique_repositories(&repeated).unwrap(),
            repos(&["acme/b", "acme/a"])
        );
        assert!(unique_repositories(&repos(&["acme/a"; 5])).is_ok());
        assert!(unique_repositories(&repos(&["acme/a"; 6])).is_err());
    }

    #[test]
    fn team_key_hint_is_only_for_api_key_profiles() {
        let refused = || CxError::Permission("no".into());
        let hint = "team API key";
        let api_key = connection_refused(refused(), AuthKind::ApiKey);
        assert!(format!("{api_key:#}").contains(hint));
        let oauth = connection_refused(refused(), AuthKind::OAuth);
        assert!(!format!("{oauth:#}").contains(hint));
        let other = connection_refused(CxError::Timeout, AuthKind::ApiKey);
        assert!(!format!("{other:#}").contains(hint));
    }
}
