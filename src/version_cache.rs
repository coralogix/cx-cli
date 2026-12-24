//! Persistent cache file (`~/.cx/state.json`) for version-check results.
//!
//! This file is managed by `cx`; users should not edit it.
//! All errors are silently swallowed — state is best-effort, never fatal.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VersionCheckCache {
    /// When we last fetched version info from GitHub.
    pub last_checked_at: Option<DateTime<Utc>>,

    /// Latest `cx` binary version tag fetched from the GitHub releases API
    /// (leading `v` stripped, e.g. `"1.3.0"`).
    pub latest_binary: Option<String>,

    /// Random identifier for this local CLI installation.
    ///
    /// Optional so existing state files continue to deserialize. A UUID is
    /// generated and persisted on the next command invocation when absent.
    pub installation_id: Option<String>,

    /// The `cx` version that last ran `cx skills install --global` successfully.
    ///
    /// The skills ship from the same repo as the binary, so the CLI version is
    /// the skills version. Only global installs are recorded: a local install
    /// belongs to one project, and this file is shared by all of them. `None`
    /// means cx never installed global skills (or did so before this field
    /// existed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills_installed_for: Option<String>,

    /// The `cx` version that last showed the "unknown skills version" notice.
    /// That notice shows once per cx version, because cx cannot tell whether
    /// skills it did not install are old.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills_unknown_noticed_for: Option<String>,

    /// The agents passed to that global install (`--agent`). Empty means the
    /// installer auto-detected them. The background refresh repeats them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills_agents: Vec<String>,

    /// Global installs of experimental skills that did not finish, each as its
    /// agents (`--agent`, empty for auto-detected). The background refresh
    /// retries them while a feature is on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub experimental_skills_pending: Vec<Vec<String>>,

    /// The `cx` version for which the background skills refresh last started,
    /// and when. Limits it to one attempt per version per day, so a failing
    /// refresh (offline, installer error) does not run after every command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills_refresh_attempted_for: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills_refresh_attempted_at: Option<DateTime<Utc>>,
}

impl VersionCheckCache {
    fn path() -> Option<PathBuf> {
        crate::config::config_dir()
            .ok()
            .map(|d| d.join("state.json"))
    }

    /// Load state from disk, returning `Default` on any error.
    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        let Ok(contents) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&contents).unwrap_or_default()
    }

    /// Persist state to disk. Errors are non-fatal.
    pub fn save(&self) -> anyhow::Result<()> {
        let Some(path) = Self::path() else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let contents = serde_json::to_string_pretty(self)?;
        std::fs::write(path, contents)?;
        Ok(())
    }

    /// True if version info should be re-fetched (older than 24 h or never fetched).
    pub fn check_is_stale(&self) -> bool {
        match self.last_checked_at {
            None => true,
            Some(t) => Utc::now() - t > Duration::hours(24),
        }
    }

    fn ensure_installation_id(&mut self) -> String {
        self.installation_id
            .get_or_insert_with(|| Uuid::new_v4().to_string())
            .clone()
    }
}

/// Record a successful global skills install for the running `cx` version,
/// with the agents it targeted.
pub fn record_global_skills_install(agents: &[String]) {
    let mut state = VersionCheckCache::load();
    state.skills_installed_for = Some(env!("CARGO_PKG_VERSION").to_string());
    state.skills_agents = agents.to_vec();
    let _ = state.save();
}

/// Record whether the global install of experimental skills for `agents` is
/// still to be done.
pub fn record_experimental_skills_pending(agents: &[String], pending: bool) {
    let mut state = VersionCheckCache::load();
    let mut installs = state.experimental_skills_pending;
    if pending {
        // The others stay: one of them may succeed where this one fails.
        installs.retain(|install| install != agents);
        installs.push(agents.to_vec());
    } else {
        installs = not_covered_by(agents, installs);
    }
    state.experimental_skills_pending = installs;
    let _ = state.save();
}

/// What is left of `installs` after an install for `agents`. An auto-detected
/// install covers only another one: cx does not know the agents it finds.
pub fn not_covered_by(agents: &[String], installs: Vec<Vec<String>>) -> Vec<Vec<String>> {
    let mut left = Vec::new();
    for mut install in installs {
        let covered = if install.is_empty() {
            agents.is_empty()
        } else {
            install.retain(|agent| !agents.contains(agent));
            install.is_empty()
        };
        if !covered && !left.contains(&install) {
            left.push(install);
        }
    }
    left
}

/// Let the next refresh start without the wait after the last attempt, which
/// did not cover the install recorded now.
pub fn allow_skills_refresh_now() {
    let mut state = VersionCheckCache::load();
    state.skills_refresh_attempted_for = None;
    state.skills_refresh_attempted_at = None;
    let _ = state.save();
}

/// Record that the background skills refresh started for `version` now.
pub fn record_skills_refresh_attempt(version: &str) {
    let mut state = VersionCheckCache::load();
    state.skills_refresh_attempted_for = Some(version.to_string());
    state.skills_refresh_attempted_at = Some(Utc::now());
    let _ = state.save();
}

/// Record that the "unknown skills version" notice was shown for `version`.
pub fn record_skills_unknown_noticed(version: &str) {
    let mut state = VersionCheckCache::load();
    state.skills_unknown_noticed_for = Some(version.to_string());
    let _ = state.save();
}

/// Returns the stable random identifier for this local CLI installation.
///
/// The value is generated only when missing and persisted best-effort in the
/// existing `~/.cx/state.json` cache file.
pub fn installation_id() -> String {
    let mut state = VersionCheckCache::load();
    let was_missing = state.installation_id.is_none();
    let installation_id = state.ensure_installation_id();
    if was_missing {
        let _ = state.save();
    }
    installation_id
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_state_check_is_stale() {
        let s = VersionCheckCache::default();
        assert!(s.check_is_stale(), "never-checked state must be stale");
    }

    #[test]
    fn fresh_check_is_not_stale() {
        let s = VersionCheckCache {
            last_checked_at: Some(Utc::now()),
            ..Default::default()
        };
        assert!(!s.check_is_stale());
    }

    #[test]
    fn old_check_is_stale() {
        let s = VersionCheckCache {
            last_checked_at: Some(Utc::now() - Duration::hours(25)),
            ..Default::default()
        };
        assert!(s.check_is_stale());
    }

    #[test]
    fn installation_id_is_stable_once_generated() {
        let mut state = VersionCheckCache::default();
        let first = state.ensure_installation_id();
        let persisted = serde_json::to_string(&state).unwrap();
        let mut reloaded: VersionCheckCache = serde_json::from_str(&persisted).unwrap();
        let second = reloaded.ensure_installation_id();

        assert_eq!(first, second);
        assert!(Uuid::parse_str(&first).is_ok());
    }

    #[test]
    fn existing_state_without_installation_id_deserializes() {
        let state: VersionCheckCache =
            serde_json::from_str(r#"{"last_checked_at":null,"latest_binary":null}"#).unwrap();
        assert!(state.installation_id.is_none());
        assert!(state.skills_installed_for.is_none());
        assert!(state.skills_unknown_noticed_for.is_none());
    }

    #[test]
    fn an_install_covers_only_its_own_agents() {
        let agents = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let left = |by: &[&str]| {
            let installs = vec![
                agents(&[]),
                agents(&["cursor", "codex"]),
                agents(&["codex"]),
            ];
            not_covered_by(&agents(by), installs)
        };
        assert_eq!(left(&["codex"]), [agents(&[]), agents(&["cursor"])]);
        assert_eq!(left(&["codex", "cursor"]), [agents(&[])]);
        assert_eq!(left(&["windsurf"]).len(), 3);
        assert_eq!(left(&["cursor"]), [agents(&[]), agents(&["codex"])]);
        assert_eq!(
            left(&[]),
            [agents(&["cursor", "codex"]), agents(&["codex"])]
        );
    }

    #[test]
    fn skills_fields_round_trip() {
        let state = VersionCheckCache {
            skills_installed_for: Some("0.1.30".into()),
            skills_unknown_noticed_for: Some("0.1.29".into()),
            skills_agents: vec!["cursor".into()],
            experimental_skills_pending: vec![vec![], vec!["cursor".into()]],
            skills_refresh_attempted_for: Some("0.1.30".into()),
            skills_refresh_attempted_at: Some(Utc::now()),
            ..Default::default()
        };
        let json = serde_json::to_string(&state).unwrap();
        let reloaded: VersionCheckCache = serde_json::from_str(&json).unwrap();
        assert_eq!(reloaded.skills_installed_for.as_deref(), Some("0.1.30"));
        assert_eq!(
            reloaded.skills_unknown_noticed_for.as_deref(),
            Some("0.1.29")
        );
        assert_eq!(reloaded.skills_agents, vec!["cursor".to_string()]);
        assert_eq!(
            reloaded.experimental_skills_pending,
            state.experimental_skills_pending
        );
        assert_eq!(
            reloaded.skills_refresh_attempted_for.as_deref(),
            Some("0.1.30")
        );
        assert!(reloaded.skills_refresh_attempted_at.is_some());
    }
}
