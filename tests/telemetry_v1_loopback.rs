use std::process::{Command, Stdio};

use opentelemetry_proto::tonic::collector::logs::v1::ExportLogsServiceRequest;
use opentelemetry_proto::tonic::collector::trace::v1::ExportTraceServiceRequest;
use opentelemetry_proto::tonic::common::v1::any_value::Value;
use prost::Message;
use tempfile::TempDir;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn base_command(home: &TempDir) -> Command {
    let mut cx = Command::new(env!("CARGO_BIN_EXE_cx"));
    cx.env_clear()
        .env("CX_HOME", home.path())
        .env("CX_NO_UPDATE_NOTIFIER", "1")
        .env("CX_NO_SKILLS_AUTO_UPDATE", "1");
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
    let requests = server.received_requests().await.expect("captured requests");
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert!(!request.headers.contains_key("authorization"));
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
    // A configured endpoint enables export unless the user opts out.
    cx.env("CX_OTLP_ENDPOINT", format!("{}/v1/traces", server.uri()))
        .env("CX_OTLP_API_KEY", "local-test-key")
        .arg("schema");

    let output = cx.output().expect("run cx");
    assert!(
        output.status.success(),
        "stdout={}\nstderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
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
        let requests = server.received_requests().await.expect("captured requests");
        assert_eq!(requests.len(), if is_error { 2 } else { 1 });
        let trace_request = requests
            .iter()
            .find(|request| request.url.path() == "/v1/traces")
            .expect("trace request");
        assert!(!trace_request.headers.contains_key("authorization"));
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
            assert!(!log_request.headers.contains_key("authorization"));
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
    let requests = server.received_requests().await.unwrap();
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
    let requests = server.received_requests().await.unwrap();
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
    let requests = server.received_requests().await.unwrap();
    let trace = requests
        .iter()
        .find(|r| r.url.path() == "/v1/traces")
        .unwrap();
    let trace = ExportTraceServiceRequest::decode(trace.body.as_slice()).unwrap();
    let span = &trace.resource_spans[0].scope_spans[0].spans[0];
    assert!(span
        .attributes
        .iter()
        .any(|kv| kv.key == "process.exit.code"
            && matches!(
                kv.value.as_ref().and_then(|v| v.value.as_ref()),
                Some(Value::IntValue(1))
            )));
}
