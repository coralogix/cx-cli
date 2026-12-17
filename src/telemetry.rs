//! Command telemetry integration for cx.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::future::Future;

use cli_otel::{CommandSession, Config, Outcome};

#[derive(Serialize, Deserialize)]
struct TelemetryPreference {
    enabled: bool,
}

fn preference_path() -> Result<std::path::PathBuf> {
    Ok(crate::config::config_dir()?.join("telemetry.toml"))
}

fn read_preference() -> Result<Option<bool>> {
    let path = preference_path()?;
    let contents = match std::fs::read_to_string(&path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error).with_context(|| format!("Could not read {}", path.display()))
        }
    };
    let preference: TelemetryPreference =
        toml::from_str(&contents).context("Invalid telemetry preference")?;
    Ok(Some(preference.enabled))
}

fn saved_preference() -> Result<bool> {
    Ok(read_preference()?.unwrap_or(true))
}

fn save_preference(enabled: bool) -> Result<()> {
    use std::io::Write;
    let path = preference_path()?;
    let dir = path.parent().context("Invalid telemetry settings path")?;
    std::fs::create_dir_all(dir)?;
    let temporary = dir.join(format!(".telemetry-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        writeln!(file, "enabled = {enabled}")?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, &path)?;
        Ok(())
    })();
    let _ = std::fs::remove_file(temporary);
    result.with_context(|| format!("Could not save {}", path.display()))
}

pub fn show_status() -> Result<()> {
    let saved = read_preference()?;
    let active = exporter_config().is_enabled();
    println!(
        "Saved preference: {}",
        match saved {
            Some(true) => "enabled",
            Some(false) => "disabled",
            None => "enabled (default)",
        }
    );
    println!(
        "Export currently: {}",
        if active {
            "enabled"
        } else {
            "disabled (check environment opt-outs and destination)"
        }
    );
    Ok(())
}

pub fn set_enabled(enabled: bool) -> Result<()> {
    save_preference(enabled)?;
    show_status()
}

pub async fn run<F>(
    build_command: impl FnOnce() -> clap::Command,
    dispatch: impl FnOnce(clap::ArgMatches) -> F,
) -> anyhow::Result<()>
where
    F: Future<Output = anyhow::Result<()>>,
{
    let config = exporter_config()
        .with_service_version(env!("CARGO_PKG_VERSION"))
        .with_bounded_command_boolean("cli.first_run")
        .with_bounded_command_boolean("cx.internal")
        .with_bounded_command_attribute("cli.output.format", &["text", "json", "toon"])
        .with_command_events(&["profile_created"])
        .with_error_categories(&[
            "auth",
            "permission",
            "api_not_found",
            "bad_request",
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
    let mut first_run = false;
    let config = if config.is_enabled() {
        let method = match crate::install_method::detect() {
            crate::install_method::InstallMethod::Brew => "brew",
            crate::install_method::InstallMethod::Curl => "curl",
            crate::install_method::InstallMethod::Unknown => "unknown",
        };
        let config = config.with_installation_method(method);
        if let Some((id, created)) = crate::version_cache::telemetry_installation_identity() {
            first_run = created;
            config.with_installation_id(id)
        } else {
            config
        }
    } else {
        config
    };
    let session = CommandSession::start(config);
    session
        .in_context(async {
            if first_run {
                cli_otel::record_attribute(cli_otel::KeyValue::new("cli.first_run", true));
            }
            if let Some(internal) = internal_traffic_flag() {
                cli_otel::record_attribute(cli_otel::KeyValue::new("cx.internal", internal));
            }
        })
        .await;
    let matches = match session.parse(build_command()) {
        Ok(matches) => matches,
        Err(error) => {
            handoff(
                session
                    .prepare_background(Outcome::from_parse_error(&error))
                    .await,
            );

            error.exit();
        }
    };
    let result = session.in_context(dispatch(matches)).await;
    handoff(session.prepare_background(classify_result(&result)).await);
    match result {
        Err(error) if error.is::<ReportedFailure>() => std::process::exit(1),
        other => other,
    }
}

fn internal_traffic_flag() -> Option<bool> {
    let value = std::env::var("CX_TELEMETRY_INTERNAL").ok()?;
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

pub fn record_output_format(output: crate::config::OutputFormat) {
    let value = match output {
        crate::config::OutputFormat::Text => "text",
        crate::config::OutputFormat::Json => "json",
        crate::config::OutputFormat::Toon => "toon",
    };
    cli_otel::record_attribute(cli_otel::KeyValue::new("cli.output.format", value));
}

const WORKER_ARG: &str = "__cx_telemetry_sender";

fn exporter_config() -> Config {
    // These values are public once compiled into cx; use an ingestion-only key.
    let default_endpoint =
        option_env!("CX_TELEMETRY_BUILD_ENDPOINT").zip(option_env!("CX_TELEMETRY_BUILD_API_KEY"));
    // TODO: Review whether CX_OTLP_* runtime overrides are needed for the public rollout.
    let preference = saved_preference();
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        "cx-integration-agent",
        reqwest::header::HeaderValue::from_static("cx-cli-otel-rust"),
    );
    headers.insert(
        "cx-integration-agent-version",
        reqwest::header::HeaderValue::from_static(cli_otel::VERSION),
    );
    headers.insert(
        "cx-source-integration-type",
        reqwest::header::HeaderValue::from_static("cx-cli"),
    );
    let config = Config::from_cli_env("cx", default_endpoint)
        .with_telemetry_enabled(preference.as_ref().copied().unwrap_or(false))
        .with_endpoint_headers(headers)
        .with_coralogix_application("cx-cli", "usage")
        .with_command_failure_logs(true);
    if preference.is_err() {
        // Invalid or unreadable settings must not be bypassed by an environment opt-in.
        config.with_consent_callback(std::sync::Arc::new(|_| false))
    } else {
        config
    }
}

/// The internal sender never starts a telemetry session or runs ordinary CLI startup.
pub fn is_worker() -> bool {
    std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new(WORKER_ARG))
}

pub async fn run_worker() {
    use std::io::Read;
    let mut frame = Vec::new();
    let read = std::io::stdin()
        .lock()
        .take((cli_otel::MAX_BACKGROUND_PAYLOAD + 5) as u64)
        .read_to_end(&mut frame);
    if read.is_err() || frame.len() < 4 {
        return;
    }
    let length = u32::from_be_bytes(frame[..4].try_into().unwrap()) as usize;
    if length == 0 || length > cli_otel::MAX_BACKGROUND_PAYLOAD || frame.len() != 4 + length {
        return;
    }
    let config = exporter_config().with_timeout(std::time::Duration::from_secs(10));
    cli_otel::export_background(config, &frame[4..]).await;
}

fn handoff(payload: Option<Vec<u8>>) {
    let Some(payload) = payload else { return };
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    handoff_to(&exe, &payload);
}

fn handoff_to(exe: &std::path::Path, payload: &[u8]) {
    use std::io::Write;
    use std::process::{Command, Stdio};
    if payload.is_empty() || payload.len() > cli_otel::MAX_BACKGROUND_PAYLOAD {
        return;
    }
    let mut command = Command::new(exe);
    command
        .arg(WORKER_ARG)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    let Ok(mut child) = command.spawn() else {
        return;
    };
    let Some(mut pipe) = child.stdin.take() else {
        return;
    };
    if !set_nonblocking(&pipe) {
        return;
    }
    let mut frame = Vec::with_capacity(4 + payload.len());
    frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    frame.extend_from_slice(payload);
    // A partial write is deliberately discarded; the worker rejects incomplete frames.
    let _complete = matches!(pipe.write(&frame), Ok(written) if written == frame.len());
}

#[cfg(unix)]
fn set_nonblocking(pipe: &std::process::ChildStdin) -> bool {
    use std::os::fd::AsRawFd;
    let fd = pipe.as_raw_fd();
    // SAFETY: fd is a valid, owned pipe handle for the duration of both calls.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        flags >= 0 && libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) >= 0
    }
}

#[cfg(windows)]
fn set_nonblocking(pipe: &std::process::ChildStdin) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Pipes::{SetNamedPipeHandleState, PIPE_NOWAIT};
    let mode = PIPE_NOWAIT;
    // SAFETY: the handle is a valid anonymous pipe and mode points to a live value.
    unsafe {
        SetNamedPipeHandleState(
            pipe.as_raw_handle().cast(),
            &mode,
            std::ptr::null(),
            std::ptr::null(),
        ) != 0
    }
}

#[cfg(not(any(unix, windows)))]
fn set_nonblocking(_: &std::process::ChildStdin) -> bool {
    false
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
                CxError::Api { status: 400, .. } => return "bad_request",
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

/// Record known team IDs only when the active credential and endpoint match the profile.
pub fn record_customer_identity(configs: &[crate::config::ResolvedConfig]) {
    if !cli_otel::is_recording_command() {
        return;
    }
    let mut account_ids = Vec::new();
    let mut user_ids = Vec::new();
    let mut account_users = Vec::new();
    for config in configs {
        if config.credentials_overridden {
            continue;
        }
        let Ok(profile) = crate::config::load_profile(&config.profile_name) else {
            continue;
        };
        if profile.region.api_endpoint().trim_end_matches('/')
            != config.endpoint.trim_end_matches('/')
        {
            continue;
        }
        let account = profile.cached_team_id.filter(|id| *id > 0);
        let user = (config.auth_kind == crate::config::AuthKind::OAuth)
            .then(|| oauth_user_id(&config.api_key, &config.endpoint))
            .flatten();
        if let Some(id) = account {
            account_ids.push(id);
        }
        if let Some(id) = &user {
            user_ids.push(id.clone());
        }
        if let (Some(account), Some(user)) = (account, user) {
            account_users.push((account, user));
        }
    }
    cli_otel::record_account_ids(&account_ids);
    cli_otel::record_user_ids(&user_ids);
    cli_otel::record_account_user_ids(&account_users);
}

/// Record a pseudonymous OAuth user when a newly created profile signs in.
pub(crate) fn record_oauth_identity(access_token: &str, endpoint: &str) {
    if !cli_otel::is_recording_command() {
        return;
    }
    if let Some(id) = oauth_user_id(access_token, endpoint) {
        cli_otel::record_user_ids(&[id]);
    }
}

/// Record an account/user pair only when both belong to the same OAuth profile.
pub(crate) fn record_oauth_account_user(access_token: &str, endpoint: &str, account: i64) {
    if !cli_otel::is_recording_command() || account <= 0 {
        return;
    }
    if let Some(id) = oauth_user_id(access_token, endpoint) {
        cli_otel::record_account_user_ids(&[(account, id)]);
    }
}

// STS user subjects are 36-byte URL-safe base64 values. Treat the token as
// unverified analytics input, never as an authentication or authorization claim.
fn oauth_user_id(access_token: &str, endpoint: &str) -> Option<String> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use sha2::{Digest, Sha256};
    let mut parts = access_token.split('.');
    let (header, payload, signature) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || header.is_empty() || signature.is_empty() || payload.len() > 16_384
    {
        return None;
    }
    let payload = URL_SAFE_NO_PAD.decode(payload).ok()?;
    let claims: serde_json::Value = serde_json::from_slice(&payload).ok()?;
    if let Some(audience) = claims.get("aud") {
        if audience.as_str() != Some("oauth2") {
            return None;
        }
    }
    let subject = claims.get("sub")?.as_str()?;
    if subject.len() != 48 || URL_SAFE_NO_PAD.decode(subject).ok()?.len() != 36 {
        return None;
    }
    let endpoint = url::Url::parse(endpoint).ok()?;
    if !matches!(endpoint.scheme(), "http" | "https") {
        return None;
    }
    let endpoint = endpoint.as_str().trim_end_matches('/');
    let mut hash = Sha256::new();
    hash.update(b"coralogix-cx-user-v1\0");
    hash.update(endpoint.as_bytes());
    hash.update(b"\0");
    hash.update(subject.as_bytes());
    Some(
        hash.finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    )
}

/// Record the authentication and storage actually saved by the init profile step.
pub fn record_created_profile(profile: &crate::config::Profile) {
    if let Some(value) = auth_method_value([profile.auth]) {
        cli_otel::record_attribute(cli_otel::KeyValue::new(cli_otel::CLI_AUTH_METHOD, value));
    }
    if let Some(value) = credential_storage_value([Some(profile.credential_storage)]) {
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
    fn sender_spawn_failure_is_ignored() {
        let missing =
            std::env::temp_dir().join(format!("cx-missing-sender-{}", std::process::id()));
        handoff_to(&missing, b"test");
    }

    #[cfg(unix)]
    #[test]
    fn full_sender_pipe_does_not_block() {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut child = Command::new("sleep")
            .arg("30")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut pipe = child.stdin.take().unwrap();
        assert!(set_nonblocking(&pipe));
        let payload = vec![0u8; cli_otel::MAX_BACKGROUND_PAYLOAD];
        let start = std::time::Instant::now();
        let written = pipe.write(&payload).unwrap_or(0);
        assert!(written < payload.len());
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
        drop(pipe);
        child.kill().unwrap();
        child.wait().unwrap();
    }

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
                    status: 400,
                    message: "private query".into(),
                }),
                "bad_request",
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

    #[tokio::test]
    async fn identity_probe_failures_keep_categories_in_spans_and_failure_logs() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        use opentelemetry_proto::tonic::collector::{
            logs::v1::ExportLogsServiceRequest, trace::v1::ExportTraceServiceRequest,
        };
        use opentelemetry_proto::tonic::common::v1::any_value::Value;
        use prost::Message;
        use wiremock::{
            matchers::{method, path},
            Mock, MockServer, ResponseTemplate,
        };
        for (status, expected) in [(401, "auth"), (403, "permission")] {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/identity/whoami"))
                .respond_with(
                    ResponseTemplate::new(status).set_body_string("private-response-sentinel"),
                )
                .expect(1)
                .mount(&server)
                .await;
            let client =
                crate::api_client::CxClient::new(server.uri(), "private-key-sentinel").unwrap();
            let error = crate::identity::verify_identity(&client).await.unwrap_err();
            assert_eq!(classify_error(&error), expected);
            let config = Config::from_env("test-cli")
                .with_endpoint(cli_otel::Endpoint::new(
                    "http://127.0.0.1:12345/v1/traces".parse().unwrap(),
                ))
                .with_telemetry_enabled(true)
                .with_error_categories(&["auth", "permission"]);
            let session = CommandSession::start(config);
            let payload = session
                .prepare_background(classify_result(&Err(error)))
                .await
                .unwrap();
            let trace = ExportTraceServiceRequest::decode(payload.as_slice()).unwrap();
            let logs = ExportLogsServiceRequest::decode(
                cli_otel::encode_command_failure_logs(&payload)
                    .unwrap()
                    .as_slice(),
            )
            .unwrap();
            for attrs in [
                &trace.resource_spans[0].scope_spans[0].spans[0].attributes,
                &logs.resource_logs[0].scope_logs[0].log_records[0].attributes,
            ] {
                assert!(attrs.iter().any(|kv| kv.key == "error.type" && matches!(kv.value.as_ref().and_then(|v| v.value.as_ref()), Some(Value::StringValue(value)) if value == expected)));
            }
            let exported = format!("{trace:?}{logs:?}");
            assert!(!exported.contains("private-key-sentinel"));
            assert!(!exported.contains("private-response-sentinel"));
        }
    }

    #[test]
    fn oauth_user_ids_are_bounded_and_scoped_to_endpoint() {
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
        let subject = URL_SAFE_NO_PAD.encode([7u8; 36]);
        let token = |aud: &str, subject: &str| {
            let payload = serde_json::json!({"aud": aud, "sub": subject});
            format!(
                "header.{}.signature",
                URL_SAFE_NO_PAD.encode(payload.to_string())
            )
        };
        let raw = token("oauth2", &subject);
        let id = oauth_user_id(&raw, "https://api.eu2.coralogix.com").unwrap();
        assert_eq!(id.len(), 64);
        assert!(!id.contains(&subject));
        assert_eq!(
            Some(id.clone()),
            oauth_user_id(&raw, "https://api.eu2.coralogix.com/")
        );
        assert_ne!(
            Some(id.clone()),
            oauth_user_id(&raw, "https://api.us2.coralogix.com")
        );
        let legacy_payload = serde_json::json!({"sub": subject});
        let legacy = format!(
            "header.{}.signature",
            URL_SAFE_NO_PAD.encode(legacy_payload.to_string())
        );
        assert_eq!(
            Some(id),
            oauth_user_id(&legacy, "https://api.eu2.coralogix.com")
        );
        assert!(oauth_user_id(&token("s2s", &subject), "https://api.eu2.coralogix.com").is_none());
        assert!(oauth_user_id(
            &token("oauth2", "person@example.com"),
            "https://api.eu2.coralogix.com"
        )
        .is_none());
        assert!(oauth_user_id("bad-token", "https://api.eu2.coralogix.com").is_none());
        assert!(oauth_user_id(&raw, "not a URL").is_none());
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
