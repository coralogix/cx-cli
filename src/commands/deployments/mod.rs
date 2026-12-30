//! `cx deployments event`: send a CD (deployment) event to the ops-events
//! gateway on the ingress host.

pub mod api;
pub mod event;
pub mod gate;
pub mod judge;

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
pub async fn send(
    ingress_url: &str,
    send_key: &str,
    body: &Value,
    timeout: Option<std::time::Duration>,
) -> Result<String> {
    // No retries: the POST has no idempotency key, so a retry could store
    // the event twice.
    let client = CxClient::with_timeout(ingress_url, send_key, timeout)?;
    let resp = OpsEventsApi::new(&client)
        .create(body)
        .await
        .map_err(|e| match e {
            // The generic advice (`cx profiles add`) is wrong here: this
            // command does not use the profile's key.
            CxError::Auth(_) => anyhow!(
                "the ops-events gateway refused the key in --send-key-file (401). It needs \
                 {SEND_KEY_HINT}; a SendData key gets 403."
            ),
            CxError::Permission(_) => anyhow!(
                "the ops-events gateway denied the key in --send-key-file (403). It needs \
                 {SEND_KEY_HINT}; a SendData key gets 403."
            ),
            other => anyhow!("the ops-events gateway rejected the event: {other}"),
        })?;
    resp.id
        .ok_or_else(|| anyhow!("the ops-events gateway returned no event id"))
}

/// A warning when `ingress_url` sends the key in cleartext.
pub fn cleartext_warning(ingress_url: &str) -> Option<String> {
    let url = url::Url::parse(ingress_url).ok()?;
    if url.scheme() != "http" {
        return None;
    }
    let loopback = match url.host()? {
        url::Host::Domain(host) => host.eq_ignore_ascii_case("localhost"),
        url::Host::Ipv4(ip) => ip.is_loopback(),
        url::Host::Ipv6(ip) => ip.is_loopback(),
    };
    (!loopback).then(|| {
        format!(
            "warning: --ingress-url {ingress_url} uses http://: the send key goes over the \
             network in cleartext. Use https://."
        )
    })
}

/// What `cx deployments event` needs besides the event flags.
pub struct RunOptions<'a> {
    pub event: &'a EventArgs,
    pub dry_run: bool,
    /// Base URL of the ingress host; required unless `dry_run`.
    pub ingress_url: Option<&'a str>,
    pub send_key_file: Option<&'a Path>,
    pub output: OutputFormat,
    /// Deadline for the HTTP request (global --http-timeout).
    pub http_timeout: Option<std::time::Duration>,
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
    if let Some(warning) = cleartext_warning(ingress_url) {
        eprintln!("{}", warning.yellow());
    }
    eprintln!(
        "{}",
        format!("Sending deployment event to {ingress_url}...").dimmed()
    );
    let id = send(ingress_url, &key, &body, opts.http_timeout).await?;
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
