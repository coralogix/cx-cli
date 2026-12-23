use std::process::{Command, Stdio};

use opentelemetry_proto::tonic::collector::logs::v1::ExportLogsServiceRequest;
use opentelemetry_proto::tonic::collector::trace::v1::ExportTraceServiceRequest;
use opentelemetry_proto::tonic::common::v1::any_value::Value;
use prost::Message;
use tempfile::TempDir;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn wait_for_requests(server: &MockServer, expected: usize) -> Vec<wiremock::Request> {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(8);
    loop {
        let requests = server.received_requests().await.expect("captured requests");
        if requests.len() >= expected {
            return requests;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "expected {expected} telemetry requests, got {}",
            requests.len()
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

async fn wait_for_traces(server: &MockServer, expected: usize) -> Vec<wiremock::Request> {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(8);
    loop {
        let requests = server.received_requests().await.expect("captured requests");
        let traces = requests
            .iter()
            .filter(|request| request.url.path() == "/v1/traces")
            .count();
        if traces >= expected {
            return requests;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "expected {expected} traces, got {traces}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

fn assert_ingress_headers(request: &wiremock::Request) {
    for (name, expected) in [
        ("cx-integration-agent", "cx-cli-otel-rust".to_owned()),
        (
            "cx-integration-agent-version",
            format!("v{}", cli_otel::VERSION),
        ),
        ("cx-source-integration-type", "cx-cli".to_owned()),
        ("cx-application-name", "cx-cli".to_owned()),
        ("cx-subsystem-name", "usage".to_owned()),
    ] {
        assert_eq!(
            request
                .headers
                .get(name)
                .and_then(|value| value.to_str().ok()),
            Some(expected.as_str()),
            "header {name}"
        );
    }
    assert!(!request.headers.contains_key("authorization"));
}

fn base_command(home: &TempDir) -> Command {
    let mut cx = Command::new(env!("CARGO_BIN_EXE_cx"));
    cx.env_clear()
        .env("CX_HOME", home.path())
        .env("CX_NO_UPDATE_NOTIFIER", "1")
        .env("CX_NO_SKILLS_AUTO_UPDATE", "1")
        .env("CX_TELEMETRY", "1");
    #[cfg(windows)]
    if let Some(system_root) = std::env::var_os("SystemRoot") {
        cx.env("SystemRoot", system_root);
    }
    cx
}

#[tokio::test]
async fn telemetry_v1_posts_single_span_to_loopback() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/traces"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;

    let home = TempDir::new().expect("temp home");
    let mut cx = base_command(&home);
    cx.env("CX_TELEMETRY", "1")
        .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", server.uri()))
        .env("CX_OTLP_API_KEY", "local-test-key")
        .env(
            "TRACEPARENT",
            "00-64daa49b6edd4fdf5c29b2490cd5a75a-8de89fcb53607b2b-01",
        )
        .env("TRACESTATE", "vendor=value")
        .stdin(Stdio::null())
        .args(["--profile", "private-profile-sentinel", "schema"]);

    let output = cx.output().expect("run cx");
    assert!(
        output.status.success(),
        "stdout={}\nstderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let requests = wait_for_requests(&server, 1).await;
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_ingress_headers(request);
    let trace = ExportTraceServiceRequest::decode(request.body.as_slice()).expect("OTLP trace");
    assert_eq!(trace.resource_spans.len(), 1);
    let span = &trace.resource_spans[0].scope_spans[0].spans[0];
    assert!(span.parent_span_id.is_empty() || span.parent_span_id.iter().all(|byte| *byte == 0));
    let attrs = &span.attributes;
    let value = |key: &str| {
        attrs
            .iter()
            .find(|kv| kv.key == key)
            .and_then(|kv| kv.value.as_ref())
            .and_then(|v| v.value.as_ref())
    };
    assert!(
        matches!(value("cli.command"), Some(Value::StringValue(command)) if command == "schema")
    );
    assert!(
        matches!(value("cli.flags"), Some(Value::ArrayValue(flags)) if flags.values.iter().any(|flag| matches!(&flag.value, Some(Value::StringValue(name)) if name == "--profile")))
    );
    assert!(matches!(
        value("process.interactive"),
        Some(Value::BoolValue(false))
    ));
    assert!(!format!("{trace:?}").contains("private-profile-sentinel"));
    assert!(!format!("{trace:?}").contains("local-test-key"));
}

#[tokio::test]
async fn telemetry_v1_skips_export_when_do_not_track() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/traces"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/logs"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let home = TempDir::new().expect("temp home");
    let mut cx = base_command(&home);
    cx.env("CX_TELEMETRY", "1")
        .env("DO_NOT_TRACK", "1")
        .env("CODEX_THREAD_ID", "private-session-sentinel")
        .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", server.uri()))
        .env("CX_OTLP_API_KEY", "local-test-key")
        .arg("schema");

    let output = cx.output().expect("run cx");
    assert!(output.status.success());
    assert!(!home.path().join(".cx/installation-id").exists());
}

#[tokio::test]
async fn telemetry_v1_exports_by_default_when_endpoint_configured() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/traces"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/logs"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let home = TempDir::new().expect("temp home");
    let mut cx = base_command(&home);
    cx.env_remove("CX_TELEMETRY")
        .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", server.uri()))
        .env("CX_OTLP_API_KEY", "local-test-key")
        .arg("schema");

    let output = cx.output().expect("run cx");
    wait_for_requests(&server, 1).await;
    assert!(
        output.status.success(),
        "stdout={}\nstderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[tokio::test]
async fn telemetry_ignores_generic_otel_transport_settings() {
    let collector = MockServer::start().await;
    let unrelated = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/traces"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&collector)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&unrelated)
        .await;
    let home = TempDir::new().unwrap();
    let output = base_command(&home)
        .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", collector.uri()))
        .env("CX_OTLP_API_KEY", "private-key-sentinel")
        .env("OTEL_EXPORTER_OTLP_ENDPOINT", unrelated.uri())
        .env(
            "OTEL_EXPORTER_OTLP_TRACES_ENDPOINT",
            format!("{}/v1/traces", unrelated.uri()),
        )
        .env(
            "OTEL_EXPORTER_OTLP_HEADERS",
            "authorization=Bearer unrelated",
        )
        .env("OTEL_EXPORTER_OTLP_PROTOCOL", "grpc")
        .env("OTEL_EXPORTER_OTLP_COMPRESSION", "invalid")
        .env("OTEL_EXPORTER_OTLP_TIMEOUT", "99999")
        .env("OTEL_EXPORTER_OTLP_CERTIFICATE", "/nonexistent/ca.pem")
        .arg("schema")
        .output()
        .expect("run cx");
    assert!(output.status.success());
    let requests = wait_for_requests(&collector, 1).await;
    assert!(!requests[0].headers.contains_key("authorization"));
    ExportTraceServiceRequest::decode(requests[0].body.as_slice())
        .expect("valid uncompressed trace");
}

#[tokio::test]
async fn telemetry_v1_skips_export_when_explicitly_disabled() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/traces"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/logs"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    let home = TempDir::new().expect("temp home");
    let output = base_command(&home)
        .env("CX_TELEMETRY", "0")
        .env("CLAUDE_CODE_SESSION_ID", "private-session-sentinel")
        .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", server.uri()))
        .arg("schema")
        .output()
        .expect("run cx");
    assert!(output.status.success());
    assert!(!home.path().join(".cx/installation-id").exists());
}

#[tokio::test]
async fn telemetry_classifies_help_version_and_invalid_arguments() {
    for (argument, expected_exit, is_error) in [
        ("--help", 0, false),
        ("--version", 0, false),
        ("--not-a-valid-option", 2, true),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/traces"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/logs"))
            .respond_with(ResponseTemplate::new(200))
            .expect(if is_error { 1 } else { 0 })
            .mount(&server)
            .await;
        let home = TempDir::new().expect("temp home");
        let output = base_command(&home)
            .env("CX_TELEMETRY", "1")
            .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", server.uri()))
            .arg(argument)
            .output()
            .expect("run cx");
        assert_eq!(
            output.status.code(),
            Some(expected_exit),
            "argument: {argument}"
        );
        let requests = wait_for_requests(&server, if is_error { 2 } else { 1 }).await;
        assert_eq!(requests.len(), if is_error { 2 } else { 1 });
        let trace_request = requests
            .iter()
            .find(|request| request.url.path() == "/v1/traces")
            .expect("trace request");
        assert_ingress_headers(trace_request);
        let trace =
            ExportTraceServiceRequest::decode(trace_request.body.as_slice()).expect("OTLP trace");
        let spans = &trace.resource_spans[0].scope_spans[0].spans;
        assert_eq!(spans.len(), 1);
        let attrs = &spans[0].attributes;
        assert!(attrs.iter().any(|kv| kv.key == "process.exit.code" && matches!(kv.value.as_ref().and_then(|v| v.value.as_ref()), Some(Value::IntValue(code)) if *code == i64::from(expected_exit))));
        let error = attrs.iter().find(|kv| kv.key == "error.type");
        if is_error {
            assert!(
                matches!(error.and_then(|kv| kv.value.as_ref()).and_then(|v| v.value.as_ref()), Some(Value::StringValue(value)) if value == "argument_parse")
            );
            let log_request = requests
                .iter()
                .find(|request| request.url.path() == "/v1/logs")
                .expect("log request");
            assert_ingress_headers(log_request);
            let logs =
                ExportLogsServiceRequest::decode(log_request.body.as_slice()).expect("OTLP log");
            let record = &logs.resource_logs[0].scope_logs[0].log_records[0];
            assert_eq!(record.severity_text, "ERROR");
            assert_eq!(record.trace_id, spans[0].trace_id);
            assert_eq!(record.span_id, spans[0].span_id);
            assert!(
                matches!(record.body.as_ref().and_then(|v| v.value.as_ref()), Some(Value::StringValue(value)) if value == "CLI command failed")
            );
            assert!(!format!("{record:?}").contains(argument));
        } else {
            assert!(error.is_none(), "{argument} should not be an error");
        }
    }
}

#[tokio::test]
async fn parse_exits_keep_safe_command_names_without_argument_values() {
    for (args, expected_name, expected_command, is_error) in [
        (
            vec!["init", "--help"],
            "cx init --help",
            Some("init"),
            false,
        ),
        (
            vec!["init", "--unknown-private-sentinel"],
            "cx init",
            Some("init"),
            true,
        ),
        (
            vec!["skills", "install", "--help"],
            "cx skills install --help",
            Some("skills install"),
            false,
        ),
        (
            vec!["--profile", "private-sentinel", "init", "--help"],
            "cx init --help",
            Some("init"),
            false,
        ),
        (
            vec!["--profile", "init", "skills", "install", "--help"],
            "cx skills install --help",
            Some("skills install"),
            false,
        ),
        (vec!["private-sentinel", "init", "--help"], "cx", None, true),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/traces"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/logs"))
            .respond_with(ResponseTemplate::new(200))
            .expect(if is_error { 1 } else { 0 })
            .mount(&server)
            .await;
        let home = TempDir::new().unwrap();
        let output = base_command(&home)
            .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", server.uri()))
            .args(&args)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(if is_error { 2 } else { 0 }),
            "args={args:?}"
        );
        let requests = wait_for_requests(&server, if is_error { 2 } else { 1 }).await;
        let request = requests
            .iter()
            .find(|request| request.url.path() == "/v1/traces")
            .unwrap();
        let trace = ExportTraceServiceRequest::decode(request.body.as_slice()).unwrap();
        let span = &trace.resource_spans[0].scope_spans[0].spans[0];
        assert_eq!(span.name, expected_name, "args={args:?}");
        let command = span
            .attributes
            .iter()
            .find(|kv| kv.key == "cli.command")
            .and_then(|kv| kv.value.as_ref())
            .and_then(|value| value.value.as_ref());
        match expected_command {
            Some(expected) => assert!(
                matches!(command, Some(Value::StringValue(value)) if value == expected),
                "args={args:?}"
            ),
            None => assert!(command.is_none(), "args={args:?}"),
        }
        let flags = span
            .attributes
            .iter()
            .find(|kv| kv.key == "cli.flags")
            .and_then(|kv| kv.value.as_ref())
            .and_then(|value| value.value.as_ref());
        let help_marker = matches!(flags, Some(Value::ArrayValue(array)) if array.values.iter().any(|value| matches!(&value.value, Some(Value::StringValue(value)) if value == "--help")));
        assert_eq!(help_marker, !is_error, "args={args:?}");
        let error = span
            .attributes
            .iter()
            .find(|kv| kv.key == "error.type")
            .and_then(|kv| kv.value.as_ref())
            .and_then(|value| value.value.as_ref());
        if is_error {
            assert!(matches!(error, Some(Value::StringValue(value)) if value == "argument_parse"));
            let log = requests
                .iter()
                .find(|request| request.url.path() == "/v1/logs")
                .unwrap();
            let logs = ExportLogsServiceRequest::decode(log.body.as_slice()).unwrap();
            assert!(!format!("{logs:?}").contains("private-sentinel"));
        } else {
            assert!(error.is_none());
        }
        assert!(!format!("{trace:?}").contains("private-sentinel"));
    }
}

#[tokio::test]
async fn installation_identity_connects_runs_and_failure_logs() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/traces"))
        .respond_with(ResponseTemplate::new(200))
        .expect(5)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/logs"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let home = TempDir::new().unwrap();
    std::fs::create_dir_all(home.path().join(".cx")).unwrap();
    std::fs::write(home.path().join(".cx/install-method"), "curl").unwrap();
    let endpoint = format!("{}/v1/traces", server.uri());
    let mut children = Vec::new();
    for _ in 0..4 {
        children.push(
            base_command(&home)
                .env("CX_OTLP_ENDPOINT", &endpoint)
                .env("CX_OTLP_API_KEY", "private-key-sentinel")
                .args(["--profile", "private-argument-sentinel", "schema"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
    }
    for mut child in children {
        assert!(child.wait().unwrap().success());
    }
    let result = base_command(&home)
        .env("CX_OTLP_ENDPOINT", &endpoint)
        .arg("--invalid-option-sentinel")
        .output()
        .unwrap();
    assert!(!result.status.success());
    let requests = wait_for_requests(&server, 6).await;
    let mut identities = Vec::new();
    let mut log_identity = None;
    for request in &requests {
        assert!(!request.headers.contains_key("authorization"));
        let resources = if request.url.path() == "/v1/traces" {
            let trace = ExportTraceServiceRequest::decode(request.body.as_slice()).unwrap();
            assert!(!format!("{trace:?}").contains("private-argument-sentinel"));
            assert!(!format!("{trace:?}").contains("private-key-sentinel"));
            trace.resource_spans[0]
                .resource
                .as_ref()
                .unwrap()
                .attributes
                .clone()
        } else {
            let logs = ExportLogsServiceRequest::decode(request.body.as_slice()).unwrap();
            assert!(!format!("{logs:?}").contains("invalid-option-sentinel"));
            logs.resource_logs[0]
                .resource
                .as_ref()
                .unwrap()
                .attributes
                .clone()
        };
        let field = |key: &str| {
            resources
                .iter()
                .find(|kv| kv.key == key)
                .and_then(|kv| kv.value.as_ref())
                .and_then(|v| v.value.as_ref())
                .and_then(|v| {
                    if let Value::StringValue(value) = v {
                        Some(value.clone())
                    } else {
                        None
                    }
                })
        };
        let id = field("app.installation.id").expect("installation ID");
        assert!(uuid::Uuid::parse_str(&id).is_ok());
        assert_eq!(field("cli.installation.method").as_deref(), Some("curl"));
        if request.url.path() == "/v1/traces" {
            identities.push(id);
        } else {
            log_identity = Some(id);
        }
    }
    assert_eq!(identities.len(), 5);
    assert!(identities.iter().all(|id| id == &identities[0]));
    assert_eq!(log_identity.as_deref(), Some(identities[0].as_str()));
}

#[tokio::test]
async fn unwritable_identity_is_omitted_from_export() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/traces"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let home = TempDir::new().unwrap();
    std::fs::create_dir_all(home.path().join(".cx/installation-id")).unwrap();
    let result = base_command(&home)
        .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", server.uri()))
        .arg("schema")
        .output()
        .unwrap();
    assert!(result.status.success());
    let requests = wait_for_requests(&server, 1).await;
    let trace = ExportTraceServiceRequest::decode(requests[0].body.as_slice()).unwrap();
    let attrs = &trace.resource_spans[0]
        .resource
        .as_ref()
        .unwrap()
        .attributes;
    assert!(!attrs.iter().any(|kv| kv.key == "app.installation.id"));
    assert!(attrs.iter().any(|kv| kv.key == "cli.installation.method"));
}

#[tokio::test]
async fn missing_profile_error_exports_failure_telemetry() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/traces"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/logs"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let home = TempDir::new().unwrap();
    let output = base_command(&home)
        .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", server.uri()))
        .args(["alerts", "list"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("No Coralogix profile is configured."));
    let requests = wait_for_requests(&server, 2).await;
    let trace = requests
        .iter()
        .find(|r| r.url.path() == "/v1/traces")
        .unwrap();
    let trace = ExportTraceServiceRequest::decode(trace.body.as_slice()).unwrap();
    let span = &trace.resource_spans[0].scope_spans[0].spans[0];
    assert!(!span
        .attributes
        .iter()
        .any(|kv| kv.key == "cli.credential.storage"));
    assert!(span.attributes.iter().any(|kv| kv.key == "error.type" && matches!(kv.value.as_ref().and_then(|v| v.value.as_ref()), Some(Value::StringValue(value)) if value == "no_profile")));
    let log_request = requests
        .iter()
        .find(|r| r.url.path() == "/v1/logs")
        .unwrap();
    let logs = ExportLogsServiceRequest::decode(log_request.body.as_slice()).unwrap();
    let attrs = &logs.resource_logs[0].scope_logs[0].log_records[0].attributes;
    assert!(attrs.iter().any(|kv| kv.key == "error.type" && matches!(kv.value.as_ref().and_then(|v| v.value.as_ref()), Some(Value::StringValue(value)) if value == "no_profile")));

    assert!(span
        .attributes
        .iter()
        .any(|kv| kv.key == "process.exit.code"
            && matches!(
                kv.value.as_ref().and_then(|v| v.value.as_ref()),
                Some(Value::IntValue(1))
            )));
}

#[tokio::test]
async fn credential_storage_is_exported_only_for_used_profile_credentials() {
    let collector = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/traces"))
        .respond_with(ResponseTemplate::new(200))
        .expect(3)
        .mount(&collector)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/logs"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&collector)
        .await;
    let api = MockServer::start().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(500))
        .mount(&api)
        .await;
    let home = TempDir::new().unwrap();
    let profiles = home.path().join(".cx/profiles");
    std::fs::create_dir_all(&profiles).unwrap();
    for name in ["private-profile-one", "private-profile-two"] {
        std::fs::write(profiles.join(format!("{name}.toml")), format!(
            "auth = \"api_key\"\ncredential_storage = \"file\"\napi_key = \"private-key-sentinel\"\nregion = \"{}\"\n", api.uri())).unwrap();
    }
    let endpoint = format!("{}/v1/traces", collector.uri());
    let cases: &[(&[&str], Option<&str>)] = &[
        (
            &["--profile", "private-profile-one", "alerts", "list"],
            Some("file"),
        ),
        (
            &[
                "--profile",
                "private-profile-one",
                "--profile",
                "private-profile-two",
                "alerts",
                "list",
            ],
            Some("file"),
        ),
        (
            &[
                "--profile",
                "private-profile-one",
                "--api-key",
                "private-override-sentinel",
                "alerts",
                "list",
            ],
            None,
        ),
    ];
    for (index, (args, expected)) in cases.iter().enumerate() {
        let output = base_command(&home)
            .env("CX_OTLP_ENDPOINT", &endpoint)
            .env("CX_NO_CONSOLE_LINK", "1")
            .args(*args)
            .output()
            .unwrap();
        assert!(!output.status.success());
        let requests = wait_for_traces(&collector, index + 1).await;
        let latest = requests
            .iter()
            .rev()
            .find(|request| request.url.path() == "/v1/traces")
            .unwrap();
        let trace = ExportTraceServiceRequest::decode(latest.body.as_slice()).unwrap();
        let span = &trace.resource_spans[0].scope_spans[0].spans[0];
        let value = span
            .attributes
            .iter()
            .find(|kv| kv.key == "cli.credential.storage")
            .and_then(|kv| kv.value.as_ref())
            .and_then(|v| v.value.as_ref());
        match expected {
            Some(expected) => {
                assert!(matches!(value, Some(Value::StringValue(actual)) if actual == expected))
            }
            None => assert!(value.is_none()),
        }
        assert!(span.attributes.iter().any(|kv| kv.key == "cli.auth.method" && matches!(kv.value.as_ref().and_then(|v| v.value.as_ref()), Some(Value::StringValue(value)) if value == "api_key")));
        assert!(!span
            .attributes
            .iter()
            .any(|kv| kv.key == "cx.credential.storage"));
        let data = format!("{trace:?}");
        for secret in [
            "private-key-sentinel",
            "private-profile-one",
            "private-profile-two",
            "private-override-sentinel",
        ] {
            assert!(!data.contains(secret));
        }
    }
}

#[tokio::test]
async fn credential_storage_values_on_decoded_command_spans() {
    use coralogix_cli::config::{AuthKind, CredentialStorage, ResolvedConfig};
    let collector = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/traces"))
        .respond_with(ResponseTemplate::new(200))
        .expect(4)
        .mount(&collector)
        .await;
    let cases: &[(Vec<Option<CredentialStorage>>, Option<&str>)] = &[
        (vec![Some(CredentialStorage::OsStore)], Some("os_store")),
        (
            vec![
                Some(CredentialStorage::OsStore),
                Some(CredentialStorage::OsStore),
            ],
            Some("os_store"),
        ),
        (
            vec![
                Some(CredentialStorage::File),
                Some(CredentialStorage::OsStore),
            ],
            Some("mixed"),
        ),
        (vec![None], None),
    ];
    for (storage, expected) in cases {
        let configs: Vec<_> = storage
            .iter()
            .map(|value| ResolvedConfig {
                profile_name: "private-profile-sentinel".into(),
                api_key: "private-key-sentinel".into(),
                auth_kind: AuthKind::ApiKey,
                endpoint: "https://example.com".into(),
                default_tier: coralogix_cli::Tier::Archive,
                console_url: None,
                credentials_overridden: value.is_none(),
                credential_storage: *value,
            })
            .collect();
        let endpoint =
            cli_otel::Endpoint::new(format!("{}/v1/traces", collector.uri()).parse().unwrap());
        let config = cli_otel::Config::from_env("cx")
            .with_service_version("test")
            .with_telemetry_enabled(true)
            .with_endpoint(endpoint)
            .with_bounded_command_attribute(
                cli_otel::CLI_CREDENTIAL_STORAGE,
                &["file", "os_store", "mixed"],
            )
            .with_bounded_command_attribute(
                cli_otel::CLI_AUTH_METHOD,
                &["api_key", "oauth", "mixed"],
            );
        let session = cli_otel::CommandSession::start(config);
        session
            .in_context(async { coralogix_cli::telemetry::record_authentication(&configs) })
            .await;
        session.finish(cli_otel::Outcome::completed(0)).await;
        let requests = collector.received_requests().await.unwrap();
        let trace =
            ExportTraceServiceRequest::decode(requests.last().unwrap().body.as_slice()).unwrap();
        let span = &trace.resource_spans[0].scope_spans[0].spans[0];
        let actual = span
            .attributes
            .iter()
            .find(|kv| kv.key == "cli.credential.storage")
            .and_then(|kv| kv.value.as_ref())
            .and_then(|v| v.value.as_ref());
        match expected {
            Some(expected) => {
                assert!(matches!(actual, Some(Value::StringValue(value)) if value == expected))
            }
            None => assert!(actual.is_none()),
        }
        assert!(!format!("{trace:?}").contains("private-key-sentinel"));
        assert!(!format!("{trace:?}").contains("private-profile-sentinel"));
    }
}

#[tokio::test]
async fn env_only_credentials_omit_storage_field() {
    let collector = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/traces"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&collector)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/logs"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&collector)
        .await;
    let api = MockServer::start().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(500))
        .mount(&api)
        .await;
    let home = TempDir::new().unwrap();
    let output = base_command(&home)
        .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", collector.uri()))
        .env("CX_API_KEY", "env-key-sentinel")
        .env("CX_REGION", api.uri())
        .env("CX_NO_CONSOLE_LINK", "1")
        .args(["alerts", "list"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let requests = wait_for_traces(&collector, 1).await;
    let request = requests
        .iter()
        .find(|r| r.url.path() == "/v1/traces")
        .unwrap();
    let trace = ExportTraceServiceRequest::decode(request.body.as_slice()).unwrap();
    assert!(!trace.resource_spans[0].scope_spans[0].spans[0]
        .attributes
        .iter()
        .any(|kv| kv.key == "cli.credential.storage"));
    assert!(trace.resource_spans[0].scope_spans[0].spans[0].attributes.iter().any(|kv| kv.key == "cli.auth.method" && matches!(kv.value.as_ref().and_then(|v| v.value.as_ref()), Some(Value::StringValue(value)) if value == "api_key")));
    assert!(!format!("{trace:?}").contains("env-key-sentinel"));
}

#[cfg(unix)]
#[tokio::test]
async fn skills_outcomes_are_bounded_on_exported_spans() {
    use std::os::unix::fs::PermissionsExt;
    let collector = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/traces"))
        .respond_with(ResponseTemplate::new(200))
        .expect(6)
        .mount(&collector)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/logs"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&collector)
        .await;
    let endpoint = format!("{}/v1/traces", collector.uri());
    let bin = TempDir::new().unwrap();
    let script = r##"#!/bin/sh
case "$*" in
  --version) echo v1; exit 0 ;;
  *" ls "*) echo '[]'; exit 0 ;;
  *" add "*)
    case "$FAKE_MODE:$*" in
      fail:*) echo 'private-installer-output-sentinel' >&2; exit 1 ;;
      fallback:*'#v'*) echo "couldn't find remote ref" >&2; exit 1 ;;
      *) exit 0 ;;
    esac ;;
esac
exit 1
"##;
    let npx = bin.path().join("npx");
    std::fs::write(&npx, script).unwrap();
    std::fs::set_permissions(&npx, std::fs::Permissions::from_mode(0o755)).unwrap();
    type SkillsCase<'a> = (
        &'a str,
        &'a [&'a str],
        &'a str,
        Option<&'a str>,
        Option<&'a str>,
        Option<&'a str>,
    );
    let cases: &[SkillsCase<'_>] = &[
        (
            "success",
            &[
                "skills",
                "install",
                "--local",
                "--agent",
                "claude-code",
                "--agent",
                "unknown-secret-agent",
            ],
            "install",
            Some("local"),
            Some("installed"),
            None,
        ),
        (
            "fallback",
            &["skills", "install", "--global"],
            "install",
            Some("global"),
            Some("installed"),
            Some("default_branch"),
        ),
        (
            "fail",
            &["skills", "install", "--global"],
            "install",
            Some("global"),
            Some("installer_failed"),
            None,
        ),
        (
            "missing",
            &["skills", "install", "--global"],
            "install",
            Some("global"),
            Some("npx_missing"),
            None,
        ),
        (
            "success",
            &["skills", "auto-refresh"],
            "auto_refresh",
            Some("global"),
            Some("installed"),
            None,
        ),
        (
            "fail",
            &["skills", "auto-refresh"],
            "auto_refresh",
            Some("global"),
            Some("installer_failed"),
            None,
        ),
    ];
    for (index, (mode, args, trigger, scope, outcome, expected_version)) in cases.iter().enumerate()
    {
        let home = TempDir::new().unwrap();
        let path = if *mode == "missing" {
            home.path()
        } else {
            bin.path()
        };
        let output = base_command(&home)
            .env("CX_OTLP_ENDPOINT", &endpoint)
            .env("PATH", path)
            .env("FAKE_MODE", mode)
            .args(*args)
            .output()
            .unwrap();
        assert_eq!(
            output.status.success(),
            matches!(*mode, "success" | "fallback") || args.contains(&"auto-refresh")
        );
        let requests = wait_for_traces(&collector, index + 1).await;
        let trace = requests
            .iter()
            .rev()
            .find(|r| r.url.path() == "/v1/traces")
            .unwrap();
        let trace = ExportTraceServiceRequest::decode(trace.body.as_slice()).unwrap();
        let span = &trace.resource_spans[0].scope_spans[0].spans[0];
        let field = |key: &str| {
            span.attributes
                .iter()
                .find(|v| v.key == key)
                .and_then(|v| v.value.as_ref())
                .and_then(|v| v.value.as_ref())
        };
        assert!(
            matches!(field("cx.skills.trigger"), Some(Value::StringValue(value)) if value == trigger)
        );
        assert!(
            matches!(field("cx.skills.scope"), Some(Value::StringValue(value)) if Some(value.as_str()) == *scope)
        );
        assert!(
            matches!(field("cx.skills.outcome"), Some(Value::StringValue(value)) if Some(value.as_str()) == *outcome)
        );
        if *mode == "missing" {
            assert!(field("cx.skills.version").is_none());
        } else {
            let release = format!("v{}", env!("CARGO_PKG_VERSION"));
            let expected = expected_version.unwrap_or(&release);
            assert!(
                matches!(field("cx.skills.version"), Some(Value::StringValue(value)) if value == expected),
                "mode={mode} actual={:?} expected={expected} attrs={:?}",
                field("cx.skills.version"),
                span.attributes
            );
        }
        if *mode == "success" && args.contains(&"--agent") {
            let Some(Value::ArrayValue(agents)) = field("cx.skills.agents") else {
                panic!("missing agents")
            };
            assert_eq!(agents.values.len(), 1);
            assert!(
                matches!(&agents.values[0].value, Some(Value::StringValue(value)) if value == "claude-code")
            );
        } else {
            assert!(field("cx.skills.agents").is_none());
        }
        let serialized = format!("{trace:?}");
        assert!(!serialized.contains("unknown-secret-agent"));
        assert!(!serialized.contains("private-installer-output-sentinel"));
        assert!(!serialized.contains(&home.path().display().to_string()));
    }
}

#[cfg(unix)]
#[tokio::test]
async fn init_skills_skip_and_already_installed_are_exported() {
    use std::os::unix::fs::PermissionsExt;
    let collector = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/traces"))
        .respond_with(ResponseTemplate::new(200))
        .expect(2)
        .mount(&collector)
        .await;
    let api = MockServer::start().await;
    let bin = TempDir::new().unwrap();
    let npx = bin.path().join("npx");
    std::fs::write(&npx, "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 1; exit 0; fi\nif [ \"$3\" = \"ls\" ]; then echo '[{\"name\":\"cx-alerts\",\"source\":\"coralogix/cx-cli\"}]'; exit 0; fi\nexit 0\n").unwrap();
    std::fs::set_permissions(&npx, std::fs::Permissions::from_mode(0o755)).unwrap();
    for (index, (flag, expected)) in [
        ("--no-skills", "skipped"),
        ("--global-skills", "already_installed"),
    ]
    .into_iter()
    .enumerate()
    {
        let home = TempDir::new().unwrap();
        let output = base_command(&home)
            .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", collector.uri()))
            .env("CX_CREDENTIAL_STORAGE", "file")
            .env("PATH", bin.path())
            .args([
                "init",
                "--url",
                &api.uri(),
                "--api-key",
                "private-init-secret",
                flag,
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let requests = wait_for_traces(&collector, index + 1).await;
        let trace =
            ExportTraceServiceRequest::decode(requests.last().unwrap().body.as_slice()).unwrap();
        let span = &trace.resource_spans[0].scope_spans[0].spans[0];
        let field = |key: &str| {
            span.attributes
                .iter()
                .find(|kv| kv.key == key)
                .and_then(|kv| kv.value.as_ref())
                .and_then(|v| v.value.as_ref())
        };
        assert!(
            matches!(field("cli.auth.method"), Some(Value::StringValue(value)) if value == "api_key")
        );
        assert!(
            matches!(field("cli.credential.storage"), Some(Value::StringValue(value)) if value == "file")
        );
        assert!(
            matches!(field("cx.skills.trigger"), Some(Value::StringValue(value)) if value == "init")
        );
        assert!(
            matches!(field("cx.skills.outcome"), Some(Value::StringValue(value)) if value == expected)
        );
        if flag == "--global-skills" {
            assert!(
                matches!(field("cx.skills.scope"), Some(Value::StringValue(value)) if value == "global")
            );
        } else {
            assert!(field("cx.skills.scope").is_none());
        }
        assert!(field("cx.skills.version").is_none());
        assert!(!format!("{trace:?}").contains("private-init-secret"));
    }
}

#[tokio::test]
async fn init_existing_profile_records_storage_despite_ignored_overrides() {
    for override_key in [false, true] {
        let collector = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/traces"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&collector)
            .await;
        let home = TempDir::new().unwrap();
        let profiles = home.path().join(".cx/profiles");
        std::fs::create_dir_all(&profiles).unwrap();
        std::fs::write(profiles.join("default.toml"),
            "auth = \"api_key\"\ncredential_storage = \"file\"\napi_key = \"private-stored-key\"\nregion = \"http://127.0.0.1:1\"\n").unwrap();
        let mut command = base_command(&home);
        command
            .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", collector.uri()))
            .args(["init", "--no-skills"]);
        if override_key {
            command.env("CX_API_KEY", "private-override-key");
        }
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let requests = wait_for_traces(&collector, 1).await;
        let trace = ExportTraceServiceRequest::decode(requests[0].body.as_slice()).unwrap();
        let attrs = &trace.resource_spans[0].scope_spans[0].spans[0].attributes;
        assert!(attrs.iter().any(|kv| kv.key == "cli.auth.method" && matches!(kv.value.as_ref().and_then(|v| v.value.as_ref()), Some(Value::StringValue(value)) if value == "api_key")));
        let storage = attrs.iter().find(|kv| kv.key == "cli.credential.storage");
        // Init ignores credential overrides when the profile already exists.
        assert!(
            matches!(storage.and_then(|kv| kv.value.as_ref()).and_then(|v| v.value.as_ref()), Some(Value::StringValue(value)) if value == "file")
        );
        let exported = format!("{trace:?}");
        assert!(!exported.contains("private-stored-key"));
        assert!(!exported.contains("private-override-key"));
    }
}

#[cfg(unix)]
#[tokio::test]
async fn skills_interactive_success_does_not_claim_install_or_scope() {
    use std::os::unix::fs::PermissionsExt;
    let collector = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/traces"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&collector)
        .await;
    let home = TempDir::new().unwrap();
    let bin = TempDir::new().unwrap();
    let npx = bin.path().join("npx");
    std::fs::write(&npx, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&npx, std::fs::Permissions::from_mode(0o755)).unwrap();
    let output = base_command(&home)
        .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", collector.uri()))
        .env("PATH", bin.path())
        .args(["skills", "install", "--interactive"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let requests = wait_for_traces(&collector, 1).await;
    let trace = ExportTraceServiceRequest::decode(requests[0].body.as_slice()).unwrap();
    let attrs = &trace.resource_spans[0].scope_spans[0].spans[0].attributes;
    assert!(attrs.iter().any(|kv| kv.key == "cx.skills.trigger" && matches!(kv.value.as_ref().and_then(|v| v.value.as_ref()), Some(Value::StringValue(value)) if value == "install")));
    for key in ["cx.skills.scope", "cx.skills.outcome", "cx.skills.agents"] {
        assert!(!attrs.iter().any(|kv| kv.key == key));
    }
}

#[cfg(unix)]
#[tokio::test]
async fn skills_telemetry_respects_both_opt_outs() {
    use std::os::unix::fs::PermissionsExt;
    let collector = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/traces"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&collector)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/logs"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&collector)
        .await;
    let bin = TempDir::new().unwrap();
    let npx = bin.path().join("npx");
    std::fs::write(&npx, "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 1; elif [ \"$3\" = \"ls\" ]; then echo '[]'; fi\nexit 0\n").unwrap();
    std::fs::set_permissions(&npx, std::fs::Permissions::from_mode(0o755)).unwrap();
    for (name, value) in [("DO_NOT_TRACK", "1"), ("CX_TELEMETRY", "0")] {
        let home = TempDir::new().unwrap();
        let output = base_command(&home)
            .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", collector.uri()))
            .env(name, value)
            .env("PATH", bin.path())
            .args(["skills", "install", "--global"])
            .output()
            .unwrap();
        assert!(output.status.success());
    }
}

#[tokio::test]
async fn auth_methods_are_recorded_on_command_spans() {
    use coralogix_cli::config::{AuthKind, ResolvedConfig};
    let collector = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/traces"))
        .respond_with(ResponseTemplate::new(200))
        .expect(3)
        .mount(&collector)
        .await;
    for (methods, expected) in [
        (vec![AuthKind::ApiKey], "api_key"),
        (vec![AuthKind::OAuth], "oauth"),
        (vec![AuthKind::ApiKey, AuthKind::OAuth], "mixed"),
    ] {
        let configs: Vec<_> = methods
            .into_iter()
            .map(|auth_kind| ResolvedConfig {
                profile_name: "private-profile-sentinel".into(),
                api_key: "private-key-sentinel".into(),
                auth_kind,
                endpoint: "https://example.com".into(),
                default_tier: coralogix_cli::Tier::Archive,
                console_url: None,
                credentials_overridden: false,
                credential_storage: None,
            })
            .collect();
        let endpoint =
            cli_otel::Endpoint::new(format!("{}/v1/traces", collector.uri()).parse().unwrap());
        let config = cli_otel::Config::from_env("cx")
            .with_service_version("test")
            .with_telemetry_enabled(true)
            .with_endpoint(endpoint)
            .with_bounded_command_attribute(
                cli_otel::CLI_AUTH_METHOD,
                &["api_key", "oauth", "mixed"],
            );
        let session = cli_otel::CommandSession::start(config);
        session
            .in_context(async { coralogix_cli::telemetry::record_authentication(&configs) })
            .await;
        session.finish(cli_otel::Outcome::completed(0)).await;
        let requests = collector.received_requests().await.unwrap();
        let trace =
            ExportTraceServiceRequest::decode(requests.last().unwrap().body.as_slice()).unwrap();
        let attrs = &trace.resource_spans[0].scope_spans[0].spans[0].attributes;
        assert!(attrs.iter().any(|kv| kv.key == "cli.auth.method" && matches!(kv.value.as_ref().and_then(|v| v.value.as_ref()), Some(Value::StringValue(value)) if value == expected)));
        assert!(!format!("{trace:?}").contains("private-key-sentinel"));
        assert!(!format!("{trace:?}").contains("private-profile-sentinel"));
    }
}

#[tokio::test]
async fn agent_sessions_are_hashed_per_installation_in_exported_spans() {
    let collector = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/traces"))
        .respond_with(ResponseTemplate::new(200))
        .expect(5)
        .mount(&collector)
        .await;
    let home = TempDir::new().unwrap();
    let other_home = TempDir::new().unwrap();
    let invalid_home = TempDir::new().unwrap();
    std::fs::create_dir_all(invalid_home.path().join(".cx/installation-id")).unwrap();
    let endpoint = format!("{}/v1/traces", collector.uri());
    let cases = [
        (&home, "CODEX_THREAD_ID"),
        (&home, "CODEX_THREAD_ID"),
        (&home, "CLAUDE_CODE_SESSION_ID"),
        (&other_home, "CODEX_THREAD_ID"),
        (&invalid_home, "CODEX_THREAD_ID"),
    ];
    let raw = "private-session-sentinel-123";
    let mut hashes = Vec::new();
    for (index, (home, variable)) in cases.into_iter().enumerate() {
        let output = base_command(home)
            .env("CX_OTLP_ENDPOINT", &endpoint)
            .env(variable, raw)
            .arg("schema")
            .output()
            .unwrap();
        assert!(output.status.success());
        let requests = wait_for_traces(&collector, index + 1).await;
        let trace =
            ExportTraceServiceRequest::decode(requests.last().unwrap().body.as_slice()).unwrap();
        let span = &trace.resource_spans[0].scope_spans[0].spans[0];
        let value = |key: &str| {
            span.attributes
                .iter()
                .find(|kv| kv.key == key)
                .and_then(|kv| kv.value.as_ref())
                .and_then(|v| v.value.as_ref())
        };
        let expected_agent = if variable == "CODEX_THREAD_ID" {
            "codex"
        } else {
            "claude-code"
        };
        assert!(
            matches!(value("cli.agent.name"), Some(Value::StringValue(agent)) if agent == expected_agent)
        );
        hashes.push(match value("cli.agent.session.id") {
            Some(Value::StringValue(hash)) => {
                assert_eq!(hash.len(), 64);
                Some(hash.clone())
            }
            None => None,
            other => panic!("unexpected session attribute: {other:?}"),
        });
        assert!(!format!("{trace:?}").contains(raw));
    }
    assert!(hashes[0].is_some());
    assert_eq!(hashes[0], hashes[1]);
    assert_ne!(hashes[0], hashes[2]);
    assert_ne!(hashes[0], hashes[3]);
    assert!(hashes[4].is_none());
}

#[tokio::test]
async fn query_bad_request_is_distinct_from_server_failure() {
    for (status, expected) in [(400, "bad_request"), (500, "api")] {
        let collector = MockServer::start().await;
        for endpoint in ["/v1/traces", "/v1/logs"] {
            Mock::given(method("POST"))
                .and(path(endpoint))
                .respond_with(ResponseTemplate::new(200))
                .expect(1)
                .mount(&collector)
                .await;
        }
        let api = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/v1/dataprime/query"))
            .respond_with(ResponseTemplate::new(status).set_body_string("private-server-detail"))
            .expect(1)
            .mount(&api)
            .await;
        let home = TempDir::new().unwrap();
        let profiles = home.path().join(".cx/profiles");
        std::fs::create_dir_all(&profiles).unwrap();
        std::fs::write(profiles.join("private-profile-sentinel.toml"), format!(
            "auth = \"api_key\"\ncredential_storage = \"file\"\napi_key = \"private-key-sentinel\"\nregion = \"{}\"\n", api.uri())).unwrap();
        let output = base_command(&home)
            .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", collector.uri()))
            .env("CX_NO_CONSOLE_LINK", "1")
            .args([
                "--profile",
                "private-profile-sentinel",
                "logs",
                "source logs | filter private-query-sentinel",
            ])
            .output()
            .unwrap();
        assert!(!output.status.success());
        let requests = wait_for_requests(&collector, 2).await;
        let trace = ExportTraceServiceRequest::decode(
            requests
                .iter()
                .find(|r| r.url.path() == "/v1/traces")
                .unwrap()
                .body
                .as_slice(),
        )
        .unwrap();
        let logs = ExportLogsServiceRequest::decode(
            requests
                .iter()
                .find(|r| r.url.path() == "/v1/logs")
                .unwrap()
                .body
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
        for secret in [
            "private-profile-sentinel",
            "private-key-sentinel",
            "private-query-sentinel",
            "private-server-detail",
        ] {
            assert!(!exported.contains(secret));
        }
    }
}

#[tokio::test]
async fn api_failure_categories_are_safe_in_spans_and_logs() {
    for (status, expected) in [
        (400, "bad_request"),
        (401, "auth"),
        (403, "permission"),
        (404, "api_not_found"),
        (500, "api"),
    ] {
        let collector = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/traces"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&collector)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/logs"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&collector)
            .await;
        let api = MockServer::start().await;
        Mock::given(wiremock::matchers::any())
            .respond_with(
                ResponseTemplate::new(status).set_body_string("private-response-sentinel"),
            )
            .mount(&api)
            .await;
        let home = TempDir::new().unwrap();
        let profiles = home.path().join(".cx/profiles");
        std::fs::create_dir_all(&profiles).unwrap();
        std::fs::write(profiles.join("private-profile-sentinel.toml"), format!("auth = \"api_key\"\ncredential_storage = \"file\"\napi_key = \"private-key-sentinel\"\nregion = \"{}\"\n", api.uri())).unwrap();
        let output = base_command(&home)
            .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", collector.uri()))
            .env("CX_NO_CONSOLE_LINK", "1")
            .args(["--profile", "private-profile-sentinel", "alerts", "list"])
            .output()
            .unwrap();
        assert!(!output.status.success());
        let requests = wait_for_requests(&collector, 2).await;
        let trace_request = requests
            .iter()
            .find(|r| r.url.path() == "/v1/traces")
            .unwrap();
        let log_request = requests
            .iter()
            .find(|r| r.url.path() == "/v1/logs")
            .unwrap();
        let trace = ExportTraceServiceRequest::decode(trace_request.body.as_slice()).unwrap();
        let logs = ExportLogsServiceRequest::decode(log_request.body.as_slice()).unwrap();
        let span = &trace.resource_spans[0].scope_spans[0].spans[0];
        let log = &logs.resource_logs[0].scope_logs[0].log_records[0];
        for attrs in [&span.attributes, &log.attributes] {
            assert!(attrs.iter().any(|kv| kv.key == "error.type" && matches!(kv.value.as_ref().and_then(|v| v.value.as_ref()), Some(Value::StringValue(value)) if value == expected)), "status={status} expected={expected} attrs={attrs:?}");
        }
        let output = format!("{trace:?}{logs:?}");
        for secret in [
            "private-profile-sentinel",
            "private-key-sentinel",
            "private-response-sentinel",
        ] {
            assert!(!output.contains(secret));
        }
    }
}

#[tokio::test]
async fn network_and_timeout_failures_use_bounded_categories() {
    for (timeout, expected) in [(false, "network"), (true, "timeout")] {
        let collector = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/traces"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&collector)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/logs"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&collector)
            .await;
        let api = MockServer::start().await;
        if timeout {
            Mock::given(wiremock::matchers::any())
                .respond_with(
                    ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(3)),
                )
                .mount(&api)
                .await;
        }
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let unavailable = format!("http://{}", closed.local_addr().unwrap());
        drop(closed);
        let address = if timeout { api.uri() } else { unavailable };
        // Windows can take longer than one second to report a refused connection.
        // Give that case time to produce a network error; keep the timeout case short.
        let http_timeout = if timeout { "1" } else { "10" };
        let home = TempDir::new().unwrap();
        let profiles = home.path().join(".cx/profiles");
        std::fs::create_dir_all(&profiles).unwrap();
        std::fs::write(profiles.join("test.toml"), format!("auth = \"api_key\"\ncredential_storage = \"file\"\napi_key = \"private-key-sentinel\"\nregion = \"{address}\"\n")).unwrap();
        let output = base_command(&home)
            .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", collector.uri()))
            .env("CX_NO_CONSOLE_LINK", "1")
            .args([
                "--profile",
                "test",
                "--http-timeout",
                http_timeout,
                "alerts",
                "list",
            ])
            .output()
            .unwrap();
        assert!(!output.status.success());
        let requests = wait_for_requests(&collector, 2).await;
        let trace_request = requests
            .iter()
            .find(|r| r.url.path() == "/v1/traces")
            .unwrap();
        let log_request = requests
            .iter()
            .find(|r| r.url.path() == "/v1/logs")
            .unwrap();
        let trace = ExportTraceServiceRequest::decode(trace_request.body.as_slice()).unwrap();
        let logs = ExportLogsServiceRequest::decode(log_request.body.as_slice()).unwrap();
        let attrs = &trace.resource_spans[0].scope_spans[0].spans[0].attributes;
        let log_attrs = &logs.resource_logs[0].scope_logs[0].log_records[0].attributes;
        for attrs in [attrs, log_attrs] {
            assert!(attrs.iter().any(|kv| kv.key == "error.type" && matches!(kv.value.as_ref().and_then(|v| v.value.as_ref()), Some(Value::StringValue(value)) if value == expected)), "expected {expected}: {attrs:?}");
        }
        assert!(!format!("{trace:?}{logs:?}").contains("private-key-sentinel"));
    }
}

#[tokio::test]
async fn multi_profile_total_failure_uses_generic_category() {
    let collector = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/traces"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&collector)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/logs"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&collector)
        .await;
    let api = MockServer::start().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(401))
        .mount(&api)
        .await;
    let home = TempDir::new().unwrap();
    let profiles = home.path().join(".cx/profiles");
    std::fs::create_dir_all(&profiles).unwrap();
    for name in ["alpha", "beta"] {
        std::fs::write(profiles.join(format!("{name}.toml")), format!("auth = \"api_key\"\ncredential_storage = \"file\"\napi_key = \"private-key\"\nregion = \"{}\"\n", api.uri())).unwrap();
    }
    let output = base_command(&home)
        .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", collector.uri()))
        .env("CX_NO_CONSOLE_LINK", "1")
        .args(["--profile", "alpha", "--profile", "beta", "alerts", "list"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let requests = wait_for_requests(&collector, 2).await;
    let trace = requests
        .iter()
        .find(|r| r.url.path() == "/v1/traces")
        .unwrap();
    let trace = ExportTraceServiceRequest::decode(trace.body.as_slice()).unwrap();
    let attrs = &trace.resource_spans[0].scope_spans[0].spans[0].attributes;
    assert!(attrs.iter().any(|kv| kv.key == "error.type" && matches!(kv.value.as_ref().and_then(|v| v.value.as_ref()), Some(Value::StringValue(value)) if value == "error")));
}

#[tokio::test]
async fn background_export_does_not_delay_help_or_failure_output() {
    let collector = MockServer::start().await;
    for path in ["/v1/traces", "/v1/logs"] {
        Mock::given(method("POST"))
            .and(path_matcher(path))
            .respond_with(ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(15)))
            .expect(if path == "/v1/traces" { 2 } else { 1 })
            .mount(&collector)
            .await;
    }
    let home = TempDir::new().unwrap();
    for (args, expected_exit) in [
        (vec!["init", "--help"], 0),
        (vec!["init", "--unknown-private-sentinel"], 2),
    ] {
        let mut command = base_command(&home);
        command
            .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", collector.uri()))
            .args(args);
        let output = tokio::time::timeout(
            std::time::Duration::from_secs(12),
            tokio::process::Command::from(command).output(),
        )
        .await
        .expect("cx waited for the collector")
        .unwrap();
        assert_eq!(output.status.code(), Some(expected_exit));
    }
    let requests = wait_for_requests(&collector, 3).await;
    let traces: Vec<_> = requests
        .iter()
        .filter(|r| r.url.path() == "/v1/traces")
        .map(|r| ExportTraceServiceRequest::decode(r.body.as_slice()).unwrap())
        .collect();
    assert_eq!(traces.len(), 2);
    assert!(traces
        .iter()
        .all(|trace| trace.resource_spans[0].scope_spans[0].spans.len() == 1));
    assert!(!format!("{traces:?}").contains("private-sentinel"));
    let log = requests
        .iter()
        .find(|r| r.url.path() == "/v1/logs")
        .unwrap();
    let logs = ExportLogsServiceRequest::decode(log.body.as_slice()).unwrap();
    let record = &logs.resource_logs[0].scope_logs[0].log_records[0];
    assert!(traces.iter().any(|trace| {
        let span = &trace.resource_spans[0].scope_spans[0].spans[0];
        record.trace_id == span.trace_id && record.span_id == span.span_id
    }));
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
}

// Avoid shadowing the imported `path` matcher in the loop above.
fn path_matcher(value: &str) -> impl wiremock::Match {
    path(value.to_owned())
}

#[tokio::test]
async fn background_worker_drops_incomplete_and_invalid_frames() {
    use std::io::Write;
    let collector = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&collector)
        .await;
    let home = TempDir::new().unwrap();
    for frame in [
        vec![0, 0, 0, 5, 1, 2],
        vec![255, 255, 255, 255],
        vec![0, 0, 0, 1, 255],
    ] {
        let mut child = base_command(&home)
            .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", collector.uri()))
            .arg("__cx_telemetry_sender")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(&frame).unwrap();
        assert!(child.wait().unwrap().success());
    }
}

#[tokio::test]
async fn background_worker_stops_waiting_after_ten_seconds() {
    use std::io::Write;
    let collector = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/traces"))
        .respond_with(ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(14)))
        .expect(1)
        .mount(&collector)
        .await;
    let endpoint = format!("{}/v1/traces", collector.uri());
    let config = cli_otel::Config::from_env("test-cli")
        .with_endpoint(cli_otel::Endpoint::new(endpoint.parse().unwrap()))
        .with_telemetry_enabled(true);
    let session = cli_otel::CommandSession::start(config);
    let payload = session
        .prepare_background(cli_otel::Outcome::completed(0))
        .await
        .unwrap();
    let home = TempDir::new().unwrap();
    let mut child = base_command(&home)
        .env("CX_OTLP_ENDPOINT", &endpoint)
        .arg("__cx_telemetry_sender")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input
        .write_all(&(payload.len() as u32).to_be_bytes())
        .unwrap();
    input.write_all(&payload).unwrap();
    drop(input);
    wait_for_requests(&collector, 1).await;
    let start = std::time::Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(12),
            "sender failed to time out; collector received {} requests",
            collector.received_requests().await.unwrap().len()
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(start.elapsed() >= std::time::Duration::from_secs(7));
    wait_for_requests(&collector, 1).await;
}

#[tokio::test]
async fn customer_identity_tracks_profiles_without_cross_pairing_or_leaks() {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    let api = MockServer::start().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(500).set_body_string("private-response-sentinel"))
        .mount(&api)
        .await;
    let other_api = MockServer::start().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(500))
        .mount(&other_api)
        .await;
    let home = TempDir::new().unwrap();
    let profiles = home.path().join(".cx/profiles");
    std::fs::create_dir_all(&profiles).unwrap();
    let subjects = [
        URL_SAFE_NO_PAD.encode([1u8; 36]),
        URL_SAFE_NO_PAD.encode([2u8; 36]),
    ];
    let mut tokens = Vec::new();
    for (name, team, subject) in [
        ("private-alpha", 11, &subjects[0]),
        ("private-beta", 22, &subjects[1]),
    ] {
        let body = serde_json::json!({"aud": "oauth2", "sub": subject});
        let token = format!(
            "header.{}.signature",
            URL_SAFE_NO_PAD.encode(body.to_string())
        );
        std::fs::write(profiles.join(format!("{name}.toml")), format!(
            "auth = \"o_auth\"\ncredential_storage = \"file\"\nregion = \"{}\"\noauth_client_id = \"test-client\"\ncached_team_id = {team}\n[oauth_tokens]\naccess_token = \"{token}\"\nexpiry = 4102444800\n", api.uri())).unwrap();
        tokens.push(token);
    }
    std::fs::write(profiles.join("private-api.toml"), format!(
        "auth = \"api_key\"\ncredential_storage = \"file\"\napi_key = \"private-api-key\"\nregion = \"{}\"\ncached_team_id = 33\n", api.uri())).unwrap();
    let cases: Vec<(Vec<String>, bool)> = vec![
        (
            vec![
                "--profile",
                "private-alpha",
                "--profile",
                "private-beta",
                "--profile",
                "private-api",
                "alerts",
                "list",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            true,
        ),
        (
            vec![
                "--profile",
                "private-alpha",
                "--api-key",
                "private-override",
                "alerts",
                "list",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            false,
        ),
        (
            vec![
                "--profile".to_owned(),
                "private-alpha".to_owned(),
                "--region".to_owned(),
                other_api.uri(),
                "alerts".to_owned(),
                "list".to_owned(),
            ],
            false,
        ),
    ];
    for (args, expected_ids) in cases {
        let collector = MockServer::start().await;
        for endpoint in ["/v1/traces", "/v1/logs"] {
            Mock::given(method("POST"))
                .and(path(endpoint))
                .respond_with(ResponseTemplate::new(200))
                .expect(1)
                .mount(&collector)
                .await;
        }
        let output = base_command(&home)
            .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", collector.uri()))
            .env("CX_NO_CONSOLE_LINK", "1")
            .args(&args)
            .output()
            .unwrap();
        assert!(!output.status.success());
        let requests = wait_for_requests(&collector, 2).await;
        let trace = ExportTraceServiceRequest::decode(
            requests
                .iter()
                .find(|r| r.url.path() == "/v1/traces")
                .unwrap()
                .body
                .as_slice(),
        )
        .unwrap();
        let logs = ExportLogsServiceRequest::decode(
            requests
                .iter()
                .find(|r| r.url.path() == "/v1/logs")
                .unwrap()
                .body
                .as_slice(),
        )
        .unwrap();
        let attrs = &trace.resource_spans[0].scope_spans[0].spans[0].attributes;
        let get_array = |key: &str| -> Option<Vec<String>> {
            attrs
                .iter()
                .find(|kv| kv.key == key)
                .and_then(|kv| kv.value.as_ref())
                .and_then(|v| v.value.as_ref())
                .and_then(|v| match v {
                    Value::ArrayValue(array) => Some(
                        array
                            .values
                            .iter()
                            .filter_map(|v| match &v.value {
                                Some(Value::StringValue(value)) => Some(value.clone()),
                                _ => None,
                            })
                            .collect(),
                    ),
                    _ => None,
                })
        };
        if expected_ids {
            assert_eq!(
                get_array("cli.account.id").unwrap_or_else(|| panic!(
                    "missing accounts: stderr={} span={trace:?}",
                    String::from_utf8_lossy(&output.stderr)
                )),
                ["11", "22", "33"]
            );
            let users = get_array("cli.user.id").unwrap();
            let pairs = get_array("cli.account_user.id").unwrap();
            assert_eq!(users.len(), 2);
            assert!(users.iter().all(|user| user.len() == 64));
            assert_eq!(pairs.len(), 2);
            assert!(pairs.iter().any(|pair| pair.starts_with("11:")));
            assert!(pairs.iter().any(|pair| pair.starts_with("22:")));
            assert!(!pairs.iter().any(|pair| pair.starts_with("33:")));
            assert!(pairs
                .iter()
                .all(|pair| users.contains(&pair.split_once(':').unwrap().1.to_owned())));
        } else {
            assert!(get_array("cli.account.id").is_none());
            assert!(get_array("cli.user.id").is_none());
            assert!(get_array("cli.account_user.id").is_none());
        }
        let exported = format!("{trace:?}{logs:?}");
        for secret in [
            "private-alpha",
            "private-beta",
            "private-api",
            "private-api-key",
            "private-override",
            "private-response-sentinel",
            &subjects[0],
            &subjects[1],
        ] {
            assert!(!exported.contains(secret), "exported private value");
        }
        for token in &tokens {
            assert!(!exported.contains(token), "exported OAuth token");
        }
    }
}

#[tokio::test]
async fn saved_telemetry_controls_honor_environment_opt_outs() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/traces"))
        .respond_with(ResponseTemplate::new(200))
        .expect(2)
        .mount(&server)
        .await;
    let home = TempDir::new().unwrap();
    let endpoint = format!("{}/v1/traces", server.uri());
    let invoke = |args: &[&str], extra: &[(&str, &str)]| {
        let mut cmd = base_command(&home);
        cmd.env_remove("CX_TELEMETRY")
            .env("CX_OTLP_ENDPOINT", &endpoint)
            .args(args);
        for (key, value) in extra {
            cmd.env(key, value);
        }
        cmd.output().unwrap()
    };
    let default_status = base_command(&home)
        .env_remove("CX_TELEMETRY")
        .args(["telemetry", "status"])
        .output()
        .unwrap();
    assert!(default_status.status.success());
    let text = String::from_utf8_lossy(&default_status.stdout);
    assert!(text.contains("Saved preference: enabled (default)"));
    assert!(text.contains("Export currently: disabled"));
    let disabled = invoke(&["telemetry", "disable"], &[]);
    assert!(disabled.status.success());
    assert!(String::from_utf8_lossy(&disabled.stdout).contains("Saved preference: disabled"));
    let status = invoke(&["telemetry", "status"], &[]);
    assert!(String::from_utf8_lossy(&status.stdout).contains("Export currently: disabled"));
    assert!(invoke(&["schema"], &[]).status.success());
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(server.received_requests().await.unwrap().is_empty());
    assert!(invoke(&["schema"], &[("CX_TELEMETRY", "1")])
        .status
        .success());
    wait_for_requests(&server, 1).await;
    assert!(
        invoke(&["schema"], &[("CX_TELEMETRY", "1"), ("DO_NOT_TRACK", "1")])
            .status
            .success()
    );
    let enabled = invoke(&["telemetry", "enable"], &[("CX_TELEMETRY", "0")]);
    assert!(enabled.status.success());
    assert!(String::from_utf8_lossy(&enabled.stdout).contains("Saved preference: enabled"));
    assert!(String::from_utf8_lossy(&enabled.stdout).contains("Export currently: disabled"));
    assert!(invoke(&["schema"], &[]).status.success());
    wait_for_requests(&server, 2).await;
}

#[tokio::test]
async fn init_reports_first_run_internal_format_and_profile_event() {
    let collector = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/traces"))
        .respond_with(ResponseTemplate::new(200))
        .expect(3)
        .mount(&collector)
        .await;
    let api = MockServer::start().await;
    let home = TempDir::new().unwrap();
    for index in 0..3 {
        let mut cmd = base_command(&home);
        cmd.env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", collector.uri()))
            .env("CX_CREDENTIAL_STORAGE", "file");
        if index == 0 {
            cmd.env("CX_TELEMETRY_INTERNAL", "1").args([
                "init",
                "--url",
                &api.uri(),
                "--api-key",
                "private-init-secret",
                "--no-skills",
            ]);
        } else if index == 1 {
            cmd.env("CX_TELEMETRY_INTERNAL", "private-internal-sentinel")
                .args(["init", "--no-skills"]);
        } else {
            cmd.env("CX_TELEMETRY_INTERNAL", "0").args([
                "profiles",
                "add",
                "default",
                "--force",
                "--url",
                &api.uri(),
                "--api-key",
                "private-init-secret",
            ]);
        }
        let output = cmd.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let requests = wait_for_traces(&collector, index + 1).await;
        let trace =
            ExportTraceServiceRequest::decode(requests.last().unwrap().body.as_slice()).unwrap();
        let span = &trace.resource_spans[0].scope_spans[0].spans[0];
        let field = |name: &str| {
            span.attributes
                .iter()
                .find(|kv| kv.key == name)
                .and_then(|kv| kv.value.as_ref())
                .and_then(|v| v.value.as_ref())
        };
        assert!(
            matches!(field("cli.output.format"), Some(Value::StringValue(value)) if value == "text")
        );
        if index == 0 {
            assert!(matches!(
                field("cli.first_run"),
                Some(Value::BoolValue(true))
            ));
            assert!(matches!(field("cx.internal"), Some(Value::BoolValue(true))));
            assert!(span
                .events
                .iter()
                .any(|event| event.name == "profile_created" && event.attributes.is_empty()));
        } else {
            assert!(field("cli.first_run").is_none());
            if index == 1 {
                assert!(field("cx.internal").is_none());
            } else {
                assert!(matches!(
                    field("cx.internal"),
                    Some(Value::BoolValue(false))
                ));
            }
            assert!(!span
                .events
                .iter()
                .any(|event| event.name == "profile_created"));
        }
        assert!(!format!("{trace:?}").contains("private-init-secret"));
        assert!(!format!("{trace:?}").contains("private-internal-sentinel"));
    }
}

#[tokio::test]
async fn effective_output_formats_are_reported_as_fixed_values() {
    let api = MockServer::start().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(500))
        .mount(&api)
        .await;
    for format in ["text", "json", "toon"] {
        let collector = MockServer::start().await;
        for endpoint in ["/v1/traces", "/v1/logs"] {
            Mock::given(method("POST"))
                .and(path(endpoint))
                .respond_with(ResponseTemplate::new(200))
                .expect(1)
                .mount(&collector)
                .await;
        }
        let home = TempDir::new().unwrap();
        let profiles = home.path().join(".cx/profiles");
        std::fs::create_dir_all(&profiles).unwrap();
        std::fs::write(profiles.join("default.toml"), format!(
            "auth = \"api_key\"\ncredential_storage = \"file\"\napi_key = \"private-output-key\"\nregion = \"{}\"\n", api.uri())).unwrap();
        let output = base_command(&home)
            .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", collector.uri()))
            .env("CX_NO_CONSOLE_LINK", "1")
            .args(["--output", format, "alerts", "list"])
            .output()
            .unwrap();
        assert!(!output.status.success());
        let requests = wait_for_requests(&collector, 2).await;
        let trace = ExportTraceServiceRequest::decode(
            requests
                .iter()
                .find(|r| r.url.path() == "/v1/traces")
                .unwrap()
                .body
                .as_slice(),
        )
        .unwrap();
        let attrs = &trace.resource_spans[0].scope_spans[0].spans[0].attributes;
        assert!(attrs.iter().any(|kv| kv.key == "cli.output.format" && matches!(kv.value.as_ref().and_then(|v| v.value.as_ref()), Some(Value::StringValue(value)) if value == format)));
        assert!(!format!("{trace:?}").contains("private-output-key"));
    }
}

#[tokio::test]
async fn invalid_telemetry_settings_fail_closed_and_can_be_repaired() {
    let collector = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&collector)
        .await;
    let home = TempDir::new().unwrap();
    let dir = home.path().join(".cx");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("telemetry.toml"), "enabled = not-a-boolean").unwrap();
    let endpoint = format!("{}/v1/traces", collector.uri());
    let output = base_command(&home)
        .env("CX_OTLP_ENDPOINT", &endpoint)
        .arg("schema")
        .output()
        .unwrap();
    assert!(output.status.success());
    let status = base_command(&home)
        .env("CX_OTLP_ENDPOINT", &endpoint)
        .args(["telemetry", "status"])
        .output()
        .unwrap();
    assert!(!status.status.success());
    let repair = base_command(&home)
        .env_remove("CX_TELEMETRY")
        .args(["telemetry", "disable"])
        .output()
        .unwrap();
    assert!(repair.status.success());
    assert!(std::fs::read_to_string(dir.join("telemetry.toml"))
        .unwrap()
        .contains("enabled = false"));
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
}

#[tokio::test]
async fn unwritable_telemetry_preference_fails_without_overwriting_existing_state() {
    let collector = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&collector)
        .await;
    let home = TempDir::new().unwrap();
    let path = home.path().join(".cx/telemetry.toml");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join("keep"), "preserve").unwrap();
    let output = base_command(&home)
        .env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", collector.uri()))
        .args(["telemetry", "disable"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(
        std::fs::read_to_string(path.join("keep")).unwrap(),
        "preserve"
    );
    assert!(std::fs::read_dir(home.path().join(".cx"))
        .unwrap()
        .all(|entry| !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".telemetry-")));
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
}
