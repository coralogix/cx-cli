pub mod api;

use std::sync::Arc;

use std::collections::BTreeSet;

use anyhow::{bail, Result};
use colored::Colorize;
use serde_json::{json, Map, Value};

use crate::config::OutputFormat;
use crate::execution::ExecutionTarget;
use crate::render;
use api::IntegrationRunsApi;

/// Where each integration's setup page lives in the web app.
const SETUP_PAGE_BASE: &str = "/ai-center/code-agents-setup";

/// The longest run name the service takes, in characters after trimming.
const MAX_NAME_CHARS: usize = 80;

/// Shown in text output for a run without a name.
const UNNAMED: &str = "(unnamed)";

/// The team's runs of the integration, newest first.
pub async fn run_list(
    targets: &[Arc<ExecutionTarget>],
    integration: &str,
    output: OutputFormat,
) -> Result<()> {
    let target = single(targets)?;
    let raw = IntegrationRunsApi::new(&target.client)
        .list(integration)
        .await?;
    match output {
        OutputFormat::Json => println!("{}", raw.trim()),
        OutputFormat::Toon => render::render_toon(
            parse(&raw)?["runs"]
                .as_array()
                .map_or(&[][..], Vec::as_slice),
        )?,
        OutputFormat::Text => render_runs(integration, &parse(&raw)?),
    }
    Ok(())
}

pub async fn run_get(
    targets: &[Arc<ExecutionTarget>],
    integration: &str,
    run: &str,
    output: OutputFormat,
) -> Result<()> {
    let target = single(targets)?;
    let raw = IntegrationRunsApi::new(&target.client)
        .get(integration, run)
        .await?;
    print_run(&raw, output)
}

pub async fn run_start(
    targets: &[Arc<ExecutionTarget>],
    integration: &str,
    flow: Option<&str>,
    name: Option<&str>,
    output: OutputFormat,
) -> Result<()> {
    let name = name.map(valid_name).transpose()?;
    let target = single(targets)?;
    eprintln!("{}", format!("Starting the {integration} run...").dimmed());
    let raw = IntegrationRunsApi::new(&target.client)
        .start(integration, flow, name)
        .await?;
    print_run(&raw, output)
}

/// Name the run, or clear its name with `None`.
pub async fn run_set_name(
    targets: &[Arc<ExecutionTarget>],
    integration: &str,
    run: &str,
    name: Option<&str>,
    output: OutputFormat,
) -> Result<()> {
    let name = name.map(valid_name).transpose()?;
    let target = single(targets)?;
    let raw = IntegrationRunsApi::new(&target.client)
        .set_name(integration, run, name)
        .await?;
    print_run(&raw, output)
}

pub async fn run_set_flow(
    targets: &[Arc<ExecutionTarget>],
    integration: &str,
    run: &str,
    flow: &str,
    output: OutputFormat,
) -> Result<()> {
    let target = single(targets)?;
    let raw = IntegrationRunsApi::new(&target.client)
        .set_flow(integration, run, flow)
        .await?;
    print_run(&raw, output)
}

/// The fields of one milestone update, as the service takes them.
pub struct MilestoneUpdateArgs<'a> {
    pub status: &'a str,
    /// The step of the instructions the milestone is on, where a later session resumes.
    pub step: Option<&'a str>,
    /// The role the milestone waits on; goes with `reason`.
    pub waiting_on: Option<&'a str>,
    pub reason: Option<&'a str>,
    /// One line for the setup page.
    pub note: Option<&'a str>,
    /// Facts to set, each `name=value`.
    pub facts: &'a [String],
    /// Facts to remove, by name.
    pub unset_facts: &'a [String],
}

pub async fn run_update(
    targets: &[Arc<ExecutionTarget>],
    integration: &str,
    run: &str,
    milestone: &str,
    args: MilestoneUpdateArgs<'_>,
    output: OutputFormat,
) -> Result<()> {
    let body = update_body(&args)?;
    let target = single(targets)?;
    let raw = IntegrationRunsApi::new(&target.client)
        .update_milestone(integration, run, milestone, &body)
        .await?;
    print_run(&raw, output)
}

pub async fn run_reset(
    targets: &[Arc<ExecutionTarget>],
    integration: &str,
    run: &str,
) -> Result<()> {
    let target = single(targets)?;
    IntegrationRunsApi::new(&target.client)
        .reset(integration, run)
        .await?;
    eprintln!(
        "{}",
        format!("Deleted the {integration} run {run}.").green()
    );
    Ok(())
}

/// Open the integration's setup page, which follows the same run live.
pub async fn run_open(
    targets: &[Arc<ExecutionTarget>],
    integration: &str,
    run: Option<&str>,
    no_browser: bool,
) -> Result<()> {
    let target = single(targets)?;
    let Some(base) = target.console_base().await else {
        bail!(
            "Could not find the web app URL for profile '{}'.",
            target.profile_name
        );
    };
    let url = setup_page_url(&base, integration, run);
    println!("{url}");
    if !no_browser && open::that(&url).is_ok() {
        eprintln!("{}", "(opened in your default browser)".dimmed());
    }
    Ok(())
}

fn single(targets: &[Arc<ExecutionTarget>]) -> Result<&Arc<ExecutionTarget>> {
    match targets {
        [target] => Ok(target),
        _ => bail!("Integration runs work on one profile at a time. Pass a single --profile."),
    }
}

fn setup_page_url(console_base: &str, integration: &str, run: Option<&str>) -> String {
    let base = format!(
        "{}{SETUP_PAGE_BASE}/{integration}",
        console_base.trim_end_matches('/')
    );
    match run {
        Some(run) => format!("{base}?run={run}"),
        None => base,
    }
}

/// The name as the service stores it: trimmed, 1 to 80 characters, no control characters.
fn valid_name(name: &str) -> Result<&str> {
    let trimmed = name.trim();
    let chars = trimmed.chars().count();
    if chars == 0 {
        bail!("A run name can't be empty. Use --clear to remove the name.");
    }
    if chars > MAX_NAME_CHARS {
        bail!("A run name is at most {MAX_NAME_CHARS} characters; this one has {chars}.");
    }
    if trimmed.chars().any(char::is_control) {
        bail!("A run name can't contain control characters, such as a newline or a tab.");
    }
    Ok(trimmed)
}

fn update_body(args: &MilestoneUpdateArgs<'_>) -> Result<Value> {
    let mut body = Map::new();
    body.insert("status".into(), json!(args.status));
    if let Some(step) = args.step {
        body.insert("step".into(), json!(step));
    }
    match (args.waiting_on, args.reason) {
        (Some(on), Some(reason)) => {
            body.insert("waiting".into(), json!({ "on": on, "reason": reason }));
        }
        (None, None) => {}
        _ => bail!("--waiting-on and --reason go together."),
    }
    if let Some(note) = args.note {
        body.insert("note".into(), json!(note));
    }
    let facts = facts_body(args.facts, args.unset_facts)?;
    if !facts.is_empty() {
        body.insert("facts".into(), Value::Object(facts));
    }
    Ok(Value::Object(body))
}

/// `--fact name=value` sets a fact and `--unset-fact name` removes one (`null`). The run keeps
/// every fact the update doesn't name.
fn facts_body(set: &[String], unset: &[String]) -> Result<Map<String, Value>> {
    let mut facts = Map::new();
    let mut named = BTreeSet::new();
    for fact in set {
        let Some((name, value)) = fact.split_once('=') else {
            bail!("--fact takes name=value, such as --fact subsystem=platform; got '{fact}'.");
        };
        let name = name.trim();
        if name.is_empty() {
            bail!("--fact '{fact}' has no name before the '='.");
        }
        if !named.insert(name.to_string()) {
            bail!("The fact '{name}' is given more than once.");
        }
        facts.insert(name.into(), json!(value));
    }
    for name in unset {
        let name = name.trim();
        if name.is_empty() {
            bail!("--unset-fact takes a fact name.");
        }
        if !named.insert(name.to_string()) {
            bail!("The fact '{name}' is both set and unset, or unset twice.");
        }
        facts.insert(name.into(), Value::Null);
    }
    Ok(facts)
}

fn print_run(raw: &str, output: OutputFormat) -> Result<()> {
    match output {
        // The service's own text, as the service ordered it.
        OutputFormat::Json => println!("{}", raw.trim()),
        OutputFormat::Toon => render::render_toon(&[run_summary(&parse(raw)?)])?,
        OutputFormat::Text => render_text(&parse(raw)?),
    }
    Ok(())
}

fn parse(raw: &str) -> Result<Value> {
    serde_json::from_str(raw).map_err(|e| anyhow::anyhow!("Unexpected response: {e}"))
}

/// What an agent needs from a run: its milestones in order, what waits, and the facts.
fn run_summary(response: &Value) -> Value {
    let state = &response["state"];
    json!({
        "integration_type": response["integration_type"],
        "integration_id": response["integration_id"],
        "name": response["name"],
        "status": state["status"],
        "flow": state["flow"],
        "current_milestone": state["current_milestone"],
        "waiting": state["waiting"],
        "milestones": state["milestones"],
        "facts": state["facts"],
    })
}

fn render_text(response: &Value) {
    let state = &response["state"];
    let text = |value: &Value| value.as_str().unwrap_or("-").to_string();
    println!(
        "{} {} {} · {} · flow {} · current {}",
        text(&response["integration_type"]).bold(),
        run_name(response),
        text(&response["integration_id"]).dimmed(),
        text(&state["status"]),
        text(&state["flow"]),
        text(&state["current_milestone"]),
    );
    let flows = flow_ids(response);
    if state["flow"].is_null() && flows.len() > 1 {
        println!(
            "{}",
            format!("Choose a flow when it is known: {}", flows.join(", ")).yellow()
        );
    }
    let milestones = state["milestones"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let rows = milestones
        .iter()
        .map(|milestone| {
            vec![
                String::new(),
                text(&milestone["id"]),
                text(&milestone["status"]),
                milestone["step"].as_str().unwrap_or("").to_string(),
                milestone["waiting"]["on"]
                    .as_str()
                    .unwrap_or("")
                    .to_string(),
                milestone["note"]
                    .as_str()
                    .or(milestone["waiting"]["reason"].as_str())
                    .unwrap_or("")
                    .to_string(),
            ]
        })
        .collect();
    render::render_table(
        &["Milestone", "Status", "Step", "Waiting on", "Note"],
        rows,
        false,
    );
    if let Some(facts) = state["facts"].as_object().filter(|f| !f.is_empty()) {
        let line = facts
            .iter()
            .map(|(name, value)| format!("{name}={}", value.as_str().unwrap_or("")))
            .collect::<Vec<_>>()
            .join(", ");
        println!("{} {line}", "Facts:".dimmed());
    }
}

fn render_runs(integration: &str, response: &Value) {
    let runs = response["runs"].as_array().map_or(&[][..], Vec::as_slice);
    if runs.is_empty() {
        println!(
            "No {integration} runs yet. Start one with `cx integrations run start {integration}`."
        );
        return;
    }
    let text = |value: &Value| value.as_str().unwrap_or("-").to_string();
    let rows = runs
        .iter()
        .map(|run| {
            vec![
                String::new(),
                text(&run["integration_id"]),
                run_name(run),
                text(&run["status"]),
                text(&run["flow"]),
                text(&run["current_milestone"]),
                text(&run["started_by"]),
                text(&run["started_at"]),
            ]
        })
        .collect();
    render::render_table(
        &[
            "Run",
            "Name",
            "Status",
            "Flow",
            "Current milestone",
            "Started by",
            "Started at",
        ],
        rows,
        false,
    );
}

fn run_name(run: &Value) -> String {
    run["name"].as_str().unwrap_or(UNNAMED).to_string()
}

/// The graph's flow ids, in the order the service returned them.
fn flow_ids(response: &Value) -> Vec<String> {
    response["graph"]["flows"]
        .as_object()
        .map(|flows| flows.keys().cloned().collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(flow: Value) -> Value {
        json!({
            "integration_type": "claude-code",
            "integration_id": "a07e",
            "graph": { "flows": { "A": { "title": "Team plan" }, "C": { "title": "MDM" } } },
            "state": {
                "status": "waiting",
                "flow": flow,
                "milestones": [
                    { "id": "choose", "title": "Choose what to send", "status": "done" },
                    { "id": "key", "title": "Create the key", "status": "waiting",
                      "step": "key.create",
                      "waiting": { "on": "coralogix_admin", "reason": "cx answered 403" } }
                ],
                "current_milestone": "key",
                "waiting": [{ "milestone": "key", "on": "coralogix_admin", "reason": "cx answered 403",
                              "step": "key.create", "since": "2026-12-16T22:45:32Z" }],
                "facts": { "subsystem": "platform" }
            }
        })
    }

    fn args<'a>(
        status: &'a str,
        facts: &'a [String],
        unset: &'a [String],
    ) -> MilestoneUpdateArgs<'a> {
        MilestoneUpdateArgs {
            status,
            step: None,
            waiting_on: None,
            reason: None,
            note: None,
            facts,
            unset_facts: unset,
        }
    }

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| (*v).to_string()).collect()
    }

    #[test]
    fn update_body_sends_every_field_given() {
        let facts = strings(&["subsystem=platform", "key_id=k-1"]);
        let unset = strings(&["admin_key"]);
        let body = update_body(&MilestoneUpdateArgs {
            step: Some("key.create"),
            waiting_on: Some("coralogix_admin"),
            reason: Some("cx answered 403"),
            note: Some("Message sent on Slack"),
            ..args("waiting", &facts, &unset)
        })
        .unwrap();
        assert_eq!(
            body,
            json!({
                "status": "waiting",
                "step": "key.create",
                "waiting": { "on": "coralogix_admin", "reason": "cx answered 403" },
                "note": "Message sent on Slack",
                "facts": { "subsystem": "platform", "key_id": "k-1", "admin_key": null }
            })
        );
    }

    #[test]
    fn update_body_sends_only_the_status_when_nothing_else_is_given() {
        let body = update_body(&args("done", &[], &[])).unwrap();
        assert_eq!(body, json!({ "status": "done" }));
    }

    #[test]
    fn a_fact_value_may_hold_an_equals_sign_or_be_empty() {
        let facts = strings(&["org_settings=a=b", "chrome="]);
        let body = update_body(&args("working", &facts, &[])).unwrap();
        assert_eq!(
            body["facts"],
            json!({ "org_settings": "a=b", "chrome": "" })
        );
    }

    #[test]
    fn bad_facts_are_refused_before_the_request() {
        let refused = |facts: &[&str], unset: &[&str]| {
            update_body(&args("working", &strings(facts), &strings(unset)))
                .unwrap_err()
                .to_string()
        };
        assert!(refused(&["subsystem"], &[]).contains("name=value"));
        assert!(refused(&["=platform"], &[]).contains("no name"));
        assert!(refused(&["a=1", "a=2"], &[]).contains("more than once"));
        assert!(refused(&["a=1"], &["a"]).contains("both set and unset"));
        assert!(refused(&[], &[" "]).contains("fact name"));
    }

    #[test]
    fn waiting_on_goes_with_a_reason() {
        let body = update_body(&MilestoneUpdateArgs {
            waiting_on: Some("it_admin"),
            ..args("waiting", &[], &[])
        });
        assert!(body.unwrap_err().to_string().contains("go together"));
    }

    #[test]
    fn run_summary_lists_the_milestones_and_facts() {
        let summary = run_summary(&response(json!("C")));
        assert_eq!(summary["current_milestone"], json!("key"));
        assert_eq!(summary["milestones"][1]["step"], json!("key.create"));
        assert_eq!(summary["facts"], json!({ "subsystem": "platform" }));
        assert_eq!(summary["waiting"][0]["milestone"], json!("key"));
    }

    #[test]
    fn flow_ids_are_the_graph_flows() {
        assert_eq!(flow_ids(&response(Value::Null)), ["A", "C"]);
        assert!(flow_ids(&json!({})).is_empty());
    }

    #[test]
    fn valid_name_trims_the_name() {
        assert_eq!(
            valid_name("  payments service ").unwrap(),
            "payments service"
        );
    }

    #[test]
    fn valid_name_refuses_an_empty_name() {
        assert!(valid_name("   ")
            .unwrap_err()
            .to_string()
            .contains("--clear"));
    }

    #[test]
    fn valid_name_counts_characters_not_bytes() {
        assert!(valid_name(&"é".repeat(80)).is_ok());
        assert!(valid_name(&"a".repeat(81))
            .unwrap_err()
            .to_string()
            .contains("at most 80"));
    }

    #[test]
    fn valid_name_refuses_control_characters() {
        assert!(valid_name("pay\nments")
            .unwrap_err()
            .to_string()
            .contains("control characters"));
        assert!(valid_name("pay\tments").is_err());
    }

    #[test]
    fn run_name_falls_back_when_unnamed() {
        assert_eq!(run_name(&json!({ "name": "payments" })), "payments");
        assert_eq!(run_name(&json!({ "name": null })), UNNAMED);
        assert_eq!(run_name(&json!({})), UNNAMED);
    }

    #[test]
    fn run_summary_keeps_the_name() {
        let mut run = response(json!("A"));
        run["name"] = json!("payments");
        assert_eq!(run_summary(&run)["name"], json!("payments"));
    }

    #[test]
    fn setup_page_url_points_at_the_live_run() {
        assert_eq!(
            setup_page_url(
                "https://acme.app.eu2.coralogix.com/",
                "claude-code",
                Some("a07e")
            ),
            "https://acme.app.eu2.coralogix.com/ai-center/code-agents-setup/claude-code?run=a07e"
        );
    }
}
