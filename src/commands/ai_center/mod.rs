//! `cx ai-center` — Coralogix AI Center (AI v3) configuration commands.
//!
//! Read/write access to the AI application inventory, configured evaluations/policies,
//! coverage, custom evaluations, model pricing and the daily-computed insights - the
//! configuration that is *not* in span telemetry. Telemetry (GenAI spans) is queried
//! separately via `cx spans`.
//! See the `cx-ai-center` skill.

pub mod api;
pub mod code_agents;
pub mod code_agents_summary;
pub mod insights;

use std::collections::HashSet;
use std::sync::{Arc, OnceLock};

use anyhow::{bail, Result};
use clap::builder::PossibleValue;
use clap::ValueEnum;
use colored::Colorize;
use serde_json::{json, Map, Value};
use toon_format::encode_default as toon_encode;

use crate::config::OutputFormat;
use crate::error::CxError;
use crate::execution::{fan_out, report_errors_and_collect_successes, ExecutionTarget};
use crate::render;
use api::AiCenterApi;
use insights::{InsightArea, InsightDashboard, InsightFilters, InsightTab};

// ── Shared helpers ──────────────────────────────────────────────────

fn read_from_file(path: &str) -> Result<Value> {
    let raw = if path == "-" {
        eprintln!("{}", "Reading JSON definition from stdin...".dimmed());
        use std::io::Read;
        let mut buf = String::new();
        std::io::stdin().read_to_string(&mut buf)?;
        buf
    } else {
        eprintln!(
            "{}",
            format!("Reading JSON definition from {path}...").dimmed()
        );
        std::fs::read_to_string(path)?
    };
    Ok(serde_json::from_str(&raw)?)
}

/// The create fields the skill's shared `configuration.md` spells in snake_case.
const CREATE_FIELDS: [(&str, &str); 4] = [
    ("is_enabled", "isEnabled"),
    ("policy_type", "policyType"),
    ("should_include_system_prompt", "shouldIncludeSystemPrompt"),
    ("application_ids", "applicationIds"),
];

/// Accept both spellings of the top-level create fields; the API takes camelCase only.
fn camel_case_create(mut body: Value) -> Result<Value> {
    if let Some(fields) = body.as_object_mut() {
        for (snake, camel) in CREATE_FIELDS {
            if let Some(value) = fields.remove(snake) {
                if fields.insert(camel.into(), value).is_some() {
                    bail!("give either `{snake}` or `{camel}`, not both");
                }
            }
        }
    }
    Ok(body)
}

fn to_param_refs(params: &[(String, String)]) -> Vec<(&str, &str)> {
    params
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect()
}

/// Render a list of JSON rows + a text table across the three output formats.
fn emit_table(
    all_json: &[Value],
    rows: Vec<Vec<String>>,
    headers: &[&str],
    include_profile: bool,
    output: OutputFormat,
    empty_msg: &str,
) -> Result<()> {
    match output {
        OutputFormat::Json => render::render_json(all_json)?,
        OutputFormat::Toon => {
            let toon =
                toon_encode(&all_json).map_err(|e| anyhow::anyhow!("TOON encoding failed: {e}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => {
            if rows.is_empty() {
                render::print_no_results(empty_msg);
                return Ok(());
            }
            render::render_table(headers, rows, include_profile);
        }
    }
    Ok(())
}

/// Render one JSON object per profile (get / coverage / pricing / write results).
fn emit_objects(
    all: &[Value],
    include_profile: bool,
    output: OutputFormat,
    empty_msg: &str,
) -> Result<()> {
    match output {
        OutputFormat::Json => render::render_json_auto(all)?,
        OutputFormat::Toon => {
            let toon =
                toon_encode(&all).map_err(|e| anyhow::anyhow!("TOON encoding failed: {e}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => {
            render::render_get_text(all, include_profile, empty_msg, None::<&dyn Fn(&Value)>)?;
        }
    }
    Ok(())
}

/// Read a string field off a raw item for a text-table column ("" if absent).
fn col<'a>(item: &'a Value, key: &str) -> &'a str {
    item.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Tag a raw item with its profile (multi-profile mode) and return it.
fn tag_item(mut item: Value, include_profile: bool, profile: &str) -> Value {
    if include_profile {
        if let Some(obj) = item.as_object_mut() {
            obj.insert("profile".into(), Value::String(profile.to_string()));
        }
    }
    item
}

/// Collect per-profile `Value` results, printing per-profile errors to stderr and
/// tagging each object with its profile in multi-profile mode.
fn collect_objects(
    per_profile: Vec<(String, Result<Value>)>,
    include_profile: bool,
) -> Result<Vec<Value>> {
    let mut all: Vec<Value> = Vec::new();
    for (profile, mut val) in report_errors_and_collect_successes(per_profile)? {
        if include_profile {
            render::tag_get_result(&mut val, &profile);
        }
        all.push(val);
    }
    Ok(all)
}

// ── Applications ────────────────────────────────────────────────────

pub async fn run_applications_list(
    targets: &[Arc<ExecutionTarget>],
    page_size: Option<u32>,
    page_offset: Option<u32>,
    evaluation_types: &[PrebuiltEvaluationType],
    output: OutputFormat,
) -> Result<()> {
    eprintln!("{}", "Fetching AI applications...".dimmed());
    let include_profile = targets.len() > 1;

    let mut params: Vec<(String, String)> = Vec::new();
    for t in evaluation_types {
        params.push(("evaluationTypes".into(), api_name(t)));
    }

    let per_profile = fan_out(targets, |t| {
        let params = params.clone();
        async move {
            let api = AiCenterApi::new(&t.client);
            list_pages(&params, page_size, page_offset, async |p| {
                Ok(api.list_applications(p).await?)
            })
            .await
        }
    })
    .await;

    let mut all_json: Vec<Value> = Vec::new();
    let mut rows: Vec<Vec<String>> = Vec::new();
    for (profile, items) in report_errors_and_collect_successes(per_profile)? {
        // Applications have no create/update/delete in this CLI - list/get are
        // the only entry points - so the Application Catalog link is attached
        // here rather than gated behind a mutation (same reasoning as `usage`).
        // Print it to stderr once per profile; skip when there are no
        // applications, since there's nothing to view.
        if !items.is_empty() {
            crate::execution::emit_console_link_for_profile(targets, &profile, |b| {
                crate::console_url::ai_center_applications_url(b)
            })
            .await;
        }
        for item in items {
            rows.push(vec![
                profile.clone(),
                col(&item, "id").to_string(),
                col(&item, "application").to_string(),
                col(&item, "subsystem").to_string(),
                render::bool_display(item.get("guardrailsIntegrated").and_then(Value::as_bool)),
            ]);
            let item = tag_item(item, include_profile, &profile);
            all_json.push(item);
        }
    }

    emit_table(
        &all_json,
        rows,
        &["ID", "Application", "Subsystem", "Guarded"],
        include_profile,
        output,
        "No AI applications found.",
    )
}

pub async fn run_applications_get(
    targets: &[Arc<ExecutionTarget>],
    id: &str,
    output: OutputFormat,
) -> Result<()> {
    eprintln!("{}", format!("Fetching AI application {id}...").dimmed());
    let include_profile = targets.len() > 1;
    let id = id.to_string();

    let per_profile = fan_out(targets, |t| {
        let id = id.clone();
        async move {
            let api = AiCenterApi::new(&t.client);
            Ok(api.get_application(&id).await?)
        }
    })
    .await;

    let mut all: Vec<Value> = Vec::new();
    for (profile, val) in report_errors_and_collect_successes(per_profile)? {
        let mut val = unwrap_one(&val).clone();
        if include_profile {
            render::tag_get_result(&mut val, &profile);
        }
        // A single application deep-links to its drilldown page, keyed by the
        // `application` + `subsystem` query params (there is no path-param
        // route for one application in the console). Fall back to the catalog
        // page if the response omits `application`.
        let application = val
            .get("application")
            .and_then(Value::as_str)
            .map(str::to_string);
        let subsystem = col(&val, "subsystem").to_string();
        crate::execution::emit_console_link_for_profile(
            targets,
            &profile,
            |b| match &application {
                Some(app) => crate::console_url::ai_center_application_url(b, app, &subsystem),
                None => crate::console_url::ai_center_applications_url(b),
            },
        )
        .await;
        all.push(val);
    }
    // A list, like `applications list`, even for one application.
    if output == OutputFormat::Json {
        return render::render_json(&all);
    }
    emit_objects(&all, include_profile, output, "AI application not found.")
}

// ── Evaluations ─────────────────────────────────────────────────────

/// The evaluation-type value that selects custom evaluations; every other value is prebuilt.
const CUSTOM_EVALUATION_TYPE: &str = "CUSTOM_EVALUATION";

/// The AI v3 `EvaluationType` enum (`com/coralogixapis/ai/v3/evaluation_configs.proto`)
/// without `CUSTOM_EVALUATION`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PrebuiltEvaluationType {
    AllowedTopics,
    Competition,
    HallucinationCompleteness,
    HallucinationContextAdherence,
    HallucinationContextRelevance,
    HallucinationCorrectness,
    HallucinationTaskAdherence,
    LanguageMismatch,
    Pii,
    PromptInjection,
    RestrictedTopics,
    Sexism,
    SqlAllowedTables,
    SqlHallucination,
    SqlLoad,
    SqlReadOnly,
    SqlRestrictedTables,
    Toxicity,
}

/// A prebuilt evaluation type or `CUSTOM_EVALUATION`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvaluationType {
    Prebuilt(PrebuiltEvaluationType),
    CustomEvaluation,
}

impl ValueEnum for EvaluationType {
    fn value_variants<'a>() -> &'a [Self] {
        static ALL: OnceLock<Vec<EvaluationType>> = OnceLock::new();
        ALL.get_or_init(|| {
            PrebuiltEvaluationType::value_variants()
                .iter()
                .copied()
                .map(Self::Prebuilt)
                .chain([Self::CustomEvaluation])
                .collect()
        })
    }

    fn to_possible_value(&self) -> Option<PossibleValue> {
        match self {
            Self::Prebuilt(t) => t.to_possible_value(),
            Self::CustomEvaluation => Some(PossibleValue::new(CUSTOM_EVALUATION_TYPE)),
        }
    }
}

/// The API enum name of a value, e.g. `PII`.
pub fn api_name<T: ValueEnum>(value: &T) -> String {
    value
        .to_possible_value()
        .map(|v| v.get_name().to_string())
        .unwrap_or_default()
}

/// The API's maximum page size; it returns 200 by default.
const PAGE_SIZE: usize = 1000;
/// Backstop for a server that ignores `pageOffset`.
const MAX_PAGES: usize = 50;

/// One page when the caller asks for one, else every page; offset paging can repeat a
/// row, so repeated ids are dropped.
async fn list_pages<F>(
    params: &[(String, String)],
    page_size: Option<u32>,
    page_offset: Option<u32>,
    fetch: F,
) -> Result<Vec<Value>>
where
    F: AsyncFn(&[(&str, &str)]) -> Result<Vec<Value>>,
{
    let mut params = params.to_vec();
    if page_size.is_some() || page_offset.is_some() {
        if let Some(n) = page_size {
            params.push(("pageSize".into(), n.to_string()));
        }
        if let Some(n) = page_offset {
            params.push(("pageOffset".into(), n.to_string()));
        }
        return fetch(&to_param_refs(&params)).await;
    }

    let mut items: Vec<Value> = Vec::new();
    let mut seen = HashSet::new();
    let mut offset = 0;
    for _ in 0..MAX_PAGES {
        let mut paged = params.clone();
        paged.push(("pageSize".into(), PAGE_SIZE.to_string()));
        paged.push(("pageOffset".into(), offset.to_string()));
        let page = fetch(&to_param_refs(&paged)).await?;
        let len = page.len();
        offset += len;
        items.extend(
            page.into_iter().filter(|item| {
                col(item, "id").is_empty() || seen.insert(col(item, "id").to_string())
            }),
        );
        if len < PAGE_SIZE {
            break;
        }
    }
    Ok(items)
}

/// Resolve an (application, subsystem) pair to its app UUID: custom evaluations are
/// linked by app id, prebuilt ones by name. Pages until an empty page, so a missed app
/// can't silently return no custom evaluations.
async fn resolve_application_id(
    api: &AiCenterApi<'_>,
    application: &str,
    subsystem: &str,
) -> Result<Option<String>> {
    let size = PAGE_SIZE.to_string();
    let mut offset = 0;
    for _ in 0..MAX_PAGES {
        let off = offset.to_string();
        let page = api
            .list_applications(&[("pageSize", size.as_str()), ("pageOffset", off.as_str())])
            .await?;
        if page.is_empty() {
            return Ok(None);
        }
        if let Some(app) = page
            .iter()
            .find(|a| col(a, "application") == application && col(a, "subsystem") == subsystem)
        {
            return Ok(Some(col(app, "id").to_string()));
        }
        offset += page.len();
    }
    Ok(None)
}

/// Lists prebuilt and custom evaluations as `{prebuilt_evaluations, custom_evaluations}`.
/// A prebuilt `evaluation_type` leaves `custom_evaluations` empty; `CUSTOM_EVALUATION`
/// leaves `prebuilt_evaluations` empty. Paging applies to the prebuilt list.
#[allow(clippy::too_many_arguments)]
pub async fn run_evaluations_list(
    targets: &[Arc<ExecutionTarget>],
    application: Option<&str>,
    subsystem: Option<&str>,
    evaluation_type: Option<EvaluationType>,
    page_size: Option<u32>,
    page_offset: Option<u32>,
    output: OutputFormat,
) -> Result<()> {
    eprintln!("{}", "Fetching AI evaluations...".dimmed());
    let include_profile = targets.len() > 1;
    let custom_only = evaluation_type == Some(EvaluationType::CustomEvaluation);
    let want_prebuilt = !custom_only;
    let want_custom = evaluation_type.is_none() || custom_only;

    let mut params: Vec<(String, String)> = Vec::new();
    if let Some(v) = application {
        params.push(("application".into(), v.to_string()));
    }
    if let Some(v) = subsystem {
        params.push(("subsystem".into(), v.to_string()));
    }
    if let Some(EvaluationType::Prebuilt(t)) = evaluation_type {
        params.push(("evaluationType".into(), api_name(&t)));
    }
    let app_pair = application
        .zip(subsystem)
        .map(|(a, s)| (a.to_string(), s.to_string()));

    let per_profile = fan_out(targets, |t| {
        let params = params.clone();
        let app_pair = app_pair.clone();
        async move {
            let api = AiCenterApi::new(&t.client);
            let prebuilt = if want_prebuilt {
                list_pages(&params, page_size, page_offset, async |p| {
                    Ok(api.list_evaluations(p).await?)
                })
                .await?
            } else {
                Vec::new()
            };
            let custom = if !want_custom {
                Vec::new()
            } else if let Some((app, sub)) = app_pair {
                match resolve_application_id(&api, &app, &sub).await? {
                    Some(id) => api.list_custom_evaluations_for_application(&id).await?,
                    None => Vec::new(),
                }
            } else {
                api.list_custom_evaluations().await?
            };
            Ok((prebuilt, custom))
        }
    })
    .await;

    let mut all_json: Vec<Value> = Vec::new();
    let mut prebuilt_rows: Vec<Vec<String>> = Vec::new();
    let mut custom_rows: Vec<Vec<String>> = Vec::new();
    for (profile, (prebuilt, custom)) in report_errors_and_collect_successes(per_profile)? {
        // Print the Eval Catalog page link to stderr once per profile, only when
        // there is something to view. The per-app page needs both application and subsystem.
        if !prebuilt.is_empty() || !custom.is_empty() {
            crate::execution::emit_console_link_for_profile(targets, &profile, |b| {
                match (application, subsystem) {
                    (Some(app), Some(sub)) => {
                        crate::console_url::ai_center_application_evaluations_url(b, app, sub)
                    }
                    _ => crate::console_url::ai_center_evaluations_url(b),
                }
            })
            .await;
        }
        for item in &prebuilt {
            prebuilt_rows.push(vec![
                profile.clone(),
                col(item, "id").to_string(),
                col(item, "application").to_string(),
                col(item, "subsystem").to_string(),
                api::eval_config_type(item),
                col(item, "target").to_string(),
                render::bool_display(item.get("isEnabled").and_then(Value::as_bool)),
                item.get("threshold")
                    .and_then(Value::as_f64)
                    .map(|t| t.to_string())
                    .unwrap_or_default(),
            ]);
        }
        for item in &custom {
            custom_rows.push(custom_evaluation_row(&profile, item));
        }
        let val = serde_json::json!({
            "prebuilt_evaluations": prebuilt,
            "custom_evaluations": custom,
        });
        all_json.push(tag_item(val, include_profile, &profile));
    }

    match output {
        OutputFormat::Json => render::render_json_auto(&all_json)?,
        OutputFormat::Toon => {
            let toon =
                toon_encode(&all_json).map_err(|e| anyhow::anyhow!("TOON encoding failed: {e}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => {
            if want_prebuilt {
                println!("{}", "Prebuilt evaluations".bold());
                if prebuilt_rows.is_empty() {
                    render::print_no_results("No prebuilt evaluations found.");
                } else {
                    render::render_table(
                        &[
                            "ID",
                            "Application",
                            "Subsystem",
                            "Type",
                            "Target",
                            "Enabled",
                            "Threshold",
                        ],
                        prebuilt_rows,
                        include_profile,
                    );
                }
            }
            if want_custom {
                if want_prebuilt {
                    println!();
                }
                println!("{}", "Custom evaluations".bold());
                if custom_rows.is_empty() {
                    render::print_no_results("No custom evaluations found.");
                } else {
                    render::render_table(CUSTOM_EVALUATION_HEADERS, custom_rows, include_profile);
                }
            }
        }
    }
    Ok(())
}

pub async fn run_evaluations_get(
    targets: &[Arc<ExecutionTarget>],
    id: &str,
    output: OutputFormat,
) -> Result<()> {
    eprintln!("{}", format!("Fetching AI evaluation {id}...").dimmed());
    let include_profile = targets.len() > 1;
    let id = id.to_string();

    let per_profile = fan_out(targets, |t| {
        let id = id.clone();
        async move {
            let api = AiCenterApi::new(&t.client);
            Ok(api.get_evaluation(&id).await?)
        }
    })
    .await;

    let mut all: Vec<Value> = Vec::new();
    for (profile, val) in report_errors_and_collect_successes(per_profile)? {
        // The same shape as `evaluations list`.
        let mut val = serde_json::json!({
            "prebuilt_evaluations": [unwrap_one(&val)],
            "custom_evaluations": [],
        });
        if include_profile {
            render::tag_get_result(&mut val, &profile);
        }
        crate::execution::emit_console_link_for_profile(targets, &profile, |b| {
            crate::console_url::ai_center_evaluations_url(b)
        })
        .await;
        all.push(val);
    }
    emit_objects(&all, include_profile, output, "AI evaluation not found.")
}

// ── Write guards ────────────────────────────────────────────────────

/// The get-by-id routes wrap their object under one key.
fn unwrap_one(resp: &Value) -> &Value {
    match resp.as_object() {
        Some(m) if m.len() == 1 => m.values().next().filter(|v| v.is_object()).unwrap_or(resp),
        _ => resp,
    }
}

fn check_app(kind: &str, id: &str, found: &Value, (app, sub): (&str, &str)) -> Result<()> {
    let actual = (col(found, "application"), col(found, "subsystem"));
    if actual != (app.trim(), sub.trim()) {
        bail!(
            "{kind} `{id}` belongs to {} / {}, not {} / {}; nothing was written",
            actual.0,
            actual.1,
            app.trim(),
            sub.trim()
        );
    }
    Ok(())
}

fn type_key(value: &str) -> String {
    value
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// Refuse a write unless the evaluation is the app's and of the given type. Checks only
/// what is given, in every profile, before anything is written.
pub async fn check_evaluation_target(
    targets: &[Arc<ExecutionTarget>],
    id: &str,
    app: Option<(&str, &str)>,
    evaluation_type: Option<&str>,
) -> Result<()> {
    if app.is_none() && evaluation_type.is_none() {
        return Ok(());
    }
    for t in targets {
        let resp = AiCenterApi::new(&t.client).get_evaluation(id).await?;
        let found = unwrap_one(&resp);
        if let Some(app) = app {
            check_app("evaluation", id, found, app)?;
        }
        if let Some(expected) = evaluation_type {
            let actual = api::eval_config_type(found);
            if type_key(&actual) != type_key(expected) {
                bail!(
                    "evaluation `{id}` is a `{actual}` evaluation, not `{}`; nothing was written",
                    expected.trim()
                );
            }
        }
    }
    Ok(())
}

/// Refuse a write unless the application id is the given pair and the custom policy has
/// the given name. Checks only what is given, in every profile, before anything is written.
pub async fn check_policy_target(
    targets: &[Arc<ExecutionTarget>],
    policy_id: &str,
    policy_name: Option<&str>,
    app: Option<(&str, (&str, &str))>,
) -> Result<()> {
    for t in targets {
        let api = AiCenterApi::new(&t.client);
        if let Some((id, pair)) = app {
            let resp = api.get_application(id).await?;
            check_app("application", id, unwrap_one(&resp), pair)?;
        }
        if let Some(expected) = policy_name.map(str::trim) {
            let policies = api.list_custom_evaluations().await?;
            match policies.iter().find(|p| col(p, "id") == policy_id) {
                Some(p) if col(p, "name").trim() == expected => {}
                Some(p) => bail!(
                    "custom evaluation `{policy_id}` is named \"{}\", not \"{expected}\"; \
                     nothing was written",
                    col(p, "name")
                ),
                None => bail!(
                    "custom evaluation `{policy_id}` was not found, so it is not \
                     \"{expected}\"; nothing was written"
                ),
            }
        }
    }
    Ok(())
}

pub async fn run_evaluations_create(
    targets: &[Arc<ExecutionTarget>],
    from_file: &str,
    output: OutputFormat,
) -> Result<()> {
    let mut body = camel_case_create(read_from_file(from_file)?)?;
    if let Some(fields) = body.as_object_mut() {
        fields.entry("isEnabled").or_insert(Value::Bool(true));
    }
    eprintln!("{}", "Creating AI evaluation...".dimmed());
    let include_profile = targets.len() > 1;

    let per_profile = fan_out(targets, |t| {
        let body = body.clone();
        async move {
            let api = AiCenterApi::new(&t.client);
            Ok(api.create_evaluation(&body).await?)
        }
    })
    .await;

    let mut all: Vec<Value> = Vec::new();
    for (profile, mut val) in report_errors_and_collect_successes(per_profile)? {
        if include_profile {
            render::tag_get_result(&mut val, &profile);
        }
        eprintln!(
            "{}",
            format!("Created AI evaluation in profile '{profile}'.").green()
        );
        crate::execution::emit_console_link_for_profile(targets, &profile, |b| {
            crate::console_url::ai_center_evaluations_url(b)
        })
        .await;
        all.push(val);
    }
    emit_objects(&all, include_profile, output, "No result.")
}

pub async fn run_evaluations_update(
    targets: &[Arc<ExecutionTarget>],
    id: &str,
    from_file: &str,
    output: OutputFormat,
) -> Result<()> {
    let body = read_from_file(from_file)?;
    eprintln!("{}", format!("Updating AI evaluation {id}...").dimmed());
    let include_profile = targets.len() > 1;
    let id = id.to_string();

    let per_profile = fan_out(targets, |t| {
        let body = body.clone();
        let id = id.clone();
        async move {
            let api = AiCenterApi::new(&t.client);
            Ok(api.update_evaluation(&id, &body).await?)
        }
    })
    .await;

    let mut all: Vec<Value> = Vec::new();
    for (profile, mut val) in report_errors_and_collect_successes(per_profile)? {
        if include_profile {
            render::tag_get_result(&mut val, &profile);
        }
        eprintln!(
            "{}",
            format!("Updated AI evaluation in profile '{profile}'.").green()
        );
        crate::execution::emit_console_link_for_profile(targets, &profile, |b| {
            crate::console_url::ai_center_evaluations_url(b)
        })
        .await;
        all.push(val);
    }
    emit_objects(&all, include_profile, output, "No result.")
}

pub async fn run_evaluations_delete(
    targets: &[Arc<ExecutionTarget>],
    id: &str,
    output: OutputFormat,
) -> Result<()> {
    eprintln!("{}", format!("Deleting AI evaluation {id}...").dimmed());
    let include_profile = targets.len() > 1;
    let id = id.to_string();

    let per_profile = fan_out(targets, |t| {
        let id = id.clone();
        async move {
            let api = AiCenterApi::new(&t.client);
            Ok(api.delete_evaluation(&id).await?)
        }
    })
    .await;

    let mut all: Vec<Value> = Vec::new();
    for (profile, mut val) in report_errors_and_collect_successes(per_profile)? {
        if include_profile {
            render::tag_get_result(&mut val, &profile);
        }
        crate::execution::emit_console_link_for_profile(targets, &profile, |b| {
            crate::console_url::ai_center_evaluations_url(b)
        })
        .await;
        all.push(val);
    }
    eprintln!("{}", "Deleted AI evaluation.".green());
    emit_objects(&all, include_profile, output, "No result.")
}

// ── Coverage (apps per evaluation type) ─────────────────────────────

pub async fn run_coverage(targets: &[Arc<ExecutionTarget>], output: OutputFormat) -> Result<()> {
    eprintln!("{}", "Fetching AI evaluation coverage...".dimmed());
    let include_profile = targets.len() > 1;

    let per_profile = fan_out(targets, |t| async move {
        let api = AiCenterApi::new(&t.client);
        Ok(api.count_apps_per_eval_type().await?)
    })
    .await;

    let all = collect_objects(per_profile, include_profile)?;
    emit_objects(&all, include_profile, output, "No coverage data.")
}

// ── Custom evaluations ──────────────────────────────────────────────

const CUSTOM_EVALUATION_HEADERS: &[&str] = &["ID", "Name", "Apps", "Description"];

/// Text-table row for one custom evaluation policy.
fn custom_evaluation_row(profile: &str, item: &Value) -> Vec<String> {
    let app_count = item
        .get("applicationIds")
        .and_then(Value::as_array)
        .map(|a| a.len())
        .unwrap_or(0);
    vec![
        profile.to_string(),
        col(item, "id").to_string(),
        col(item, "name").to_string(),
        app_count.to_string(),
        col(item, "description").chars().take(60).collect(),
    ]
}

pub async fn run_custom_evaluations_create(
    targets: &[Arc<ExecutionTarget>],
    from_file: &str,
    output: OutputFormat,
) -> Result<()> {
    let body = camel_case_create(read_from_file(from_file)?)?;
    eprintln!("{}", "Creating custom evaluation...".dimmed());
    let include_profile = targets.len() > 1;

    let per_profile = fan_out(targets, |t| {
        let body = body.clone();
        async move {
            let api = AiCenterApi::new(&t.client);
            Ok(api.create_custom_evaluation(&body).await?)
        }
    })
    .await;

    let mut all: Vec<Value> = Vec::new();
    for (profile, mut val) in report_errors_and_collect_successes(per_profile)? {
        if include_profile {
            render::tag_get_result(&mut val, &profile);
        }
        crate::execution::emit_console_link_for_profile(targets, &profile, |b| {
            crate::console_url::ai_center_evaluations_url(b)
        })
        .await;
        all.push(val);
    }
    eprintln!("{}", "Created custom evaluation.".green());
    emit_objects(&all, include_profile, output, "No result.")
}

pub async fn run_custom_evaluations_update(
    targets: &[Arc<ExecutionTarget>],
    id: &str,
    from_file: &str,
    output: OutputFormat,
) -> Result<()> {
    let body = read_from_file(from_file)?;
    eprintln!("{}", format!("Updating custom evaluation {id}...").dimmed());
    let include_profile = targets.len() > 1;
    let id = id.to_string();

    let per_profile = fan_out(targets, |t| {
        let body = body.clone();
        let id = id.clone();
        async move {
            let api = AiCenterApi::new(&t.client);
            Ok(api.update_custom_evaluation(&id, &body).await?)
        }
    })
    .await;

    let mut all: Vec<Value> = Vec::new();
    for (profile, mut val) in report_errors_and_collect_successes(per_profile)? {
        if include_profile {
            render::tag_get_result(&mut val, &profile);
        }
        crate::execution::emit_console_link_for_profile(targets, &profile, |b| {
            crate::console_url::ai_center_evaluations_url(b)
        })
        .await;
        all.push(val);
    }
    eprintln!("{}", "Updated custom evaluation.".green());
    emit_objects(&all, include_profile, output, "No result.")
}

pub async fn run_add_policy(
    targets: &[Arc<ExecutionTarget>],
    evaluation_id: &str,
    application_id: &str,
    output: OutputFormat,
) -> Result<()> {
    eprintln!(
        "{}",
        format!("Attaching policy {evaluation_id} to application {application_id}...").dimmed()
    );
    let include_profile = targets.len() > 1;
    let evaluation_id = evaluation_id.to_string();
    let application_id = application_id.to_string();

    let per_profile = fan_out(targets, |t| {
        let evaluation_id = evaluation_id.clone();
        let application_id = application_id.clone();
        async move {
            let api = AiCenterApi::new(&t.client);
            Ok(api
                .add_policy_to_application(&evaluation_id, &application_id)
                .await?)
        }
    })
    .await;

    let mut all: Vec<Value> = Vec::new();
    for (profile, mut val) in report_errors_and_collect_successes(per_profile)? {
        if include_profile {
            render::tag_get_result(&mut val, &profile);
        }
        crate::execution::emit_console_link_for_profile(targets, &profile, |b| {
            crate::console_url::ai_center_evaluations_url(b)
        })
        .await;
        all.push(val);
    }
    eprintln!("{}", "Attached policy to application.".green());
    emit_objects(&all, include_profile, output, "No result.")
}

pub async fn run_remove_policy(
    targets: &[Arc<ExecutionTarget>],
    evaluation_id: &str,
    application_id: &str,
    output: OutputFormat,
) -> Result<()> {
    eprintln!(
        "{}",
        format!("Detaching policy {evaluation_id} from application {application_id}...").dimmed()
    );
    let include_profile = targets.len() > 1;
    let evaluation_id = evaluation_id.to_string();
    let application_id = application_id.to_string();

    let per_profile = fan_out(targets, |t| {
        let evaluation_id = evaluation_id.clone();
        let application_id = application_id.clone();
        async move {
            let api = AiCenterApi::new(&t.client);
            Ok(api
                .remove_policy_from_application(&evaluation_id, &application_id)
                .await?)
        }
    })
    .await;

    let mut all: Vec<Value> = Vec::new();
    for (profile, mut val) in report_errors_and_collect_successes(per_profile)? {
        if include_profile {
            render::tag_get_result(&mut val, &profile);
        }
        crate::execution::emit_console_link_for_profile(targets, &profile, |b| {
            crate::console_url::ai_center_evaluations_url(b)
        })
        .await;
        all.push(val);
    }
    eprintln!("{}", "Detached policy from application.".green());
    emit_objects(&all, include_profile, output, "No result.")
}

// ── Model pricing ───────────────────────────────────────────────────

pub async fn run_model_pricing_get(
    targets: &[Arc<ExecutionTarget>],
    output: OutputFormat,
) -> Result<()> {
    eprintln!("{}", "Fetching model pricing...".dimmed());
    let include_profile = targets.len() > 1;

    let per_profile = fan_out(targets, |t| async move {
        let api = AiCenterApi::new(&t.client);
        Ok(api.get_model_pricing().await?)
    })
    .await;

    let all = collect_objects(per_profile, include_profile)?;
    emit_objects(&all, include_profile, output, "No model pricing overrides.")
}

/// The four per-model price fields; the API stores all four for every model.
const PRICE_FIELDS: [&str; 4] = [
    "inputPricePerMillionTokens",
    "outputPricePerMillionTokens",
    "cacheReadPricePerMillionTokens",
    "cacheWritePricePerMillionTokens",
];

type PriceMap = Map<String, Value>;

/// Validate an `update` file: model → object of known price fields, non-negative numbers.
fn parse_pricing_change(file: &Value) -> Result<PriceMap> {
    let Some(models) = file.as_object() else {
        bail!("the pricing file must be a JSON object of model name to price object");
    };
    if models.is_empty() {
        bail!("the pricing file names no models to update");
    }
    let mut problems = Vec::new();
    let mut change = PriceMap::new();
    for (raw, price) in models {
        let model = raw.trim();
        if model.is_empty() {
            problems.push("a model name is empty".to_string());
            continue;
        }
        if change.insert(model.to_string(), price.clone()).is_some() {
            problems.push(format!("{model}: given more than once"));
        }
        let Some(fields) = price.as_object() else {
            problems.push(format!("{model}: the price must be a JSON object"));
            continue;
        };
        let unknown: Vec<&str> = fields
            .keys()
            .map(String::as_str)
            .filter(|k| !PRICE_FIELDS.contains(k))
            .collect();
        if !unknown.is_empty() {
            problems.push(format!(
                "{model}: unknown field(s) {}; allowed: {}",
                unknown.join(", "),
                PRICE_FIELDS.join(", ")
            ));
        }
        for (field, value) in fields {
            if PRICE_FIELDS.contains(&field.as_str()) && !value.as_f64().is_some_and(|v| v >= 0.0) {
                problems.push(format!("{model}: {field} must be a non-negative number"));
            }
        }
    }
    if !problems.is_empty() {
        bail!("invalid pricing file: {}", problems.join("; "));
    }
    Ok(change)
}

/// Trimmed model names, sorted and deduplicated; an empty name is an error.
pub fn model_names(models: &[String]) -> Result<Vec<String>> {
    let mut names: Vec<String> = models.iter().map(|m| m.trim().to_string()).collect();
    if names.iter().any(String::is_empty) {
        bail!("a model name is empty");
    }
    names.sort();
    names.dedup();
    Ok(names)
}

fn current_prices(resp: &Value) -> Result<PriceMap> {
    match resp.pointer("/pricing/prices") {
        None | Some(Value::Null) => Ok(PriceMap::new()),
        Some(Value::Object(m)) => Ok(m.clone()),
        Some(other) => bail!("unexpected model pricing response: prices is {other}"),
    }
}

fn models_needing_defaults(current: &PriceMap, change: &PriceMap) -> Vec<String> {
    change
        .iter()
        .filter(|(model, price)| {
            !current.contains_key(*model) && PRICE_FIELDS.iter().any(|f| price.get(*f).is_none())
        })
        .map(|(model, _)| model.clone())
        .collect()
}

/// Field-by-field merge; a new model's missing fields come from `defaults` or fail the merge.
fn merge_pricing(current: &PriceMap, change: &PriceMap, defaults: &PriceMap) -> Result<PriceMap> {
    let mut merged = current.clone();
    let mut missing = Vec::new();
    for (model, price) in change {
        let given = price.as_object().cloned().unwrap_or_default();
        let entry = match current.get(model).and_then(Value::as_object) {
            Some(existing) => {
                let mut fields = existing.clone();
                fields.extend(given);
                fields
            }
            None => {
                let absent: Vec<&str> = PRICE_FIELDS
                    .iter()
                    .copied()
                    .filter(|f| !given.contains_key(*f))
                    .collect();
                if absent.is_empty() {
                    given
                } else if let Some(default) = defaults.get(model) {
                    let mut fields = given;
                    for f in absent {
                        let v = default.get(f).cloned().unwrap_or(Value::from(0));
                        fields.insert(f.to_string(), v);
                    }
                    fields
                } else {
                    missing.push(format!("{model} ({})", absent.join(", ")));
                    continue;
                }
            }
        };
        merged.insert(model.clone(), Value::Object(entry));
    }
    if !missing.is_empty() {
        bail!(
            "missing fields for new model(s) with no default price: {}; give all four fields",
            missing.join("; ")
        );
    }
    Ok(merged)
}

/// Per new model, the fields the change left out and the default price filled in.
fn filled_from_default(need: &[String], change: &PriceMap, merged: &PriceMap) -> PriceMap {
    need.iter()
        .filter_map(|model| {
            let given = change.get(model)?;
            let mut fields = merged.get(model)?.as_object()?.clone();
            fields.retain(|field, _| given.get(field).is_none());
            Some((model.clone(), Value::Object(fields)))
        })
        .collect()
}

fn remove_models(current: &PriceMap, models: &[String]) -> Result<PriceMap> {
    let unknown: Vec<&str> = models
        .iter()
        .filter(|m| !current.contains_key(*m))
        .map(String::as_str)
        .collect();
    if !unknown.is_empty() {
        let names: Vec<&str> = current.keys().map(String::as_str).collect();
        bail!(
            "unknown model(s) {}; current overrides: {}",
            unknown.join(", "),
            if names.is_empty() {
                "(none)".to_string()
            } else {
                names.join(", ")
            }
        );
    }
    let mut rest = current.clone();
    for m in models {
        rest.remove(m);
    }
    Ok(rest)
}

pub async fn run_model_pricing_update(
    targets: &[Arc<ExecutionTarget>],
    from_file: &str,
    output: OutputFormat,
) -> Result<()> {
    let change = parse_pricing_change(&read_from_file(from_file)?)?;
    eprintln!("{}", "Updating model pricing...".dimmed());
    let include_profile = targets.len() > 1;

    let per_profile = fan_out(targets, |t| {
        let change = change.clone();
        async move {
            let api = AiCenterApi::new(&t.client);
            let current = current_prices(&api.get_model_pricing().await?)?;
            let need = models_needing_defaults(&current, &change);
            let defaults = if need.is_empty() {
                PriceMap::new()
            } else {
                let resp = api.get_default_model_pricing(&need).await?;
                resp.get("prices")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default()
            };
            let merged = merge_pricing(&current, &change, &defaults)?;
            let filled = filled_from_default(&need, &change, &merged);
            let result = api.set_model_pricing(&Value::Object(merged)).await?;
            Ok(json!({ "result": result, "filledFromDefaultPrice": filled }))
        }
    })
    .await;

    let all = collect_objects(per_profile, include_profile)?;
    eprintln!("{}", "Updated model pricing.".green());
    emit_objects(&all, include_profile, output, "No result.")
}

pub async fn run_model_pricing_remove(
    targets: &[Arc<ExecutionTarget>],
    models: &[String],
    output: OutputFormat,
) -> Result<()> {
    let models = model_names(models)?;
    eprintln!("{}", "Removing model pricing...".dimmed());
    let include_profile = targets.len() > 1;

    let per_profile = fan_out(targets, |t| {
        let models = models.clone();
        async move {
            let api = AiCenterApi::new(&t.client);
            let current = current_prices(&api.get_model_pricing().await?)?;
            let rest = remove_models(&current, &models)?;
            Ok(api.set_model_pricing(&Value::Object(rest)).await?)
        }
    })
    .await;

    let all = collect_objects(per_profile, include_profile)?;
    eprintln!("{}", "Removed model pricing.".green());
    emit_objects(&all, include_profile, output, "No result.")
}

// ── Insights ────────────────────────────────────────────────────────

pub async fn run_insights(
    targets: &[Arc<ExecutionTarget>],
    area: Option<InsightArea>,
    dashboard: Option<InsightDashboard>,
    tab: Option<InsightTab>,
    filters: &InsightFilters,
    output: OutputFormat,
) -> Result<()> {
    let area = insights::resolve_area(area, dashboard).map_err(CxError::InvalidArgument)?;
    filters
        .check(area, dashboard)
        .map_err(CxError::InvalidArgument)?;
    eprintln!("{}", "Fetching AI Center insights...".dimmed());
    let include_profile = targets.len() > 1;

    let per_profile = fan_out(targets, |t| async move {
        let api = AiCenterApi::new(&t.client);
        Ok(api.get_insights(area, dashboard, tab, filters).await?)
    })
    .await;

    let all = collect_objects(per_profile, include_profile)?;
    if output != OutputFormat::Text {
        return emit_objects(&all, include_profile, output, "No insights.");
    }
    let mut rows: Vec<Vec<String>> = Vec::new();
    for val in &all {
        let profile = col(val, "_profile");
        let (computed_at, profile_rows) = insights::text_rows(val, profile);
        let prefix = if include_profile {
            format!("[{profile}] ")
        } else {
            String::new()
        };
        eprintln!("{}", format!("{prefix}Computed at: {computed_at}").dimmed());
        rows.extend(profile_rows);
    }
    if rows.is_empty() {
        render::print_no_results("No insights.");
    } else {
        render::render_table(
            &[
                "Rule",
                "Dashboard",
                "Tab",
                "Severity",
                "State",
                "Output",
                "Alert",
            ],
            rows,
            include_profile,
        );
    }
    Ok(())
}

pub async fn run_code_agents_integrations(
    targets: &[Arc<ExecutionTarget>],
    output: OutputFormat,
) -> Result<()> {
    eprintln!("{}", "Checking Code Agents integrations...".dimmed());
    let include_profile = targets.len() > 1;

    let per_profile = fan_out(targets, |t| async move {
        code_agents::list_integrations(&t.client, &t.profile_name).await
    })
    .await;

    let all = collect_objects(per_profile, include_profile)?;
    match output {
        OutputFormat::Json => render::render_json_auto(&all)?,
        OutputFormat::Toon => {
            let value = match all.as_slice() {
                [one] => one.clone(),
                _ => Value::Array(all.clone()),
            };
            let toon =
                toon_encode(&value).map_err(|e| anyhow::anyhow!("TOON encoding failed: {e}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => render_code_agents_text(&all, include_profile),
    }
    Ok(())
}

fn render_code_agents_text(all: &[Value], include_profile: bool) {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    for val in all {
        let profile = col(val, "_profile").to_string();
        let empty = Vec::new();
        let list = |key: &str| val.get(key).and_then(Value::as_array).unwrap_or(&empty);
        for item in list("integrations") {
            let types: Vec<&str> = item
                .get("integration_types")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            rows.push(vec![
                profile.clone(),
                col(item, "product").to_string(),
                types.join(", "),
                "integrated".to_string(),
            ]);
        }
        for item in list("unverified") {
            rows.push(vec![
                profile.clone(),
                col(item, "product").to_string(),
                col(item, "integration_type").to_string(),
                "unverified (probe failed)".to_string(),
            ]);
        }
        for w in list("warnings").iter().filter_map(Value::as_str) {
            warnings.push(if include_profile {
                format!("[{profile}] {w}")
            } else {
                w.to_string()
            });
        }
    }

    if rows.is_empty() {
        render::print_no_results("No Code Agents integrations found.");
    } else {
        render::render_table(
            &["Product", "Integration Types", "Status"],
            rows,
            include_profile,
        );
    }
    for w in warnings {
        eprintln!("{}", w.yellow());
    }
}

pub async fn run_code_agents_summary(
    targets: &[Arc<ExecutionTarget>],
    start: &str,
    end: &str,
    top: usize,
    include_models: bool,
    output: OutputFormat,
) -> Result<()> {
    let window = code_agents_summary::Window::parse(start, end, top, chrono::Utc::now())?;
    eprintln!("{}", "Reading the Code Agents summary...".dimmed());
    let include_profile = targets.len() > 1;

    let per_profile = fan_out(targets, |t| async move {
        let api = AiCenterApi::new(&t.client);
        let api = &api;
        code_agents_summary::summarize(window, top, include_models, |query, at| async move {
            Ok(api.promql_instant_at(&query, at).await?)
        })
        .await
    })
    .await;

    let all = collect_objects(per_profile, include_profile)?;
    match output {
        OutputFormat::Json => render::render_json_auto(&all)?,
        OutputFormat::Toon => {
            let value = match all.as_slice() {
                [one] => one.clone(),
                _ => Value::Array(all.clone()),
            };
            let toon =
                toon_encode(&value).map_err(|e| anyhow::anyhow!("TOON encoding failed: {e}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => render_summary_text(&all, include_profile),
    }
    Ok(())
}

fn render_summary_text(all: &[Value], include_profile: bool) {
    // A null figure could not be read or has no data: never show it as 0.
    fn cell(value: &Value, path: &str) -> String {
        match value.pointer(path) {
            None | Some(Value::Null) => "-".into(),
            Some(Value::String(s)) => s.clone(),
            Some(Value::Array(a)) => {
                let items: Vec<&str> = a.iter().filter_map(Value::as_str).collect();
                items.join(", ")
            }
            Some(v) => v.to_string(),
        }
    }
    let table = |title: &str, headers: &[&str], list: &str, fields: &[&str]| {
        let mut rows = Vec::new();
        for val in all {
            let items = val.pointer(list).and_then(Value::as_array);
            for item in items.into_iter().flatten() {
                let mut row = vec![col(val, "_profile").to_string()];
                row.extend(fields.iter().map(|f| cell(item, f)));
                rows.push(row);
            }
        }
        if !rows.is_empty() {
            println!("\n{}", title.bold());
            render::render_table(headers, rows, include_profile);
        }
    };

    for val in all {
        println!(
            "{}{} to {} (UTC): {} people, {} with activity, {} on 2 or more agents, billed {} USD",
            if include_profile {
                format!("[{}] ", col(val, "_profile"))
            } else {
                String::new()
            },
            cell(val, "/window/first_day"),
            cell(val, "/window/last_day"),
            cell(val, "/people/people"),
            cell(val, "/people/people_with_activity"),
            cell(val, "/people/people_on_2_or_more_agents"),
            cell(val, "/cost_usd/actual_billed_total"),
        );
    }
    let mut rows = Vec::new();
    for val in all {
        for agent in code_agents_summary::AGENTS {
            rows.push(vec![
                col(val, "_profile").to_string(),
                agent.to_string(),
                cell(val, &format!("/people/people_per_agent/{agent}/active")),
                cell(val, &format!("/people/people_per_agent/{agent}/listed")),
                cell(val, &format!("/sessions/per_agent/{agent}")),
                cell(val, &format!("/cost_usd/actual_billed/{agent}")),
            ]);
        }
    }
    render::render_table(
        &["Agent", "Active", "Listed", "Sessions", "Billed USD"],
        rows,
        include_profile,
    );
    table(
        "Top people by sessions",
        &["Person", "Sessions", "Agents"],
        "/people/top_people_by_sessions",
        &["/person", "/sessions", "/agents_used"],
    );
    table(
        "Models by cost (Claude and Cursor)",
        &["Model", "Cost USD", "Tokens", "Agents"],
        "/models/models_by_cost",
        &["/model", "/cost_usd", "/tokens", "/agents"],
    );
    table(
        "Models with no cost row",
        &["Model", "Tokens", "Agents"],
        "/models/models_with_no_cost",
        &["/model", "/tokens", "/agents"],
    );
    for val in all {
        for w in val
            .get("warnings")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            eprintln!("{}", w.yellow());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn list_pages_drops_ids_that_paging_repeats() {
        let items = list_pages(&[], None, None, async |params| {
            let ids = if params.contains(&("pageOffset", "0")) {
                0..PAGE_SIZE
            } else {
                PAGE_SIZE - 1..PAGE_SIZE + 1
            };
            Ok(ids.map(|i| json!({ "id": i.to_string() })).collect())
        })
        .await
        .unwrap();
        assert_eq!(items.len(), PAGE_SIZE + 1);
    }

    #[test]
    fn create_takes_both_spellings_but_not_at_once() {
        let body = json!({ "name": "n", "policy_type": "QUALITY", "applicationIds": ["a"] });
        assert_eq!(
            camel_case_create(body).unwrap(),
            json!({ "name": "n", "policyType": "QUALITY", "applicationIds": ["a"] })
        );
        assert!(camel_case_create(json!({ "is_enabled": true, "isEnabled": false })).is_err());
    }

    #[test]
    fn filled_from_default_lists_only_what_the_change_left_out() {
        let map = |v: Value| v.as_object().unwrap().clone();
        let change = map(json!({ "new": { "inputPricePerMillionTokens": 2.0 } }));
        let default = PRICE_FIELDS.map(|f| (f.to_string(), Value::from(1.0)));
        let defaults = map(json!({ "new": Map::from_iter(default) }));
        let merged = merge_pricing(&PriceMap::new(), &change, &defaults).unwrap();
        assert_eq!(
            Value::Object(filled_from_default(&["new".into()], &change, &merged)),
            json!({ "new": {
                "outputPricePerMillionTokens": 1.0,
                "cacheReadPricePerMillionTokens": 1.0,
                "cacheWritePricePerMillionTokens": 1.0
            } })
        );
    }
}
