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
/// Uses the shared durable ID when available; the legacy fallback is best-effort.
pub fn installation_id() -> String {
    if let Some(id) = telemetry_installation_id() {
        return id;
    }
    let mut state = VersionCheckCache::load();
    let was_missing = state.installation_id.is_none();
    let installation_id = state.ensure_installation_id();
    if was_missing {
        let _ = state.save();
    }
    installation_id
}

/// Return a durable telemetry identifier, reusing the historical installation ID.
/// If publication or reading fails, omit the identifier rather than emit a transient one.
pub fn telemetry_installation_id() -> Option<String> {
    telemetry_installation_identity().map(|(id, _)| id)
}

/// Returns the persisted identifier and whether this process created a new installation ID.
pub fn telemetry_installation_identity() -> Option<(String, bool)> {
    let dir = crate::config::config_dir().ok()?;
    telemetry_installation_identity_in(&dir)
}

#[cfg(test)]
fn telemetry_installation_id_in(dir: &std::path::Path) -> Option<String> {
    telemetry_installation_identity_in(dir).map(|(id, _)| id)
}

fn telemetry_installation_identity_in(dir: &std::path::Path) -> Option<(String, bool)> {
    use std::io::Write;
    let destination = dir.join("installation-id");
    let read_id = || -> Option<String> {
        let contents = std::fs::read_to_string(&destination).ok()?;
        Uuid::parse_str(contents.trim())
            .ok()
            .map(|id| id.to_string())
    };
    if destination.exists() {
        return read_id().map(|id| (id, false));
    }
    std::fs::create_dir_all(dir).ok()?;
    let existing = match std::fs::read_to_string(dir.join("state.json")) {
        Ok(contents) => {
            let state: VersionCheckCache = serde_json::from_str(&contents).ok()?;
            match state.installation_id {
                Some(id) => Some(Uuid::parse_str(&id).ok()?),
                None => None,
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return None,
    };
    let is_new = existing.is_none();
    let candidate = existing.unwrap_or_else(Uuid::new_v4).to_string();
    let temp_path = dir.join(format!(".installation-id-{}.tmp", Uuid::new_v4()));
    let result = (|| -> std::io::Result<bool> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp_path)?;
        file.write_all(candidate.as_bytes())?;
        file.sync_all()?;
        drop(file);
        match std::fs::hard_link(&temp_path, &destination) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            Err(error) => Err(error),
        }
    })();
    let _ = std::fs::remove_file(&temp_path);
    let published = result.ok()?;
    let id = read_id()?;
    let first_run = is_new && published && id == candidate;
    Some((id, first_run))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telemetry_identity_reuses_existing_installation_and_survives_state_changes() {
        let dir = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4().to_string();
        std::fs::write(
            dir.path().join("state.json"),
            format!(r#"{{"installation_id":"{id}"}}"#),
        )
        .unwrap();
        assert_eq!(
            telemetry_installation_id_in(dir.path()).as_deref(),
            Some(id.as_str())
        );
        std::fs::write(dir.path().join("state.json"), "{}").unwrap();
        assert_eq!(
            telemetry_installation_id_in(dir.path()).as_deref(),
            Some(id.as_str())
        );
        let other = tempfile::tempdir().unwrap();
        assert_ne!(telemetry_installation_id_in(other.path()).unwrap(), id);
    }

    #[test]
    fn telemetry_identity_is_shared_by_concurrent_first_runs() {
        let dir = tempfile::tempdir().unwrap();
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(16));
        let threads: Vec<_> = (0..16)
            .map(|_| {
                let path = dir.path().to_owned();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    telemetry_installation_id_in(&path).unwrap()
                })
            })
            .collect();
        let ids: Vec<_> = threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect();
        assert!(ids.iter().all(|id| id == &ids[0]));
        assert_eq!(
            telemetry_installation_id_in(dir.path()).as_deref(),
            Some(ids[0].as_str())
        );
    }

    #[test]
    fn first_run_is_only_reported_by_new_id_publisher() {
        let dir = tempfile::tempdir().unwrap();
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(16));
        let threads: Vec<_> = (0..16)
            .map(|_| {
                let path = dir.path().to_owned();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    telemetry_installation_identity_in(&path).unwrap()
                })
            })
            .collect();
        let values: Vec<_> = threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect();
        assert_eq!(values.iter().filter(|(_, first)| *first).count(), 1);
        assert!(values.iter().all(|(id, _)| id == &values[0].0));
        assert!(!telemetry_installation_identity_in(dir.path()).unwrap().1);
        let legacy = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4().to_string();
        std::fs::write(
            legacy.path().join("state.json"),
            format!(r#"{{"installation_id":"{id}"}}"#),
        )
        .unwrap();
        assert_eq!(
            telemetry_installation_identity_in(legacy.path()),
            Some((id, false))
        );
    }

    #[test]
    fn telemetry_identity_is_omitted_when_persistence_is_impossible() {
        let dir = tempfile::tempdir().unwrap();
        let invalid_dir = dir.path().join("not-a-directory");
        std::fs::write(&invalid_dir, "file").unwrap();
        assert!(telemetry_installation_id_in(&invalid_dir).is_none());
        std::fs::write(dir.path().join("state.json"), "not valid JSON").unwrap();
        assert!(telemetry_installation_id_in(dir.path()).is_none());
        std::fs::remove_file(dir.path().join("state.json")).unwrap();
        std::fs::create_dir(dir.path().join("installation-id")).unwrap();
        assert!(telemetry_installation_id_in(dir.path()).is_none());
    }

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
    fn skills_fields_round_trip() {
        let state = VersionCheckCache {
            skills_installed_for: Some("0.1.30".into()),
            skills_unknown_noticed_for: Some("0.1.29".into()),
            skills_agents: vec!["cursor".into()],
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
            reloaded.skills_refresh_attempted_for.as_deref(),
            Some("0.1.30")
        );
        assert!(reloaded.skills_refresh_attempted_at.is_some());
    }
}
