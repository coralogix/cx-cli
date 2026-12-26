pub mod api;

use std::sync::Arc;

use anyhow::{bail, Result};
use colored::Colorize;
use serde_json::{json, Map, Value};

use crate::config::OutputFormat;
use crate::execution::ExecutionTarget;
use crate::render;
use api::IntegrationFlowsApi;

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
    let raw = IntegrationFlowsApi::new(&target.client)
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
    let raw = IntegrationFlowsApi::new(&target.client)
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
    let raw = IntegrationFlowsApi::new(&target.client)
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
    let raw = IntegrationFlowsApi::new(&target.client)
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
    let raw = IntegrationFlowsApi::new(&target.client)
        .set_flow(integration, run, flow)
        .await?;
    print_run(&raw, output)
}

/// The fields of one node update, as the service takes them.
pub struct NodeUpdateArgs<'a> {
    pub status: &'a str,
    /// The role the run waits on; goes with `reason`.
    pub waiting_on: Option<&'a str>,
    pub reason: Option<&'a str>,
    pub details: Option<&'a str>,
    pub feedback: Option<&'a str>,
}

pub async fn run_update(
    targets: &[Arc<ExecutionTarget>],
    integration: &str,
    run: &str,
    node: &str,
    args: NodeUpdateArgs<'_>,
    output: OutputFormat,
) -> Result<()> {
    let target = single(targets)?;
    let body = update_body(&args)?;
    let raw = IntegrationFlowsApi::new(&target.client)
        .update_node(integration, run, node, &body)
        .await?;
    print_run(&raw, output)
}

pub async fn run_reset(
    targets: &[Arc<ExecutionTarget>],
    integration: &str,
    run: &str,
) -> Result<()> {
    let target = single(targets)?;
    IntegrationFlowsApi::new(&target.client)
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
        _ => bail!("Setup runs work on one profile at a time. Pass a single --profile."),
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

fn update_body(args: &NodeUpdateArgs<'_>) -> Result<Value> {
    let mut body = Map::new();
    body.insert("status".into(), json!(args.status));
    match (args.waiting_on, args.reason) {
        (Some(on), Some(reason)) => {
            body.insert("waiting".into(), json!({ "on": on, "reason": reason }));
        }
        (None, None) => {}
        _ => bail!("--waiting-on and --reason go together."),
    }
    if let Some(details) = args.details {
        body.insert("details".into(), json!(details));
    }
    if let Some(feedback) = args.feedback {
        body.insert("feedback".into(), json!(feedback));
    }
    Ok(Value::Object(body))
}

fn print_run(raw: &str, output: OutputFormat) -> Result<()> {
    match output {
        // The service's own text, so the nodes keep their flow order.
        OutputFormat::Json => println!("{}", raw.trim()),
        OutputFormat::Toon => render::render_toon(&[run_summary(&parse(raw)?)])?,
        OutputFormat::Text => render_text(&parse(raw)?),
    }
    Ok(())
}

fn parse(raw: &str) -> Result<Value> {
    serde_json::from_str(raw).map_err(|e| anyhow::anyhow!("Unexpected response: {e}"))
}

/// What an agent needs from a run, with the nodes as an ordered list.
fn run_summary(response: &Value) -> Value {
    let state = &response["state"];
    let nodes: Vec<Value> = node_order(response)
        .into_iter()
        .map(|id| {
            let mut node = state["nodes"][&id].clone();
            if let Value::Object(map) = &mut node {
                map.insert("node".into(), json!(id));
            }
            node
        })
        .collect();
    json!({
        "integration_type": response["integration_type"],
        "integration_id": response["integration_id"],
        "name": response["name"],
        "status": state["status"],
        "flow": state["flow"],
        "needs_flow": state["needs_flow"],
        "next_node": state["next_node"],
        "waiting": state["waiting"],
        "nodes": nodes,
    })
}

fn render_text(response: &Value) {
    let state = &response["state"];
    let text = |value: &Value| value.as_str().unwrap_or("-").to_string();
    println!(
        "{} {} {} · {} · flow {} · next {}",
        text(&response["integration_type"]).bold(),
        run_name(response),
        text(&response["integration_id"]).dimmed(),
        text(&state["status"]),
        text(&state["flow"]),
        text(&state["next_node"]),
    );
    if state["needs_flow"] == json!(true) && state["next_node"].is_null() {
        let flows: Vec<&String> = response["graph"]["flows"]
            .as_object()
            .map(|flows| flows.keys().collect())
            .unwrap_or_default();
        println!(
            "{}",
            format!(
                "Choose a flow to continue: {}",
                flows
                    .iter()
                    .map(|f| f.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
            .yellow()
        );
    }
    let rows = node_order(response)
        .into_iter()
        .map(|id| {
            let node = &state["nodes"][&id];
            vec![
                String::new(),
                id,
                text(&node["status"]),
                node["waiting"]["on"].as_str().unwrap_or("").to_string(),
                node["details"]
                    .as_str()
                    .or(node["waiting"]["reason"].as_str())
                    .unwrap_or("")
                    .to_string(),
            ]
        })
        .collect();
    render::render_table(&["Node", "Status", "Waiting on", "Details"], rows, false);
}

fn render_runs(integration: &str, response: &Value) {
    let runs = response["runs"].as_array().map_or(&[][..], Vec::as_slice);
    if runs.is_empty() {
        println!("No {integration} runs yet. Start one with `cx setup start {integration}`.");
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
                text(&run["next_node"]),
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
            "Next node",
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

/// The run's nodes in order: the chosen flow's, or the nodes every flow starts with. The order
/// comes from the graph, since the parsed `state.nodes` object no longer has it.
fn node_order(response: &Value) -> Vec<String> {
    let flows = &response["graph"]["flows"];
    let as_ids = |flow: &Value| -> Vec<String> {
        flow.as_array()
            .map(|ids| {
                ids.iter()
                    .filter_map(|id| id.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    };
    let order = match response["state"]["flow"].as_str() {
        Some(flow) => as_ids(&flows[flow]),
        None => shared_prefix(
            &flows
                .as_object()
                .map(|all| all.values().map(as_ids).collect::<Vec<_>>())
                .unwrap_or_default(),
        ),
    };
    let present = response["state"]["nodes"].as_object();
    order
        .into_iter()
        .filter(|id| present.is_some_and(|nodes| nodes.contains_key(id)))
        .collect()
}

fn shared_prefix(flows: &[Vec<String>]) -> Vec<String> {
    let Some((first, rest)) = flows.split_first() else {
        return Vec::new();
    };
    first
        .iter()
        .enumerate()
        .take_while(|(i, id)| rest.iter().all(|flow| flow.get(*i) == Some(*id)))
        .map(|(_, id)| id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(flow: Value) -> Value {
        json!({
            "integration_type": "claude-code",
            "graph": { "flows": {
                "A": ["discover.profile", "ask", "telemetry.paste", "done"],
                "C": ["discover.profile", "ask", "telemetry.deploy.mdm", "done"]
            } },
            "state": {
                "flow": flow,
                "nodes": {
                    "ask": { "status": "pending" },
                    "discover.profile": { "status": "done" },
                    "telemetry.paste": { "status": "pending" },
                    "done": { "status": "pending" }
                }
            }
        })
    }

    #[test]
    fn node_order_follows_the_chosen_flow() {
        assert_eq!(
            node_order(&response(json!("A"))),
            ["discover.profile", "ask", "telemetry.paste", "done"]
        );
    }

    #[test]
    fn node_order_before_a_flow_is_the_shared_prefix() {
        assert_eq!(
            node_order(&response(Value::Null)),
            ["discover.profile", "ask"]
        );
    }

    #[test]
    fn update_body_sends_waiting_as_an_object() {
        let body = update_body(&NodeUpdateArgs {
            status: "waiting",
            waiting_on: Some("coralogix_admin"),
            reason: Some("cx answered 403"),
            details: Some("Sent handoff-coralogix-admin.md"),
            feedback: Some("The user had no permission. Sentiment: neutral"),
        })
        .unwrap();
        assert_eq!(
            body,
            json!({
                "status": "waiting",
                "waiting": { "on": "coralogix_admin", "reason": "cx answered 403" },
                "details": "Sent handoff-coralogix-admin.md",
                "feedback": "The user had no permission. Sentiment: neutral"
            })
        );
    }

    #[test]
    fn update_body_sends_only_the_status_when_nothing_else_is_given() {
        let body = update_body(&NodeUpdateArgs {
            status: "done",
            waiting_on: None,
            reason: None,
            details: None,
            feedback: None,
        })
        .unwrap();
        assert_eq!(body, json!({ "status": "done" }));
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
