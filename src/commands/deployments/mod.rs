//! `cx deployments event`: send a CD (deployment) event to the ops-events
//! gateway on the ingress host.

pub mod api;
pub mod event;

use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};
use chrono::Utc;
use colored::Colorize;
use serde_json::{json, Value};
use toon_format::encode_default as toon_encode;

use crate::api_client::CxClient;
use crate::config::OutputFormat;
use crate::error::CxError;
use api::OpsEventsApi;
use event::{build_body, EventArgs};

/// How to get a key the ops-events ingress accepts. A SendData key gets 403.
pub const SEND_KEY_HINT: &str = "a file with a Send-Your-Data key with the OpsEvents preset \
     (ops-events:AppendData), for example from \
     `cx iam api-keys ensure --preset OpsEvents --value-file <path>`";

/// Reads the send key from `path`, without the surrounding whitespace. The
/// key itself never appears in an error.
pub fn read_send_key(path: &Path) -> Result<String> {
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("cannot read the send key file {}", path.display()))?;
    let key = raw.trim();
    if key.is_empty() {
        bail!("the send key file {} is empty", path.display());
    }
    Ok(key.to_string())
}

/// Sends `body` to `ingress_url` with `send_key`, returns the event id.
pub async fn send(ingress_url: &str, send_key: &str, body: &Value) -> Result<String> {
    let client = CxClient::new(ingress_url, send_key)?;
    let resp = OpsEventsApi::new(&client)
        .create(body)
        .await
        .map_err(|e| match e {
            CxError::Permission(_) | CxError::Auth(_) => anyhow!(
                "{e}\nThe ops-events gateway needs a Send-Your-Data key with the OpsEvents \
                 preset (ops-events:AppendData) in --send-key-file; a SendData key gets 403."
            ),
            other => anyhow!("the ops-events gateway rejected the event: {other}"),
        })?;
    resp.id
        .ok_or_else(|| anyhow!("the ops-events gateway returned no event id"))
}

/// What `cx deployments event` needs besides the event flags.
pub struct RunOptions<'a> {
    pub event: &'a EventArgs,
    pub dry_run: bool,
    /// Base URL of the ingress host; required unless `dry_run`.
    pub ingress_url: Option<&'a str>,
    pub send_key_file: Option<&'a Path>,
    pub output: OutputFormat,
}

/// Builds, checks and sends (or with `dry_run`, prints) one CD event.
pub async fn run_event(opts: RunOptions<'_>) -> Result<()> {
    let env = |key: &str| std::env::var(key).ok();
    let body = build_body(opts.event, &env, Utc::now())?;
    if opts.dry_run {
        println!("{}", serde_json::to_string_pretty(&body)?);
        eprintln!("{}", "Dry run: nothing was sent.".dimmed());
        return Ok(());
    }
    let key_file = opts.send_key_file.ok_or_else(|| {
        anyhow!(
            "--send-key-file is required to send: {SEND_KEY_HINT}. Use --dry-run to only \
             print the event."
        )
    })?;
    let ingress_url = opts
        .ingress_url
        .ok_or_else(|| anyhow!("no ingress URL: pass --ingress-url or --region"))?;
    let key = read_send_key(key_file)?;
    eprintln!(
        "{}",
        format!("Sending deployment event to {ingress_url}...").dimmed()
    );
    let id = send(ingress_url, &key, &body).await?;
    let row = json!({ "id": id });
    match opts.output {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&row)?),
        OutputFormat::Toon => {
            let toon = toon_encode(&row).map_err(|e| anyhow!("TOON encoding failed: {e}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => println!("Deployment event sent: {id}"),
    }
    Ok(())
}
