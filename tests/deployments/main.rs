//! `cx deployments event`: body building, env auto-fill, the
//! experimental-fields gate, local validation, the ingress endpoint, and the
//! HTTP layer against a mock gateway. No real network.

mod gate;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};

use assert_cmd::Command;
use chrono::{DateTime, TimeZone, Utc};
use clap::Parser;
use serde_json::{json, Value};
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use coralogix_cli::commands::deployments::api::ingress_endpoint;
use coralogix_cli::commands::deployments::event::{build_body, EventArgs};
use coralogix_cli::commands::deployments::{cleartext_warning, read_send_key, send};
use coralogix_cli::config::Region;

// ── helpers ─────────────────────────────────────────────────────────

#[derive(Parser)]
struct TestCli {
    #[command(flatten)]
    event: EventArgs,
}

fn parse(flags: &[&str]) -> EventArgs {
    let argv = std::iter::once("cx").chain(flags.iter().copied());
    TestCli::try_parse_from(argv)
        .unwrap_or_else(|e| panic!("flags {flags:?} do not parse: {e}"))
        .event
}

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 27, 10, 0, 0)
        .single()
        .expect("valid time")
}

fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: HashMap<String, String> = pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    move |key: &str| map.get(key).cloned()
}

fn no_env() -> impl Fn(&str) -> Option<String> {
    env_of(&[])
}

fn golden(name: &str) -> Value {
    let path = format!(
        "{}/tests/deployments/golden/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The flags every event needs when no CI or OTel env fills them.
const BASE: &[&str] = &[
    "--service",
    "payments-api",
    "--environment",
    "production",
    "--revision",
    "abc123",
    "--system",
    "argocd",
    "--pipeline",
    "deploy-production",
];

fn with_base(extra: &[&str]) -> Vec<&'static str> {
    let mut v: Vec<&str> = BASE.to_vec();
    v.extend_from_slice(extra);
    // Leak for 'static: test-only, a handful of short vectors.
    v.into_iter()
        .map(|s| &*Box::leak(s.to_string().into_boxed_str()))
        .collect()
}

fn build(flags: &[&str]) -> Result<Value, String> {
    build_body(&parse(flags), &no_env(), now()).map_err(|e| e.to_string())
}

fn build_err(flags: &[&str]) -> String {
    match build(flags) {
        Ok(body) => panic!("flags {flags:?} should fail, got {body}"),
        Err(e) => e,
    }
}

const GITHUB_ENV: &[(&str, &str)] = &[
    ("GITHUB_SHA", "ffff000"),
    ("GITHUB_REPOSITORY", "org/payments"),
    ("GITHUB_SERVER_URL", "https://github.com"),
    ("GITHUB_REF_NAME", "main"),
    ("GITHUB_REF_TYPE", "branch"),
    ("GITHUB_RUN_ID", "9753949763"),
    ("GITHUB_RUN_ATTEMPT", "2"),
    ("GITHUB_WORKFLOW", "Deploy"),
];

const GITLAB_ENV: &[(&str, &str)] = &[
    ("OTEL_SERVICE_NAME", "checkout"),
    (
        "OTEL_RESOURCE_ATTRIBUTES",
        "team=web,deployment.environment.name=staging",
    ),
    ("CI_COMMIT_SHA", "def456"),
    ("CI_PROJECT_URL", "https://gitlab.com/org/checkout"),
    ("CI_PROJECT_PATH", "org/checkout"),
    ("CI_COMMIT_REF_NAME", "main"),
    ("CI_PIPELINE_ID", "123"),
    (
        "CI_PIPELINE_URL",
        "https://gitlab.com/org/checkout/-/pipelines/123",
    ),
    ("CI_JOB_NAME", "deploy-staging"),
];

const AZURE_ENV: &[(&str, &str)] = &[
    ("BUILD_SOURCEVERSION", "a1b2c3"),
    (
        "BUILD_REPOSITORY_URI",
        "https://dev.azure.com/org/proj/_git/repo",
    ),
    ("BUILD_REPOSITORY_NAME", "repo"),
    ("BUILD_REPOSITORY_PROVIDER", "TfsGit"),
    ("BUILD_SOURCEBRANCHNAME", "main"),
    ("BUILD_DEFINITIONNAME", "deploy"),
    ("BUILD_BUILDID", "77"),
    ("SYSTEM_COLLECTIONURI", "https://dev.azure.com/org/"),
    ("SYSTEM_TEAMPROJECT", "proj"),
];

// ── golden bodies ───────────────────────────────────────────────────

#[test]
fn body_with_every_flag_matches_golden() {
    let args = parse(&[
        "--phase",
        "finished",
        "--status",
        "failure",
        "--service",
        "payments-api",
        "--environment",
        "production",
        "--revision",
        "abc123",
        "--system",
        "argo_rollouts",
        "--pipeline",
        "deploy-production",
        "--release-id",
        "payments-2026.12.26-1",
        "--step",
        "2",
        "--total-steps",
        "4",
        "--weight",
        "25",
        "--strategy",
        "canary",
        "--artifact-name",
        "ghcr.io/org/payments-api",
        "--artifact-version",
        "1.42.0",
        "--artifact-digest",
        "sha256:4f53cda18c2baa0c0354bb5f9a3ecbe5ed12ab4d8e11ba873c2f11161202b945",
        "--cluster",
        "prod-eu-west-1",
        "--target-region",
        "eu-west-1",
        "--message",
        "health check failed on 2 of 5 pods",
        "--experimental-fields",
    ]);
    let body = build_body(&args, &env_of(GITHUB_ENV), now()).expect("body builds");
    assert_eq!(body, golden("finished_all_fields.json"));
}

#[test]
fn body_from_gitlab_and_otel_env_matches_golden() {
    let args = parse(&["--phase", "finished", "--status", "success"]);
    let body = build_body(&args, &env_of(GITLAB_ENV), now()).expect("body builds");
    assert_eq!(body, golden("finished_gitlab_env.json"));
}

// ── env auto-fill ───────────────────────────────────────────────────

#[test]
fn github_env_fills_revision_repo_run_and_release() {
    let args = parse(&[
        "--phase",
        "finished",
        "--status",
        "success",
        "--service",
        "payments-api",
        "--environment",
        "production",
        "--experimental-fields",
    ]);
    let body = build_body(&args, &env_of(GITHUB_ENV), now()).expect("body builds");
    let cd = &body["opsEvent"]["cdEvent"];
    assert_eq!(cd["system"], "CD_SYSTEM_GITHUB");
    assert_eq!(cd["pipeline"]["name"], "Deploy");
    assert_eq!(cd["pipeline"]["run"]["id"], "9753949763-2");
    assert_eq!(cd["vcs"]["system"], "VCS_SYSTEM_GITHUB");
    assert_eq!(cd["vcs"]["ref"]["head"]["revision"], "ffff000");
    assert_eq!(cd["vcs"]["repository"]["name"], "org/payments");
    assert_eq!(
        cd["vcs"]["repository"]["url"],
        "https://github.com/org/payments"
    );
    assert_eq!(cd["release"]["id"], "9753949763-2");
}

#[test]
fn github_run_without_attempt_uses_the_run_id() {
    let env: Vec<_> = GITHUB_ENV
        .iter()
        .copied()
        .filter(|(k, _)| *k != "GITHUB_RUN_ATTEMPT")
        .collect();
    let args = parse(&with_base(&["--phase", "finished", "--status", "success"]));
    let body = build_body(&args, &env_of(&env), now()).expect("body builds");
    assert_eq!(
        body["opsEvent"]["cdEvent"]["pipeline"]["run"]["id"],
        "9753949763"
    );
}

#[test]
fn gitlab_env_fills_release_id_with_experimental_fields() {
    let args = parse(&[
        "--phase",
        "finished",
        "--status",
        "success",
        "--experimental-fields",
    ]);
    let body = build_body(&args, &env_of(GITLAB_ENV), now()).expect("body builds");
    assert_eq!(body["opsEvent"]["cdEvent"]["release"]["id"], "123");
}

#[test]
fn azure_env_fills_revision_repo_and_run() {
    let args = parse(&[
        "--phase",
        "finished",
        "--status",
        "success",
        "--service",
        "api",
        "--environment",
        "prod",
    ]);
    let body = build_body(&args, &env_of(AZURE_ENV), now()).expect("body builds");
    let cd = &body["opsEvent"]["cdEvent"];
    assert_eq!(cd["system"], "CD_SYSTEM_AZURE_DEVOPS");
    assert_eq!(cd["pipeline"]["name"], "deploy");
    assert_eq!(cd["pipeline"]["run"]["id"], "77");
    assert_eq!(
        cd["pipeline"]["run"]["url"],
        "https://dev.azure.com/org/proj/_build/results?buildId=77"
    );
    assert_eq!(cd["vcs"]["ref"]["head"]["revision"], "a1b2c3");
    assert_eq!(cd["vcs"]["ref"]["head"]["name"], "main");
    assert_eq!(
        cd["vcs"]["repository"]["url"],
        "https://dev.azure.com/org/proj/_git/repo"
    );
    // VCS_SYSTEM_AZURE_REPOS is a new enum value: not sent without the flag,
    // and the auto-filled release id is not sent either.
    assert!(cd["vcs"].get("system").is_none(), "{cd}");
    assert!(cd.get("release").is_none(), "{cd}");
}

#[test]
fn azure_repos_vcs_system_is_sent_with_experimental_fields() {
    let args = parse(&[
        "--phase",
        "finished",
        "--status",
        "success",
        "--service",
        "api",
        "--environment",
        "prod",
        "--experimental-fields",
    ]);
    let body = build_body(&args, &env_of(AZURE_ENV), now()).expect("body builds");
    let cd = &body["opsEvent"]["cdEvent"];
    assert_eq!(cd["vcs"]["system"], "VCS_SYSTEM_AZURE_REPOS");
    assert_eq!(cd["release"]["id"], "77");
}

#[test]
fn otel_service_name_wins_over_resource_attribute() {
    let env = env_of(&[
        ("OTEL_SERVICE_NAME", "from-otel-service-name"),
        (
            "OTEL_RESOURCE_ATTRIBUTES",
            "service.name=from-attrs,deployment.environment.name=prod%20eu",
        ),
    ]);
    let args = parse(&[
        "--phase",
        "finished",
        "--status",
        "success",
        "--revision",
        "r",
        "--system",
        "argocd",
        "--pipeline",
        "p",
    ]);
    let body = build_body(&args, &env, now()).expect("body builds");
    let attrs = &body["opsEvent"]["attributes"];
    assert_eq!(attrs["service"]["name"], "from-otel-service-name");
    assert_eq!(attrs["environment"], "prod eu");
}

#[test]
fn resource_attribute_service_name_is_used_without_otel_service_name() {
    let env = env_of(&[(
        "OTEL_RESOURCE_ATTRIBUTES",
        "service.name=from-attrs,deployment.environment.name=prod",
    )]);
    let args = parse(&[
        "--phase",
        "finished",
        "--status",
        "success",
        "--revision",
        "r",
        "--system",
        "argocd",
        "--pipeline",
        "p",
    ]);
    let body = build_body(&args, &env, now()).expect("body builds");
    assert_eq!(
        body["opsEvent"]["attributes"]["service"]["name"],
        "from-attrs"
    );
}

#[test]
fn flags_win_over_env() {
    let args = parse(&[
        "--phase",
        "finished",
        "--status",
        "success",
        "--service",
        "flag-service",
        "--environment",
        "flag-env",
        "--revision",
        "flag-sha",
        "--system",
        "argocd",
        "--pipeline",
        "flag-pipeline",
    ]);
    let body = build_body(&args, &env_of(GITLAB_ENV), now()).expect("body builds");
    let event = &body["opsEvent"];
    assert_eq!(event["attributes"]["service"]["name"], "flag-service");
    assert_eq!(event["attributes"]["environment"], "flag-env");
    assert_eq!(event["cdEvent"]["system"], "CD_SYSTEM_ARGOCD");
    assert_eq!(event["cdEvent"]["pipeline"]["name"], "flag-pipeline");
    assert_eq!(
        event["cdEvent"]["vcs"]["ref"]["head"]["revision"],
        "flag-sha"
    );
}

// ── phase and status ────────────────────────────────────────────────

#[test]
fn started_sends_running() {
    let body =
        build(&with_base(&["--phase", "started", "--experimental-fields"])).expect("body builds");
    assert_eq!(
        body["opsEvent"]["cdEvent"]["pipeline"]["result"]["status"],
        "PIPELINE_RESULT_STATUS_RUNNING"
    );
    assert_eq!(
        body["opsEvent"]["description"],
        "payments-api deployment started in production"
    );
}

#[test]
fn finished_without_status_is_an_error() {
    let err = build_err(&with_base(&["--phase", "finished"]));
    assert!(err.contains("--status"), "{err}");
}

#[test]
fn started_with_status_is_an_error() {
    let err = build_err(&with_base(&[
        "--phase",
        "started",
        "--status",
        "success",
        "--experimental-fields",
    ]));
    assert!(err.contains("--status"), "{err}");
}

#[test]
fn every_status_maps_to_its_enum_name() {
    for (flag, name) in [
        ("success", "PIPELINE_RESULT_STATUS_SUCCESS"),
        ("failure", "PIPELINE_RESULT_STATUS_FAILURE"),
        ("timeout", "PIPELINE_RESULT_STATUS_TIMEOUT"),
        ("cancellation", "PIPELINE_RESULT_STATUS_CANCELLATION"),
        ("error", "PIPELINE_RESULT_STATUS_ERROR"),
        ("skip", "PIPELINE_RESULT_STATUS_SKIP"),
    ] {
        let body = build(&with_base(&["--phase", "finished", "--status", flag]))
            .unwrap_or_else(|e| panic!("{flag}: {e}"));
        assert_eq!(
            body["opsEvent"]["cdEvent"]["pipeline"]["result"]["status"], name,
            "{flag}"
        );
    }
}

// ── experimental-fields gate ────────────────────────────────────────

#[test]
fn new_fields_need_experimental_fields() {
    let cases: &[(&[&str], &str)] = &[
        (&["--phase", "started"], "--phase started"),
        (&["--release-id", "r1"], "--release-id"),
        (&["--step", "1"], "--step"),
        (&["--total-steps", "2"], "--total-steps"),
        (&["--weight", "10"], "--weight"),
        (&["--strategy", "canary"], "--strategy"),
        (&["--artifact-name", "a"], "--artifact-name"),
        (&["--artifact-version", "1"], "--artifact-version"),
        (&["--artifact-digest", "sha256:0"], "--artifact-digest"),
        (&["--cluster", "c"], "--cluster"),
        (&["--target-region", "eu-west-1"], "--target-region"),
        (&["--message", "m"], "--message"),
        (&["--system-name", "tekton"], "--system-name"),
    ];
    for (extra, named) in cases {
        let mut flags = with_base(extra);
        if !extra.contains(&"--phase") {
            flags.extend(["--phase", "finished", "--status", "success"]);
        }
        let err = build_err(&flags);
        assert!(err.contains("--experimental-fields"), "{extra:?}: {err}");
        assert!(err.contains(named), "{extra:?}: {err}");
    }
}

#[test]
fn new_cd_systems_need_experimental_fields() {
    for system in ["argo_rollouts", "flux", "other"] {
        let mut flags = vec![
            "--phase",
            "finished",
            "--status",
            "success",
            "--service",
            "s",
            "--environment",
            "e",
            "--revision",
            "r",
            "--pipeline",
            "p",
            "--system",
            system,
        ];
        if system == "other" {
            flags.extend(["--system-name", "tekton"]);
        }
        let err = build_err(&flags);
        assert!(err.contains("--experimental-fields"), "{system}: {err}");
        assert!(err.contains(system), "{system}: {err}");
    }
}

#[test]
fn existing_fields_do_not_need_experimental_fields() {
    let body =
        build(&with_base(&["--phase", "finished", "--status", "success"])).expect("body builds");
    let cd = &body["opsEvent"]["cdEvent"];
    for key in ["release", "rollout", "artifact", "target", "systemName"] {
        assert!(cd.get(key).is_none(), "{key} in {cd}");
    }
}

// ── local validation (same rules as the gateway) ───────────────────

fn finished_experimental(extra: &[&str]) -> Vec<&'static str> {
    let mut flags = with_base(&[
        "--phase",
        "finished",
        "--status",
        "success",
        "--experimental-fields",
    ]);
    flags.extend(
        extra
            .iter()
            .map(|s| &*Box::leak(s.to_string().into_boxed_str())),
    );
    flags
}

#[test]
fn step_and_total_steps_start_at_one() {
    let err = build_err(&finished_experimental(&["--step", "0"]));
    assert!(err.contains("rollout.step"), "{err}");
    let err = build_err(&finished_experimental(&["--total-steps", "0"]));
    assert!(err.contains("rollout.totalSteps"), "{err}");
}

#[test]
fn step_must_not_exceed_total_steps() {
    let err = build_err(&finished_experimental(&[
        "--step",
        "3",
        "--total-steps",
        "2",
    ]));
    assert!(err.contains("opsEvent.cdEvent.rollout.step"), "{err}");
    build(&finished_experimental(&[
        "--step",
        "2",
        "--total-steps",
        "2",
    ]))
    .expect("step == total_steps is valid");
}

#[test]
fn weight_is_zero_to_one_hundred() {
    let err = build_err(&finished_experimental(&["--weight", "101"]));
    assert!(err.contains("rollout.weightPercent"), "{err}");
    let body = build(&finished_experimental(&["--weight", "0"])).expect("0 is valid");
    assert_eq!(body["opsEvent"]["cdEvent"]["rollout"]["weightPercent"], 0);
    build(&finished_experimental(&["--weight", "100"])).expect("100 is valid");
}

#[test]
fn system_other_needs_system_name() {
    let mut flags: Vec<&str> = finished_experimental(&[])
        .into_iter()
        .filter(|f| *f != "argocd")
        .collect();
    // Replace `--system argocd` with `--system other`.
    let pos = flags
        .iter()
        .position(|f| *f == "--system")
        .expect("--system in base");
    flags.insert(pos + 1, "other");
    let err = build_err(&flags);
    assert!(err.contains("systemName"), "{err}");
    flags.extend(["--system-name", "tekton"]);
    let body = build(&flags).expect("other + name is valid");
    assert_eq!(body["opsEvent"]["cdEvent"]["system"], "CD_SYSTEM_OTHER");
    assert_eq!(body["opsEvent"]["cdEvent"]["systemName"], "tekton");
}

#[test]
fn text_fields_are_at_most_256_characters() {
    let long = "x".repeat(257);
    let max = "é".repeat(256); // characters, not bytes
    for (flag, field) in [
        ("--system-name", "systemName"),
        ("--release-id", "release.id"),
        ("--artifact-name", "artifact.name"),
        ("--artifact-version", "artifact.version"),
        ("--artifact-digest", "artifact.digest"),
        ("--cluster", "target.cluster"),
        ("--target-region", "target.region"),
    ] {
        let err = build_err(&finished_experimental(&[flag, &long]));
        assert!(err.contains(field), "{flag}: {err}");
        assert!(err.contains("256"), "{flag}: {err}");
        build(&finished_experimental(&[flag, &max]))
            .unwrap_or_else(|e| panic!("{flag} at 256 chars: {e}"));
    }
}

#[test]
fn message_is_at_most_1024_characters() {
    let err = build_err(&finished_experimental(&["--message", &"m".repeat(1025)]));
    assert!(err.contains("pipeline.result.message"), "{err}");
    assert!(err.contains("1024"), "{err}");
    build(&finished_experimental(&["--message", &"m".repeat(1024)])).expect("1024 is valid");
}

#[test]
fn missing_required_values_name_the_flag_and_env() {
    let base = ["--phase", "finished", "--status", "success"];
    let all = [
        ("--service", "payments-api"),
        ("--environment", "production"),
        ("--revision", "abc123"),
        ("--system", "argocd"),
        ("--pipeline", "deploy"),
    ];
    for (missing, hint) in [
        ("--service", "OTEL_SERVICE_NAME"),
        ("--environment", "deployment.environment.name"),
        ("--revision", "GITHUB_SHA"),
        ("--system", "--system"),
        ("--pipeline", "--pipeline"),
    ] {
        let mut flags: Vec<&str> = base.to_vec();
        for (flag, value) in all {
            if flag != missing {
                flags.extend([flag, value]);
            }
        }
        let err = build_err(&flags);
        assert!(err.contains(missing), "{missing}: {err}");
        assert!(err.contains(hint), "{missing}: {err}");
    }
}

// ── ingress endpoint per profile domain ─────────────────────────────

#[test]
fn ingress_endpoint_for_every_named_region() {
    for (region, ingress) in [
        (Region::Us1, "https://ingress.us1.coralogix.com"),
        (Region::Us2, "https://ingress.us2.coralogix.com"),
        (Region::Us3, "https://ingress.us3.coralogix.com"),
        (Region::Eu1, "https://ingress.eu1.coralogix.com"),
        (Region::Eu2, "https://ingress.eu2.coralogix.com"),
        (Region::Ap1, "https://ingress.ap1.coralogix.com"),
        (Region::Ap2, "https://ingress.ap2.coralogix.com"),
        (Region::Ap3, "https://ingress.ap3.coralogix.com"),
        (Region::Stg1, "https://ingress.stg1.coralogix.net"),
    ] {
        assert_eq!(
            ingress_endpoint(region.api_endpoint()).as_deref(),
            Ok(ingress),
            "{region}"
        );
    }
}

#[test]
fn ingress_endpoint_for_gov_ibm_and_custom_domains() {
    for (api, ingress) in [
        // FedRAMP (gov)
        (
            "https://api.gov1.coralogixgov.us",
            "https://ingress.gov1.coralogixgov.us",
        ),
        // IBM Cloud Logs: the `api` label sits after the instance id.
        (
            "https://0f1e2d3c-aaaa-bbbb-cccc-123456789abc.api.eu-de.logs.cloud.ibm.com",
            "https://0f1e2d3c-aaaa-bbbb-cccc-123456789abc.ingress.eu-de.logs.cloud.ibm.com",
        ),
        // Custom region given without a scheme, with a trailing slash.
        (
            "api.eu2.coralogix.com/",
            "https://ingress.eu2.coralogix.com",
        ),
        // A port is kept.
        (
            "https://api.myenv.coralogix.net:8443",
            "https://ingress.myenv.coralogix.net:8443",
        ),
    ] {
        assert_eq!(ingress_endpoint(api).as_deref(), Ok(ingress), "{api}");
    }
}

#[test]
fn ingress_endpoint_without_api_label_is_an_error() {
    for api in [
        "https://coralogix.mycompany.internal",
        "http://127.0.0.1:8080",
        "",
    ] {
        let err = ingress_endpoint(api).expect_err(api).to_string();
        assert!(err.contains("--ingress-url"), "{api}: {err}");
    }
}

// ── send key file ───────────────────────────────────────────────────

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_dir() -> std::path::PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("cx_deployments_test_{}_{id}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn key_file(contents: &str) -> std::path::PathBuf {
    let path = temp_dir().join("send.key");
    std::fs::write(&path, contents).expect("write key file");
    path
}

#[test]
fn send_key_is_trimmed() {
    let path = key_file("  cxtp_test_key\r\n");
    assert_eq!(read_send_key(&path).expect("key reads"), "cxtp_test_key");
}

#[test]
fn empty_or_missing_send_key_file_is_an_error() {
    let err = read_send_key(&key_file(" \n"))
        .expect_err("empty")
        .to_string();
    assert!(err.contains("empty"), "{err}");
    let missing = temp_dir().join("nope.key");
    let err = read_send_key(&missing).expect_err("missing").to_string();
    assert!(err.contains("nope.key"), "{err}");
}

// ── HTTP against a mock gateway ─────────────────────────────────────

fn install_crypto() {
    rustls::crypto::ring::default_provider()
        .install_default()
        .ok();
}

#[tokio::test]
async fn send_posts_body_with_send_key_and_returns_id() {
    install_crypto();
    let server = MockServer::start().await;
    let body = json!({ "opsEvent": { "description": "d" } });
    Mock::given(method("POST"))
        .and(path("/v1/ops-events"))
        .and(header("authorization", "Bearer test-send-key"))
        .and(body_json(&body))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "id": "550e8400-e29b-41d4-a716-446655440000" })),
        )
        .expect(1)
        .mount(&server)
        .await;

    let id = send(&server.uri(), "test-send-key", &body, None)
        .await
        .expect("send succeeds");
    assert_eq!(id, "550e8400-e29b-41d4-a716-446655440000");
}

#[tokio::test]
async fn gateway_400_surfaces_the_field_path() {
    install_crypto();
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/ops-events"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "code": 3,
            "message": "validation failed: opsEvent.cdEvent.rollout.step must be <= totalSteps",
            "details": []
        })))
        .mount(&server)
        .await;

    let err = send(&server.uri(), "k", &json!({}), None)
        .await
        .expect_err("400 is an error");
    let text = format!("{err:#}");
    assert!(text.contains("400"), "{text}");
    assert!(text.contains("opsEvent.cdEvent.rollout.step"), "{text}");
}

#[tokio::test]
async fn gateway_403_names_the_permission() {
    install_crypto();
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/ops-events"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;

    let err = send(&server.uri(), "k", &json!({}), None)
        .await
        .expect_err("403 is an error");
    let text = format!("{err:#}");
    assert!(text.contains("ops-events:AppendData"), "{text}");
}

// ── the cx binary ───────────────────────────────────────────────────

/// Env vars the command reads; cleared so a CI runner's own values do not
/// leak into the binary tests.
const READ_ENV: &[&str] = &[
    "OTEL_SERVICE_NAME",
    "OTEL_RESOURCE_ATTRIBUTES",
    "GITHUB_SHA",
    "GITHUB_REPOSITORY",
    "GITHUB_SERVER_URL",
    "GITHUB_REF_NAME",
    "GITHUB_REF_TYPE",
    "GITHUB_RUN_ID",
    "GITHUB_RUN_ATTEMPT",
    "GITHUB_WORKFLOW",
    "CI_COMMIT_SHA",
    "CI_COMMIT_TAG",
    "CI_PROJECT_URL",
    "CI_PROJECT_PATH",
    "CI_COMMIT_REF_NAME",
    "CI_PIPELINE_ID",
    "CI_PIPELINE_URL",
    "CI_PIPELINE_NAME",
    "CI_JOB_NAME",
    "BUILD_SOURCEVERSION",
    "BUILD_REPOSITORY_URI",
    "BUILD_REPOSITORY_NAME",
    "BUILD_REPOSITORY_PROVIDER",
    "BUILD_SOURCEBRANCHNAME",
    "BUILD_DEFINITIONNAME",
    "BUILD_BUILDID",
    "SYSTEM_COLLECTIONURI",
    "SYSTEM_TEAMPROJECT",
    "CX_SEND_KEY_FILE",
    "CX_PROFILE",
    "CX_REGION",
    "CX_API_KEY",
    "CX_READ_ONLY",
];

fn cx() -> Command {
    let mut cmd = Command::cargo_bin("cx").expect("cx binary builds");
    cmd.env("CX_HOME", temp_dir());
    for var in READ_ENV {
        cmd.env_remove(var);
    }
    cmd
}

fn event_flags() -> Vec<&'static str> {
    let mut v = vec![
        "deployments",
        "event",
        "--phase",
        "finished",
        "--status",
        "success",
    ];
    v.extend_from_slice(BASE);
    v
}

#[test]
fn dry_run_prints_the_body_and_needs_no_key_or_profile() {
    let mut flags = event_flags();
    flags.push("--dry-run");
    let out = cx().args(&flags).output().expect("cx runs");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stderr: {stderr}");
    let body: Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    assert_eq!(
        body["opsEvent"]["attributes"]["service"]["name"],
        "payments-api"
    );
    assert_eq!(body["opsEvent"]["cdEvent"]["system"], "CD_SYSTEM_ARGOCD");
}

#[test]
fn send_without_key_file_names_the_flag() {
    let mut flags = event_flags();
    flags.extend(["--ingress-url", "http://127.0.0.1:9"]);
    let out = cx().args(&flags).output().expect("cx runs");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("--send-key-file"), "stderr: {stderr}");
}

#[test]
fn experimental_value_without_flag_fails_before_sending() {
    let mut flags = event_flags();
    flags.extend(["--release-id", "r1", "--dry-run"]);
    let out = cx().args(&flags).output().expect("cx runs");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("--experimental-fields"), "stderr: {stderr}");
}

#[test]
fn read_only_mode_blocks_sending() {
    let mut flags = event_flags();
    flags.push("--dry-run");
    let out = cx()
        .env("CX_READ_ONLY", "1")
        .args(&flags)
        .output()
        .expect("cx runs");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("read-only"), "stderr: {stderr}");
}

#[tokio::test]
async fn binary_sends_to_ingress_url_with_the_key_file() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/ops-events"))
        .and(header("authorization", "Bearer bin-send-key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "evt-1" })))
        .expect(1)
        .mount(&server)
        .await;

    let key = key_file("bin-send-key\n");
    let uri = server.uri();
    let key_path = key.display().to_string();
    let out = tokio::task::spawn_blocking(move || {
        let mut flags: Vec<String> = event_flags().into_iter().map(String::from).collect();
        flags.extend([
            "--ingress-url".into(),
            uri,
            "--send-key-file".into(),
            key_path,
            "-o".into(),
            "json".into(),
        ]);
        cx().args(&flags).output().expect("cx runs")
    })
    .await
    .expect("join");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stderr: {stderr}");
    let resp: Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    assert_eq!(resp["id"], "evt-1");
    assert!(!stderr.contains("bin-send-key"), "key leaked: {stderr}");
}

// ── send-key hint and gov/IBM note ──────────────────────────────────

#[test]
fn missing_key_hint_points_to_the_ops_events_preset() {
    let mut flags = event_flags();
    flags.extend(["--ingress-url", "http://127.0.0.1:9"]);
    let out = cx().args(&flags).output().expect("cx runs");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("cx iam api-keys ensure --preset OpsEvents --value-file <path>"),
        "stderr: {stderr}"
    );
    assert!(!stderr.contains("SendData"), "stderr: {stderr}");
}

#[test]
fn help_points_to_the_ops_events_preset_and_gov_ibm_ingress_url() {
    let out = cx()
        .args(["deployments", "event", "--help"])
        .output()
        .expect("cx runs");
    assert!(out.status.success());
    let help = String::from_utf8_lossy(&out.stdout);
    assert!(help.contains("--preset OpsEvents"), "help: {help}");
    assert!(!help.contains("SendData"), "help: {help}");
    assert!(help.contains("gov and IBM"), "help: {help}");
}

// ── timeout, auth hint, cleartext warning ───────────────────────────

#[tokio::test]
async fn hanging_gateway_times_out() {
    install_crypto();
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/ops-events"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "id": "late" }))
                .set_delay(std::time::Duration::from_secs(10)),
        )
        .mount(&server)
        .await;

    let started = std::time::Instant::now();
    let err = send(
        &server.uri(),
        "k",
        &json!({}),
        Some(std::time::Duration::from_millis(300)),
    )
    .await
    .expect_err("a hanging gateway times out");
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    let text = format!("{err:#}");
    assert!(text.contains("timed out"), "{text}");
}

#[tokio::test]
async fn auth_failures_give_the_send_key_hint_not_profile_advice() {
    install_crypto();
    for status in [401, 403] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/ops-events"))
            .respond_with(ResponseTemplate::new(status))
            .mount(&server)
            .await;
        let err = send(&server.uri(), "k", &json!({}), None)
            .await
            .expect_err("auth failure is an error");
        let text = format!("{err:#}");
        assert!(text.contains("OpsEvents"), "{status}: {text}");
        assert!(text.contains("--send-key-file"), "{status}: {text}");
        assert!(!text.contains("cx profiles add"), "{status}: {text}");
    }
}

#[test]
fn plain_http_to_a_remote_host_warns() {
    let warning = cleartext_warning("http://ingress.example.com").expect("warns");
    assert!(warning.contains("cleartext"), "{warning}");
    for quiet in [
        "https://ingress.eu2.coralogix.com",
        "http://127.0.0.1:8080",
        "http://localhost:9",
        "http://[::1]:8080",
    ] {
        assert!(cleartext_warning(quiet).is_none(), "{quiet}");
    }
}

// ── per-profile read-only ───────────────────────────────────────────

/// A CX_HOME with a `locked` profile that has `read_only = true`. With
/// `default`, `locked` is also the default profile. Returns the home and the
/// profile file path.
fn read_only_home(default: bool) -> (std::path::PathBuf, std::path::PathBuf) {
    let home = temp_dir();
    let profiles = home.join(".cx").join("profiles");
    std::fs::create_dir_all(&profiles).expect("profiles dir");
    let profile = profiles.join("locked.toml");
    std::fs::write(&profile, "region = \"eu2\"\nread_only = true\n").expect("write profile");
    if default {
        std::fs::write(
            home.join(".cx").join("config.toml"),
            "default_profile = \"locked\"\n",
        )
        .expect("write config");
    }
    (home, profile)
}

/// Run `cx deployments event` with a send key and `extra` args, and assert
/// the per-profile read-only error. The `.invalid` region host cannot
/// resolve, so a missed check fails on DNS, never on a real gateway.
fn assert_blocked(
    home: &std::path::Path,
    profile: &std::path::Path,
    envs: &[(&str, &str)],
    extra: &[&str],
) {
    let key = key_file("ro-send-key\n");
    let mut flags: Vec<String> = event_flags().into_iter().map(String::from).collect();
    flags.extend(extra.iter().map(|s| s.to_string()));
    flags.extend([
        "--send-key-file".into(),
        key.display().to_string(),
        "--http-timeout".into(),
        "2".into(),
    ]);
    let mut cmd = cx();
    cmd.env("CX_HOME", home);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd.args(&flags).output().expect("cx runs");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{extra:?} {envs:?} sent: {stderr}");
    assert!(
        stderr.contains("read-only mode"),
        "{extra:?} {envs:?}: {stderr}"
    );
    assert!(
        stderr.contains(&profile.display().to_string()),
        "{extra:?} {envs:?}: {stderr}"
    );
}

const UNRESOLVABLE_REGION: &str = "https://api.cx-read-only-test.invalid";

#[test]
fn read_only_profile_blocks_event_with_region_flag() {
    let (home, profile) = read_only_home(false);
    assert_blocked(
        &home,
        &profile,
        &[],
        &["-p", "locked", "--region", UNRESOLVABLE_REGION],
    );
}

#[test]
fn read_only_profile_blocks_event_with_cx_region_env() {
    let (home, profile) = read_only_home(false);
    assert_blocked(
        &home,
        &profile,
        &[("CX_PROFILE", "locked"), ("CX_REGION", UNRESOLVABLE_REGION)],
        &[],
    );
}

#[test]
fn default_read_only_profile_blocks_event_with_cx_region_env() {
    let (home, profile) = read_only_home(true);
    assert_blocked(&home, &profile, &[("CX_REGION", UNRESOLVABLE_REGION)], &[]);
}

#[tokio::test]
async fn read_only_profile_blocks_event_with_ingress_url() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "evt-ro" })))
        .expect(0)
        .mount(&server)
        .await;
    let uri = server.uri();
    tokio::task::spawn_blocking(move || {
        let (home, profile) = read_only_home(false);
        assert_blocked(
            &home,
            &profile,
            &[],
            &["-p", "locked", "--ingress-url", &uri],
        );
        let (home, profile) = read_only_home(true);
        assert_blocked(&home, &profile, &[], &["--ingress-url", &uri]);
    })
    .await
    .expect("join");
}
