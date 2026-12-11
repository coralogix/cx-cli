//! Command telemetry integration for cx.

use std::future::Future;

use cli_otel::{CommandSession, Config, Outcome};

pub async fn run<F>(
    build_command: impl FnOnce() -> clap::Command,
    dispatch: impl FnOnce(clap::ArgMatches) -> F,
) -> anyhow::Result<()>
where
    F: Future<Output = anyhow::Result<()>>,
{
    // These values are public once compiled into cx; use an ingestion-only key.
    let default_endpoint =
        option_env!("CX_TELEMETRY_BUILD_ENDPOINT").zip(option_env!("CX_TELEMETRY_BUILD_API_KEY"));
    // TODO: Review whether CX_OTLP_* runtime overrides are needed for the public rollout.
    let config = Config::from_cli_env("cx", default_endpoint)
        .with_service_version(env!("CARGO_PKG_VERSION"))
        .with_coralogix_application("cx-cli", "usage")
        .with_command_failure_logs(true)
        .with_error_categories(&[
            "auth",
            "permission",
            "api_not_found",
            "api",
            "timeout",
            "network",
            "invalid_argument",
            "no_profile",
        ])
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
    session.finish(classify_result(&result)).await;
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
    #[error("No profile configured")]
    NoProfile,
}

fn classify_result(result: &anyhow::Result<()>) -> Outcome {
    match result {
        Ok(()) => Outcome::completed(0),
        Err(error) => Outcome {
            exit_code: 1,
            termination: cli_otel::Termination::Completed,
            error_type: Some(classify_error(error).into()),
        },
    }
}

fn classify_error(error: &anyhow::Error) -> &'static str {
    use crate::error::CxError;
    for cause in error.chain() {
        if cause
            .downcast_ref::<ReportedFailure>()
            .is_some_and(|error| matches!(error, ReportedFailure::NoProfile))
        {
            return "no_profile";
        }
        if let Some(error) = cause.downcast_ref::<CxError>() {
            match error {
                CxError::Auth(_) => return "auth",
                CxError::Permission(_) => return "permission",
                CxError::Api { status: 404, .. } => return "api_not_found",
                CxError::Api { .. } => return "api",
                CxError::Timeout => return "timeout",
                CxError::InvalidArgument(_) => return "invalid_argument",
                CxError::Http(error) if error.is_timeout() => return "timeout",
                CxError::Http(error) if error.is_connect() => return "network",
                _ => {}
            }
        }
        if let Some(error) = cause.downcast_ref::<reqwest::Error>() {
            if error.is_timeout() {
                return "timeout";
            }
            if error.is_connect() {
                return "network";
            }
        }
    }
    "error"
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
    fn typed_errors_map_to_bounded_categories_without_messages() {
        use crate::error::CxError;
        let errors = [
            (
                anyhow::Error::new(CxError::Auth("secret".into())).context("outer"),
                "auth",
            ),
            (
                anyhow::Error::new(CxError::Permission("secret".into())),
                "permission",
            ),
            (
                anyhow::Error::new(CxError::Api {
                    status: 404,
                    message: "secret".into(),
                }),
                "api_not_found",
            ),
            (
                anyhow::Error::new(CxError::Api {
                    status: 500,
                    message: "secret".into(),
                }),
                "api",
            ),
            (anyhow::Error::new(CxError::Timeout), "timeout"),
            (
                anyhow::Error::new(CxError::InvalidArgument("secret".into())),
                "invalid_argument",
            ),
            (anyhow::Error::new(ReportedFailure::NoProfile), "no_profile"),
            (anyhow::Error::new(ReportedFailure::Configuration), "error"),
            (anyhow::anyhow!("private secret"), "error"),
        ];
        for (error, expected) in errors {
            assert_eq!(classify_error(&error), expected);
        }
        assert_eq!(classify_result(&Ok(())).error_type, None);
    }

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
