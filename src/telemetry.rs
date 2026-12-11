//! Command telemetry integration for cx.

use std::future::Future;

use cli_otel::{ClassifyOutcome, CommandSession, Config, Outcome};

pub async fn run<F>(
    build_command: impl FnOnce() -> clap::Command,
    dispatch: impl FnOnce(clap::ArgMatches) -> F,
) -> anyhow::Result<()>
where
    F: Future<Output = anyhow::Result<()>>,
{
    let config = Config::from_env("cx")
        .with_service_version(env!("CARGO_PKG_VERSION"))
        .with_telemetry_enabled(true)
        .with_coralogix_application("cx-cli", "usage")
        .with_command_failure_logs(true)
        .with_bounded_command_attribute(
            cli_otel::CLI_CREDENTIAL_STORAGE,
            &["file", "os_store", "mixed"],
        )
        .with_bounded_command_attribute(cli_otel::CLI_AUTH_METHOD, &["api_key", "oauth", "mixed"])
        .with_bounded_command_attribute("cx.skills.trigger", &["init", "install", "auto_refresh"])
        .with_bounded_command_attribute("cx.skills.scope", &["global", "local"])
        .with_bounded_command_attribute(
            "cx.skills.outcome",
            &[
                "installed",
                "already_installed",
                "npx_missing",
                "installer_failed",
                "skipped",
            ],
        )
        .with_bounded_command_attribute(
            "cx.skills.version",
            &["default_branch", &format!("v{}", env!("CARGO_PKG_VERSION"))],
        )
        .with_bounded_command_attribute(
            "cx.skills.agents",
            crate::commands::skills::TELEMETRY_AGENTS,
        );
    let config = if config.is_enabled() {
        let method = match crate::install_method::detect() {
            crate::install_method::InstallMethod::Brew => "brew",
            crate::install_method::InstallMethod::Curl => "curl",
            crate::install_method::InstallMethod::Unknown => "unknown",
        };
        let config = config.with_installation_method(method);
        if let Some(id) = crate::version_cache::telemetry_installation_id() {
            config.with_installation_id(id)
        } else {
            config
        }
    } else {
        config
    };
    let session = CommandSession::start(config);
    let matches = match session.parse(build_command()) {
        Ok(matches) => matches,
        Err(error) => {
            session.finish(Outcome::from_parse_error(&error)).await;
            error.exit();
        }
    };
    let result = session.in_context(dispatch(matches)).await;
    session.finish(result.classify_outcome()).await;
    match result {
        Err(error) if error.is::<ReportedFailure>() => std::process::exit(1),
        other => other,
    }
}

/// A failure whose complete diagnostic has already been printed by cx.
#[derive(Debug, thiserror::Error)]
pub enum ReportedFailure {
    #[error("Profile selection failed")]
    ProfileSelection,
    #[error("Configuration resolution failed")]
    Configuration,
}

/// Record only bounded credential-storage types after all selected profiles resolve.
pub fn record_authentication(configs: &[crate::config::ResolvedConfig]) {
    if let Some(value) = auth_method_value(configs.iter().map(|config| config.auth_kind)) {
        cli_otel::record_attribute(cli_otel::KeyValue::new(cli_otel::CLI_AUTH_METHOD, value));
    }
    if let Some(value) =
        credential_storage_value(configs.iter().map(|config| config.credential_storage))
    {
        cli_otel::record_attribute(cli_otel::KeyValue::new(
            cli_otel::CLI_CREDENTIAL_STORAGE,
            value,
        ));
    }
}

fn auth_method_value(
    values: impl IntoIterator<Item = crate::config::AuthKind>,
) -> Option<&'static str> {
    let mut values = values.into_iter();
    let first = values.next()?;
    if values.any(|value| value != first) {
        Some("mixed")
    } else {
        Some(first.as_str())
    }
}

fn credential_storage_value(
    values: impl IntoIterator<Item = Option<crate::config::CredentialStorage>>,
) -> Option<&'static str> {
    use crate::config::CredentialStorage;
    let mut values = values.into_iter();
    let first = values.next()??;
    let mut mixed = false;
    for value in values {
        mixed |= value? != first;
    }
    Some(if mixed {
        "mixed"
    } else {
        match first {
            CredentialStorage::File => "file",
            CredentialStorage::OsStore => "os_store",
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::CredentialStorage::{File, OsStore};

    #[test]
    fn auth_method_tracks_actual_resolved_credentials() {
        use crate::config::AuthKind::{ApiKey, OAuth};
        assert_eq!(auth_method_value([ApiKey]), Some("api_key"));
        assert_eq!(auth_method_value([OAuth, OAuth]), Some("oauth"));
        assert_eq!(auth_method_value([ApiKey, OAuth]), Some("mixed"));
        assert_eq!(auth_method_value([]), None);
    }

    #[test]
    fn credential_storage_is_bounded_and_omits_overrides() {
        for (values, expected) in [
            (vec![Some(File)], Some("file")),
            (vec![Some(OsStore)], Some("os_store")),
            (vec![Some(File), Some(File)], Some("file")),
            (vec![Some(OsStore), Some(OsStore)], Some("os_store")),
            (vec![Some(File), Some(OsStore)], Some("mixed")),
            (vec![Some(File), None], None),
            (vec![None], None),
            (vec![], None),
        ] {
            assert_eq!(credential_storage_value(values), expected);
        }
    }
}
