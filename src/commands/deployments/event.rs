//! Builds and checks the `CreateOpsEventRequest` body for `cx deployments event`.
//!
//! The body is the grpc-gateway JSON form of
//! `com.coralogixapis.opsevents.v1.CreateOpsEventRequest` (protojson: camelCase
//! keys, enum values by name). Values come from flags first, then from the
//! environment that CI systems and OpenTelemetry already set.
//!
//! The fields and enum values added by cx-api-ops-events ADR 0001 are sent only
//! with `--experimental-fields`: an older gateway rejects them with 400, and
//! producers send them only after the new gateway runs in every region.

use chrono::{DateTime, SecondsFormat, Utc};
use percent_encoding::percent_decode_str;
use serde_json::{json, Map, Value};

/// Gateway limits (ops-events-gateway `internal/transform/cd.go`).
pub const MAX_TEXT_CHARS: usize = 256;
pub const MAX_MESSAGE_CHARS: usize = 1024;
pub const MAX_WEIGHT_PERCENT: u32 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Phase {
    /// The deployment started (sends status RUNNING; needs --experimental-fields).
    Started,
    /// The deployment ended; --status says how.
    Finished,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
#[value(rename_all = "snake_case")]
pub enum Status {
    Success,
    Failure,
    Timeout,
    Cancellation,
    Error,
    Skip,
}

impl Status {
    fn enum_name(self) -> &'static str {
        match self {
            Status::Success => "PIPELINE_RESULT_STATUS_SUCCESS",
            Status::Failure => "PIPELINE_RESULT_STATUS_FAILURE",
            Status::Timeout => "PIPELINE_RESULT_STATUS_TIMEOUT",
            Status::Cancellation => "PIPELINE_RESULT_STATUS_CANCELLATION",
            Status::Error => "PIPELINE_RESULT_STATUS_ERROR",
            Status::Skip => "PIPELINE_RESULT_STATUS_SKIP",
        }
    }

    fn verb(self) -> &'static str {
        match self {
            Status::Success => "succeeded",
            Status::Failure => "failed",
            Status::Timeout => "timed out",
            Status::Cancellation => "was cancelled",
            Status::Error => "failed with an error",
            Status::Skip => "was skipped",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
#[value(rename_all = "snake_case")]
pub enum CdSystem {
    Github,
    Argocd,
    Jenkins,
    Gitlab,
    Bitbucket,
    AzureDevops,
    Spinnaker,
    /// New value: needs --experimental-fields.
    ArgoRollouts,
    /// New value: needs --experimental-fields.
    Flux,
    /// New value: needs --experimental-fields and --system-name.
    Other,
}

impl CdSystem {
    fn enum_name(self) -> &'static str {
        match self {
            CdSystem::Github => "CD_SYSTEM_GITHUB",
            CdSystem::Argocd => "CD_SYSTEM_ARGOCD",
            CdSystem::Jenkins => "CD_SYSTEM_JENKINS",
            CdSystem::Gitlab => "CD_SYSTEM_GITLAB",
            CdSystem::Bitbucket => "CD_SYSTEM_BITBUCKET",
            CdSystem::AzureDevops => "CD_SYSTEM_AZURE_DEVOPS",
            CdSystem::Spinnaker => "CD_SYSTEM_SPINNAKER",
            CdSystem::ArgoRollouts => "CD_SYSTEM_ARGO_ROLLOUTS",
            CdSystem::Flux => "CD_SYSTEM_FLUX",
            CdSystem::Other => "CD_SYSTEM_OTHER",
        }
    }

    /// The flag value, for messages.
    fn flag_value(self) -> &'static str {
        match self {
            CdSystem::Github => "github",
            CdSystem::Argocd => "argocd",
            CdSystem::Jenkins => "jenkins",
            CdSystem::Gitlab => "gitlab",
            CdSystem::Bitbucket => "bitbucket",
            CdSystem::AzureDevops => "azure_devops",
            CdSystem::Spinnaker => "spinnaker",
            CdSystem::ArgoRollouts => "argo_rollouts",
            CdSystem::Flux => "flux",
            CdSystem::Other => "other",
        }
    }

    fn is_new(self) -> bool {
        matches!(
            self,
            CdSystem::ArgoRollouts | CdSystem::Flux | CdSystem::Other
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
#[value(rename_all = "snake_case")]
pub enum Strategy {
    Rolling,
    Canary,
    BlueGreen,
    Progressive,
}

impl Strategy {
    fn enum_name(self) -> &'static str {
        match self {
            Strategy::Rolling => "ROLLOUT_STRATEGY_ROLLING",
            Strategy::Canary => "ROLLOUT_STRATEGY_CANARY",
            Strategy::BlueGreen => "ROLLOUT_STRATEGY_BLUE_GREEN",
            Strategy::Progressive => "ROLLOUT_STRATEGY_PROGRESSIVE",
        }
    }
}

/// The event flags of `cx deployments event`.
#[derive(Debug, Clone, clap::Args)]
pub struct EventArgs {
    /// started: the deployment began (status RUNNING, needs --experimental-fields).
    /// finished: it ended; set --status.
    #[arg(long, value_enum)]
    pub phase: Phase,
    /// Result of a finished deployment. Required with --phase finished.
    #[arg(long, value_enum)]
    pub status: Option<Status>,
    /// Service name. Default: OTEL_SERVICE_NAME, then service.name in OTEL_RESOURCE_ATTRIBUTES.
    #[arg(long)]
    pub service: Option<String>,
    /// Environment, such as production. Default: deployment.environment.name in OTEL_RESOURCE_ATTRIBUTES.
    #[arg(long)]
    pub environment: Option<String>,
    /// Commit deployed. Default: GITHUB_SHA, CI_COMMIT_SHA or BUILD_SOURCEVERSION.
    #[arg(long)]
    pub revision: Option<String>,
    /// CD system. Default: the CI system found in the environment.
    #[arg(long, value_enum)]
    pub system: Option<CdSystem>,
    /// Name of the CD system when --system other [experimental field].
    #[arg(long)]
    pub system_name: Option<String>,
    /// Pipeline name. Default: GITHUB_WORKFLOW, CI_PIPELINE_NAME / CI_JOB_NAME or BUILD_DEFINITIONNAME.
    #[arg(long)]
    pub pipeline: Option<String>,
    /// Release id, the same on every environment of one release [experimental field].
    /// With --experimental-fields, defaults to the CI run id.
    #[arg(long)]
    pub release_id: Option<String>,
    /// Rollout step, from 1 [experimental field].
    #[arg(long)]
    pub step: Option<u32>,
    /// Number of rollout steps, from 1 [experimental field].
    #[arg(long)]
    pub total_steps: Option<u32>,
    /// Share of traffic on the new version, 0 to 100 [experimental field].
    #[arg(long)]
    pub weight: Option<u32>,
    /// How traffic moves to the new version [experimental field].
    #[arg(long, value_enum)]
    pub strategy: Option<Strategy>,
    /// Artifact name, such as an image repository [experimental field].
    #[arg(long)]
    pub artifact_name: Option<String>,
    /// Artifact version, such as an image tag [experimental field].
    #[arg(long)]
    pub artifact_version: Option<String>,
    /// Artifact digest as <algorithm>:<hex> [experimental field].
    #[arg(long)]
    pub artifact_digest: Option<String>,
    /// Cluster deployed to [experimental field].
    #[arg(long)]
    pub cluster: Option<String>,
    /// Cloud region deployed to, such as eu-west-1 [experimental field].
    #[arg(long)]
    pub target_region: Option<String>,
    /// Short result reason, at most 1024 characters. No secrets or logs [experimental field].
    #[arg(long)]
    pub message: Option<String>,
    /// Event description. Default: "<service> deployment <result> in <environment>".
    #[arg(long)]
    pub description: Option<String>,
    /// Send the fields and values marked [experimental field], and --phase started.
    /// Use only when the ops-events gateway that accepts them runs in your region.
    #[arg(long)]
    pub experimental_fields: bool,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum EventError {
    #[error("--phase finished requires --status (success, failure, timeout, cancellation, error or skip)")]
    MissingStatus,
    #[error("--status is only for --phase finished; --phase started always sends RUNNING")]
    StatusWithStarted,
    #[error(
        "these flags need --experimental-fields: {0}. The ops-events gateway accepts \
         them only after its new version runs in every region"
    )]
    Experimental(String),
    #[error("{flag} is required{hint}")]
    Missing {
        flag: &'static str,
        hint: &'static str,
    },
    #[error("{0}")]
    Invalid(String),
}

/// The CI system the environment comes from, and what it tells us.
#[derive(Debug, Default)]
pub(crate) struct CiContext {
    system: Option<CdSystem>,
    /// `VCS_SYSTEM_*` name, and whether it is a new (gated) value.
    vcs_system: Option<(&'static str, bool)>,
    pub(crate) revision: Option<String>,
    repo_name: Option<String>,
    repo_url: Option<String>,
    ref_name: Option<String>,
    ref_type: Option<&'static str>,
    pub(crate) pipeline: Option<String>,
    pub(crate) run_id: Option<String>,
    pub(crate) run_url: Option<String>,
}

fn non_empty(env: &dyn Fn(&str) -> Option<String>, key: &str) -> Option<String> {
    env(key)
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

pub(crate) fn ci_context(env: &dyn Fn(&str) -> Option<String>) -> CiContext {
    let get = |key: &str| non_empty(env, key);
    if let Some(sha) = get("GITHUB_SHA") {
        let server = get("GITHUB_SERVER_URL").unwrap_or_else(|| "https://github.com".into());
        let server = server.trim_end_matches('/').to_string();
        let repo = get("GITHUB_REPOSITORY");
        let repo_url = repo.as_ref().map(|r| format!("{server}/{r}"));
        let run = get("GITHUB_RUN_ID");
        let attempt = get("GITHUB_RUN_ATTEMPT");
        let run_id = run.as_ref().map(|id| match &attempt {
            Some(a) => format!("{id}-{a}"),
            None => id.clone(),
        });
        let run_url = match (&repo_url, &run) {
            (Some(url), Some(id)) => Some(match &attempt {
                Some(a) => format!("{url}/actions/runs/{id}/attempts/{a}"),
                None => format!("{url}/actions/runs/{id}"),
            }),
            _ => None,
        };
        return CiContext {
            system: Some(CdSystem::Github),
            vcs_system: Some(("VCS_SYSTEM_GITHUB", false)),
            revision: Some(sha),
            repo_name: repo,
            repo_url,
            ref_name: get("GITHUB_REF_NAME"),
            ref_type: match get("GITHUB_REF_TYPE").as_deref() {
                Some("branch") => Some("VCS_REF_TYPE_BRANCH"),
                Some("tag") => Some("VCS_REF_TYPE_TAG"),
                _ => None,
            },
            pipeline: get("GITHUB_WORKFLOW"),
            run_id,
            run_url,
        };
    }
    if let Some(sha) = get("CI_COMMIT_SHA") {
        let tag = get("CI_COMMIT_TAG");
        return CiContext {
            system: Some(CdSystem::Gitlab),
            vcs_system: Some(("VCS_SYSTEM_GITLAB", false)),
            revision: Some(sha),
            repo_name: get("CI_PROJECT_PATH"),
            repo_url: get("CI_PROJECT_URL"),
            ref_type: Some(if tag.is_some() {
                "VCS_REF_TYPE_TAG"
            } else {
                "VCS_REF_TYPE_BRANCH"
            }),
            ref_name: get("CI_COMMIT_REF_NAME"),
            pipeline: get("CI_PIPELINE_NAME").or_else(|| get("CI_JOB_NAME")),
            run_id: get("CI_PIPELINE_ID"),
            run_url: get("CI_PIPELINE_URL"),
        };
    }
    if let Some(sha) = get("BUILD_SOURCEVERSION") {
        let run_id = get("BUILD_BUILDID");
        let run_url = match (
            get("SYSTEM_COLLECTIONURI"),
            get("SYSTEM_TEAMPROJECT"),
            &run_id,
        ) {
            (Some(collection), Some(project), Some(id)) => Some(format!(
                "{}/{project}/_build/results?buildId={id}",
                collection.trim_end_matches('/')
            )),
            _ => None,
        };
        let vcs_system = match get("BUILD_REPOSITORY_PROVIDER").as_deref() {
            Some("TfsGit") => Some(("VCS_SYSTEM_AZURE_REPOS", true)),
            Some("GitHub") | Some("GitHubEnterprise") => Some(("VCS_SYSTEM_GITHUB", false)),
            Some("Bitbucket") => Some(("VCS_SYSTEM_BITBUCKET", false)),
            _ => None,
        };
        return CiContext {
            system: Some(CdSystem::AzureDevops),
            vcs_system,
            revision: Some(sha),
            repo_name: get("BUILD_REPOSITORY_NAME"),
            repo_url: get("BUILD_REPOSITORY_URI"),
            ref_name: get("BUILD_SOURCEBRANCHNAME"),
            ref_type: None,
            pipeline: get("BUILD_DEFINITIONNAME"),
            run_id,
            run_url,
        };
    }
    CiContext::default()
}

/// `key` from `OTEL_RESOURCE_ATTRIBUTES` (`k=v,k=v`, values percent-encoded).
pub(crate) fn resource_attribute(
    env: &dyn Fn(&str) -> Option<String>,
    key: &str,
) -> Option<String> {
    let attrs = env("OTEL_RESOURCE_ATTRIBUTES")?;
    attrs.split(',').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        if k.trim() != key {
            return None;
        }
        let value = percent_decode_str(v.trim())
            .decode_utf8_lossy()
            .into_owned();
        (!value.is_empty()).then_some(value)
    })
}

/// The flags given that need `--experimental-fields`, by flag name.
fn experimental_flags(args: &EventArgs) -> Vec<String> {
    let mut used = Vec::new();
    if args.phase == Phase::Started {
        used.push("--phase started".to_string());
    }
    if let Some(system) = args.system.filter(|s| s.is_new()) {
        used.push(format!("--system {}", system.flag_value()));
    }
    let optional: [(&str, bool); 12] = [
        ("--system-name", args.system_name.is_some()),
        ("--release-id", args.release_id.is_some()),
        ("--step", args.step.is_some()),
        ("--total-steps", args.total_steps.is_some()),
        ("--weight", args.weight.is_some()),
        ("--strategy", args.strategy.is_some()),
        ("--artifact-name", args.artifact_name.is_some()),
        ("--artifact-version", args.artifact_version.is_some()),
        ("--artifact-digest", args.artifact_digest.is_some()),
        ("--cluster", args.cluster.is_some()),
        ("--target-region", args.target_region.is_some()),
        ("--message", args.message.is_some()),
    ];
    used.extend(
        optional
            .iter()
            .filter(|(_, set)| *set)
            .map(|(flag, _)| flag.to_string()),
    );
    used
}

fn check_len(path: &str, value: Option<&str>, limit: usize) -> Result<(), EventError> {
    match value {
        Some(v) if v.chars().count() > limit => Err(EventError::Invalid(format!(
            "opsEvent.cdEvent.{path} must be at most {limit} characters"
        ))),
        _ => Ok(()),
    }
}

/// The gateway's checks (ops-events-gateway `ValidateCdEvent`), plus the
/// schema minimum of 1 for the rollout step counts.
fn validate(args: &EventArgs, system: CdSystem) -> Result<(), EventError> {
    if system == CdSystem::Other && args.system_name.as_deref().is_none_or(str::is_empty) {
        return Err(EventError::Invalid(
            "opsEvent.cdEvent.systemName is required when system is CD_SYSTEM_OTHER: set --system-name"
                .into(),
        ));
    }
    if args.step == Some(0) {
        return Err(EventError::Invalid(
            "opsEvent.cdEvent.rollout.step must be at least 1 (--step)".into(),
        ));
    }
    if args.total_steps == Some(0) {
        return Err(EventError::Invalid(
            "opsEvent.cdEvent.rollout.totalSteps must be at least 1 (--total-steps)".into(),
        ));
    }
    if let (Some(step), Some(total)) = (args.step, args.total_steps) {
        if step > total {
            return Err(EventError::Invalid(format!(
                "opsEvent.cdEvent.rollout.step must be <= totalSteps (--step {step} > --total-steps {total})"
            )));
        }
    }
    if args.weight.is_some_and(|w| w > MAX_WEIGHT_PERCENT) {
        return Err(EventError::Invalid(
            "opsEvent.cdEvent.rollout.weightPercent must be between 0 and 100 (--weight)".into(),
        ));
    }
    let texts = [
        ("systemName", args.system_name.as_deref()),
        ("release.id", args.release_id.as_deref()),
        ("artifact.name", args.artifact_name.as_deref()),
        ("artifact.version", args.artifact_version.as_deref()),
        ("artifact.digest", args.artifact_digest.as_deref()),
        ("target.cluster", args.cluster.as_deref()),
        ("target.region", args.target_region.as_deref()),
    ];
    for (path, value) in texts {
        check_len(path, value, MAX_TEXT_CHARS)?;
    }
    check_len(
        "pipeline.result.message",
        args.message.as_deref(),
        MAX_MESSAGE_CHARS,
    )
}

/// Inserts `value` under `key` when it is set.
fn put(map: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    if let Some(v) = value {
        map.insert(key.to_string(), v);
    }
}

/// An object of the set string fields, or `None` when none is set.
fn object_of(fields: &[(&str, Option<&str>)]) -> Option<Value> {
    let map: Map<String, Value> = fields
        .iter()
        .filter_map(|(k, v)| v.map(|v| (k.to_string(), Value::String(v.to_string()))))
        .collect();
    (!map.is_empty()).then_some(Value::Object(map))
}

/// Builds the request body from the flags, falling back to `env` for values
/// CI systems and OpenTelemetry already provide.
pub fn build_body(
    args: &EventArgs,
    env: &dyn Fn(&str) -> Option<String>,
    now: DateTime<Utc>,
) -> Result<Value, EventError> {
    let status = match (args.phase, args.status) {
        (Phase::Finished, None) => return Err(EventError::MissingStatus),
        (Phase::Started, Some(_)) => return Err(EventError::StatusWithStarted),
        (Phase::Finished, Some(status)) => Some(status),
        (Phase::Started, None) => None,
    };

    let gated = experimental_flags(args);
    if !args.experimental_fields && !gated.is_empty() {
        return Err(EventError::Experimental(gated.join(", ")));
    }

    let ci = ci_context(env);
    let service = args
        .service
        .clone()
        .or_else(|| non_empty(env, "OTEL_SERVICE_NAME"))
        .or_else(|| resource_attribute(env, "service.name"))
        .ok_or(EventError::Missing {
            flag: "--service",
            hint: " (or set OTEL_SERVICE_NAME, or service.name in OTEL_RESOURCE_ATTRIBUTES)",
        })?;
    let environment = args
        .environment
        .clone()
        .or_else(|| resource_attribute(env, "deployment.environment.name"))
        .ok_or(EventError::Missing {
            flag: "--environment",
            hint: " (or set deployment.environment.name in OTEL_RESOURCE_ATTRIBUTES)",
        })?;
    let revision = args
        .revision
        .clone()
        .or_else(|| ci.revision.clone())
        .ok_or(EventError::Missing {
            flag: "--revision",
            hint: " (or run in CI with GITHUB_SHA, CI_COMMIT_SHA or BUILD_SOURCEVERSION set)",
        })?;
    let system = args.system.or(ci.system).ok_or(EventError::Missing {
        flag: "--system",
        hint: " when no CI system is found in the environment",
    })?;
    let pipeline = args
        .pipeline
        .clone()
        .or_else(|| ci.pipeline.clone())
        .ok_or(EventError::Missing {
            flag: "--pipeline",
            hint: " when no CI pipeline name is found in the environment",
        })?;

    validate(args, system)?;

    let description = args.description.clone().unwrap_or_else(|| {
        let what = status.map_or("started", Status::verb);
        format!("{service} deployment {what} in {environment}")
    });

    // pipeline
    let mut result = Map::new();
    result.insert(
        "status".into(),
        json!(status.map_or("PIPELINE_RESULT_STATUS_RUNNING", Status::enum_name)),
    );
    put(
        &mut result,
        "message",
        args.message.clone().map(Value::from),
    );
    let mut pipeline_obj = Map::new();
    pipeline_obj.insert("name".into(), json!(pipeline));
    put(
        &mut pipeline_obj,
        "run",
        object_of(&[("id", ci.run_id.as_deref()), ("url", ci.run_url.as_deref())]),
    );
    pipeline_obj.insert("result".into(), Value::Object(result));

    // vcs
    let mut vcs = Map::new();
    if let Some((name, is_new)) = ci.vcs_system {
        if !is_new || args.experimental_fields {
            vcs.insert("system".into(), json!(name));
        }
    }
    put(
        &mut vcs,
        "repository",
        object_of(&[
            ("name", ci.repo_name.as_deref()),
            ("url", ci.repo_url.as_deref()),
        ]),
    );
    let head = object_of(&[
        ("name", ci.ref_name.as_deref()),
        ("revision", Some(revision.as_str())),
    ]);
    put(&mut vcs, "ref", head.map(|h| json!({ "head": h })));
    put(&mut vcs, "type", ci.ref_type.map(Value::from));

    let mut cd = Map::new();
    cd.insert("system".into(), json!(system.enum_name()));
    put(
        &mut cd,
        "systemName",
        args.system_name.clone().map(Value::from),
    );
    cd.insert("pipeline".into(), Value::Object(pipeline_obj));
    cd.insert("vcs".into(), Value::Object(vcs));

    if args.experimental_fields {
        let release_id = args.release_id.clone().or_else(|| ci.run_id.clone());
        put(&mut cd, "release", release_id.map(|id| json!({ "id": id })));
        let mut rollout = Map::new();
        put(&mut rollout, "step", args.step.map(Value::from));
        put(
            &mut rollout,
            "totalSteps",
            args.total_steps.map(Value::from),
        );
        put(&mut rollout, "weightPercent", args.weight.map(Value::from));
        put(
            &mut rollout,
            "strategy",
            args.strategy.map(|s| Value::from(s.enum_name())),
        );
        if !rollout.is_empty() {
            cd.insert("rollout".into(), Value::Object(rollout));
        }
        put(
            &mut cd,
            "artifact",
            object_of(&[
                ("name", args.artifact_name.as_deref()),
                ("version", args.artifact_version.as_deref()),
                ("digest", args.artifact_digest.as_deref()),
            ]),
        );
        put(
            &mut cd,
            "target",
            object_of(&[
                ("cluster", args.cluster.as_deref()),
                ("region", args.target_region.as_deref()),
            ]),
        );
    }

    Ok(json!({
        "opsEvent": {
            "timestamp": now.to_rfc3339_opts(SecondsFormat::Millis, true),
            "description": description,
            "attributes": {
                "service": { "name": service },
                "environment": environment,
            },
            "cdEvent": Value::Object(cd),
        }
    }))
}
