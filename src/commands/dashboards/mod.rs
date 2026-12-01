use std::io::Read;
use std::sync::Arc;

use anyhow::{bail, Result};
use clap::ValueEnum;
use colored::Colorize;
use rand::RngExt;
use serde::Serialize;
use serde_json::{json, Value};
use toon_format::encode_default as toon_encode;

pub mod api;
pub mod grafana;

use crate::api_client::CxClient;
use crate::config::OutputFormat;
use crate::error::CxError;
use crate::execution::{fan_out, report_errors_and_collect_successes, ExecutionTarget};
use crate::render;
use api::{
    DashboardFolderItem, DashboardSearchResult, DashboardsApi, IssueSeverity, QueryByFieldResult,
    QuerySearchResult,
};
use grafana::{GrafanaApi, GrafanaSearchHit};

use crate::safety::confirm_destructive;

// ── Helpers ───────────────────────────────────────────────────────────────────

/// Which kind of dashboard an id or link refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DashboardType {
    /// Coralogix custom dashboard.
    Custom,
    /// Hosted Grafana dashboard.
    Grafana,
}

impl DashboardType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Custom => "custom",
            Self::Grafana => "grafana",
        }
    }
}

/// Split a dashboard reference into its id and, for a link, its type.
///
/// Accepts a bare id, a custom dashboard link (`…/dashboards/<id>`) or a
/// Grafana link (`…/grafana/d/<uid>/<slug>`), with hash or path routing.
pub fn parse_dashboard_ref(input: &str) -> (String, Option<DashboardType>) {
    let input = input.trim();
    for (marker, kind) in [
        ("/grafana/d/", DashboardType::Grafana),
        ("/dashboards/", DashboardType::Custom),
    ] {
        if let Some(pos) = input.find(marker) {
            let id: String = input[pos + marker.len()..]
                .chars()
                .take_while(|c| !matches!(c, '/' | '?' | '#' | '&' | ')' | ' '))
                .collect();
            if !id.is_empty() {
                return (id, Some(kind));
            }
        }
    }
    (input.to_string(), None)
}

/// JSON key for the source profile when merging multi-profile dashboard REST rows.
const JSON_KEY_PROFILE: &str = "profile";

/// Look up a string value at a JSON pointer path (e.g. `/dashboard/id`).
fn json_str_at(v: &Value, pointer: &str) -> Option<String> {
    v.pointer(pointer)
        .and_then(|v| v.as_str())
        .map(String::from)
}

/// Extract a dashboard ID from a create/replace response, trying the shapes
/// the API has been observed to return: a top-level `dashboardId`, a
/// top-level `id`, or a nested `dashboard.id`. Returns `None` when the
/// response carried no ID so callers can flag that rather than fabricate one.
fn dashboard_id_from_response(resp: &Value) -> Option<String> {
    json_str_at(resp, "/dashboardId")
        .or_else(|| json_str_at(resp, "/id"))
        .or_else(|| json_str_at(resp, "/dashboard/id"))
}

/// Extract a folder ID from a folder-create response, trying `folderId` then
/// `id`. Returns `None` when the response carried no ID.
fn folder_id_from_response(resp: &Value) -> Option<String> {
    json_str_at(resp, "/folderId").or_else(|| json_str_at(resp, "/id"))
}

/// Builds one catalog row as JSON for `json` / `toon` output after fan-out.
///
/// When `include_profile` is true (multiple `--profile`), injects the profile key so merged
/// arrays stay attributable per account; text mode uses a separate table path.
fn catalog_item_to_json(
    item: &api::DashboardCatalogItem,
    include_profile: bool,
    profile: &str,
) -> Value {
    let mut v = json!({
        "id": item.id,
        "name": item.name,
        "description": item.description,
        "slug_name": item.slug_name,
        "create_time": item.create_time,
        "update_time": item.update_time,
        "is_default": item.is_default,
        "is_pinned": item.is_pinned,
        "is_locked": item.is_locked,
        "folder": item.folder.as_ref().map(|f| json!({
            "id": f.id,
            "name": f.name,
            "parent_id": f.parent_id,
        })),
    });
    if include_profile {
        if let Value::Object(ref mut m) = v {
            m.insert(
                JSON_KEY_PROFILE.to_string(),
                Value::String(profile.to_string()),
            );
        }
    }
    v
}

/// Builds one dashboard-folder row as JSON for `json` / `toon` output after fan-out.
///
/// Same contract as `catalog_item_to_json`: folder list responses are merged across
/// profiles, so we normalize each item to a plain object (string ids via `id_str` /
/// `parent_id_str`) and optionally add the profile key when rendering multi-profile results.
fn folder_item_to_json(item: &DashboardFolderItem, include_profile: bool, profile: &str) -> Value {
    let mut v = json!({
        "id": item.id_str(),
        "name": item.name,
        "parent_id": item.parent_id_str(),
    });
    if include_profile {
        if let Value::Object(ref mut m) = v {
            m.insert(
                JSON_KEY_PROFILE.to_string(),
                Value::String(profile.to_string()),
            );
        }
    }
    v
}

/// One merged row for `json` / `toon`: `serde_json::to_value` (field names = JSON keys), then optional `profile`.
pub fn profiled_api_row_to_json<T: Serialize>(
    profile: &str,
    row: &T,
    include_profile: bool,
    row_kind: &str,
) -> Result<Value> {
    let mut v = serde_json::to_value(row)
        .map_err(|e| anyhow::anyhow!("failed to serialize {row_kind} row: {e}"))?;
    if include_profile {
        if let Value::Object(ref mut m) = v {
            m.insert(
                JSON_KEY_PROFILE.to_string(),
                Value::String(profile.to_string()),
            );
        }
    }
    Ok(v)
}

/// Runs `semantic_search` on every target **concurrently**, flattens `(profile, row)` pairs,
/// and errors if **all** profiles fail (so CI/scripts see a non-zero exit when nothing succeeded).
///
/// `fan_out` schedules one async task per profile. Each task clones the query string, builds a
/// [`DashboardsApi`] for that profile's HTTP client, and awaits the same REST call; answers are
/// stitched together so `-p a -p b` produces one combined list.
async fn collect_semantic_search_results(
    targets: &[Arc<ExecutionTarget>],
    query_text: &str,
    limit: u32,
) -> Result<Vec<(String, DashboardSearchResult)>> {
    let query_owned = query_text.to_string();

    let per_profile = fan_out(targets, |target| {
        let query_clone = query_owned.clone();
        async move {
            let api = DashboardsApi::new(&target.client);
            Ok(api.semantic_search(&query_clone, limit).await?)
        }
    })
    .await;

    let mut all_results: Vec<(String, DashboardSearchResult)> = Vec::new();
    for (profile, resp) in report_errors_and_collect_successes(per_profile)? {
        for r in resp.results {
            all_results.push((profile.clone(), r));
        }
    }
    Ok(all_results)
}

/// One `cx dashboards search` hit, custom (semantic) or Grafana (title).
enum SearchRow {
    Custom(DashboardSearchResult),
    Grafana(GrafanaSearchHit),
}

impl SearchRow {
    fn dashboard_type(&self) -> DashboardType {
        match self {
            Self::Custom(_) => DashboardType::Custom,
            Self::Grafana(_) => DashboardType::Grafana,
        }
    }
}

/// Grafana title search on every target. With `strict` (`--type grafana`)
/// failures are errors as for custom search; otherwise they are warnings and
/// a 403 (no Grafana access) is skipped silently.
async fn collect_grafana_search_results(
    targets: &[Arc<ExecutionTarget>],
    query_text: &str,
    limit: u32,
    strict: bool,
) -> Result<Vec<(String, GrafanaSearchHit)>> {
    let query_owned = query_text.to_string();
    let per_profile = fan_out(targets, |target| {
        let query_clone = query_owned.clone();
        async move {
            let api = GrafanaApi::new(&target.client);
            Ok(api.search_ranked(&query_clone, limit).await?)
        }
    })
    .await;
    merge_grafana_search_results(per_profile, strict)
}

fn merge_grafana_search_results(
    per_profile: Vec<(String, Result<Vec<GrafanaSearchHit>>)>,
    strict: bool,
) -> Result<Vec<(String, GrafanaSearchHit)>> {
    let per_profile = if strict {
        report_errors_and_collect_successes(per_profile)?
    } else {
        let mut ok = Vec::new();
        for (profile, res) in per_profile {
            match res {
                Ok(hits) => ok.push((profile, hits)),
                Err(e) if matches!(e.downcast_ref(), Some(CxError::Permission(_))) => {}
                Err(e) => eprintln!(
                    "{}",
                    format!(
                        "warning: Grafana dashboard search failed for profile '{profile}': {e}"
                    )
                    .yellow()
                ),
            }
        }
        ok
    };
    Ok(per_profile
        .into_iter()
        .flat_map(|(profile, hits)| hits.into_iter().map(move |h| (profile.clone(), h)))
        .collect())
}

fn semantic_search_merged_json_rows(
    rows: &[(String, SearchRow)],
    include_profile: bool,
) -> Result<Vec<Value>> {
    rows.iter()
        .map(|(profile, r)| {
            let mut v = match r {
                SearchRow::Custom(r) => {
                    profiled_api_row_to_json(profile, r, include_profile, "dashboard search")?
                }
                SearchRow::Grafana(r) => {
                    profiled_api_row_to_json(profile, r, include_profile, "dashboard search")?
                }
            };
            if let Value::Object(ref mut m) = v {
                m.insert(
                    "dashboard_type".to_string(),
                    Value::String(r.dashboard_type().as_str().to_string()),
                );
            }
            Ok(v)
        })
        .collect()
}

fn render_semantic_search_text_table(rows: &[(String, SearchRow)], include_profile: bool) {
    if rows.is_empty() {
        println!("{}", "No matching dashboards found.".yellow());
        return;
    }
    let table_rows: Vec<Vec<String>> = rows
        .iter()
        .map(|(profile, row)| match row {
            SearchRow::Custom(r) => vec![
                profile.clone(),
                "custom".to_string(),
                r.dashboard_id.clone(),
                r.dashboard_name.clone().unwrap_or_default(),
                r.dashboard_folder.clone().unwrap_or_default(),
                r.widget_count.map(|n| n.to_string()).unwrap_or_default(),
                format!("{:.3}", r.similarity),
                r.semantic_description
                    .as_deref()
                    .or(r.description.as_deref())
                    .unwrap_or_default()
                    .chars()
                    .take(60)
                    .collect(),
            ],
            SearchRow::Grafana(r) => vec![
                profile.clone(),
                "grafana".to_string(),
                r.dashboard_id.clone(),
                r.dashboard_name.clone().unwrap_or_default(),
                r.dashboard_folder.clone().unwrap_or_default(),
                String::new(),
                String::new(),
                String::new(),
            ],
        })
        .collect();
    render::render_table(
        &[
            "Type",
            "ID",
            "Name",
            "Folder",
            "Widgets",
            "Similarity",
            "Description",
        ],
        table_rows,
        include_profile,
    );
}

async fn collect_query_search_results(
    targets: &[Arc<ExecutionTarget>],
    query_text: &str,
    limit: u32,
) -> Result<Vec<(String, QuerySearchResult)>> {
    let query_owned = query_text.to_string();
    let per_profile = fan_out(targets, |target| {
        let query_clone = query_owned.clone();
        async move {
            let api = DashboardsApi::new(&target.client);
            Ok(api.search_queries(&query_clone, limit).await?)
        }
    })
    .await;

    let mut all_results: Vec<(String, QuerySearchResult)> = Vec::new();
    for (profile, resp) in report_errors_and_collect_successes(per_profile)? {
        for r in resp.results {
            all_results.push((profile.clone(), r));
        }
    }
    Ok(all_results)
}

fn query_search_merged_json_rows(
    rows: &[(String, QuerySearchResult)],
    include_profile: bool,
) -> Result<Vec<Value>> {
    rows.iter()
        .map(|(profile, r)| {
            profiled_api_row_to_json(profile, r, include_profile, "dashboard query search")
        })
        .collect()
}

fn render_query_search_text_table(rows: &[(String, QuerySearchResult)], include_profile: bool) {
    if rows.is_empty() {
        println!("{}", "No matching queries found.".yellow());
        return;
    }
    let table_rows: Vec<Vec<String>> = rows
        .iter()
        .map(|(profile, r)| {
            vec![
                profile.clone(),
                r.query_text.clone(),
                r.dashboard_name.clone().unwrap_or_default(),
                r.widget_title.clone().unwrap_or_default(),
                format!("{:.3}", r.similarity),
            ]
        })
        .collect();
    render::render_table(
        &["Query", "Dashboard", "Widget", "Similarity"],
        table_rows,
        include_profile,
    );
}

async fn collect_queries_by_field_results(
    targets: &[Arc<ExecutionTarget>],
    field_path: &str,
    limit: u32,
) -> Result<Vec<(String, QueryByFieldResult)>> {
    let field_path_owned = field_path.to_string();
    let per_profile = fan_out(targets, |target| {
        let field_path_clone = field_path_owned.clone();
        async move {
            let api = DashboardsApi::new(&target.client);
            Ok(api.queries_by_field(&field_path_clone, limit).await?)
        }
    })
    .await;

    let mut all_results: Vec<(String, QueryByFieldResult)> = Vec::new();
    for (profile, resp) in report_errors_and_collect_successes(per_profile)? {
        for r in resp.queries {
            all_results.push((profile.clone(), r));
        }
    }
    Ok(all_results)
}

fn queries_by_field_merged_json_rows(
    rows: &[(String, QueryByFieldResult)],
    include_profile: bool,
) -> Result<Vec<Value>> {
    rows.iter()
        .map(|(profile, r)| {
            profiled_api_row_to_json(profile, r, include_profile, "dashboard queries-by-field")
        })
        .collect()
}

fn render_queries_by_field_text_table(
    rows: &[(String, QueryByFieldResult)],
    field_path: &str,
    include_profile: bool,
) {
    if rows.is_empty() {
        println!(
            "{}",
            format!("No queries found referencing {field_path:?}.").yellow()
        );
        return;
    }
    let table_rows: Vec<Vec<String>> = rows
        .iter()
        .map(|(profile, r)| {
            vec![
                profile.clone(),
                r.query_text.clone(),
                r.dashboard_name.clone().unwrap_or_default(),
                r.widget_title.clone().unwrap_or_default(),
                r.matched_fields.join(", "),
            ]
        })
        .collect();
    render::render_table(
        &["Query", "Dashboard", "Widget", "Matched Fields"],
        table_rows,
        include_profile,
    );
}

// ── Subcommand runners ────────────────────────────────────────────────────────

pub async fn run_semantic_search(
    targets: &[Arc<ExecutionTarget>],
    query_text: &str,
    limit: u32,
    dashboard_type: Option<DashboardType>,
    output: OutputFormat,
) -> Result<()> {
    if query_text.trim().is_empty() {
        bail!("query text cannot be empty");
    }
    eprintln!(
        "{}",
        format!("Searching dashboards for: {query_text:?}…").dimmed()
    );

    let include_profile = targets.len() > 1;
    let want_custom = dashboard_type != Some(DashboardType::Grafana);
    let want_grafana = dashboard_type != Some(DashboardType::Custom);

    let (custom, grafana) = tokio::join!(
        async {
            if want_custom {
                collect_semantic_search_results(targets, query_text, limit).await
            } else {
                Ok(Vec::new())
            }
        },
        async {
            if want_grafana {
                collect_grafana_search_results(targets, query_text, limit, !want_custom).await
            } else {
                Ok(Vec::new())
            }
        }
    );
    let mut all_results: Vec<(String, SearchRow)> = custom?
        .into_iter()
        .map(|(p, r)| (p, SearchRow::Custom(r)))
        .collect();
    all_results.extend(
        grafana?
            .into_iter()
            .map(|(p, r)| (p, SearchRow::Grafana(r))),
    );

    match output {
        OutputFormat::Json => {
            let json_rows = semantic_search_merged_json_rows(&all_results, include_profile)?;
            render::render_json(&json_rows)?;
        }
        OutputFormat::Toon => {
            let json_rows = semantic_search_merged_json_rows(&all_results, include_profile)?;
            render::render_toon(&json_rows)?;
        }
        OutputFormat::Text => render_semantic_search_text_table(&all_results, include_profile),
    }

    Ok(())
}

pub async fn run_catalog(targets: &[Arc<ExecutionTarget>], output: OutputFormat) -> Result<()> {
    eprintln!("{}", "Fetching dashboard catalog...".dimmed());

    let include_profile = targets.len() > 1;

    let per_profile = fan_out(targets, |t| async move {
        let api = DashboardsApi::new(&t.client);
        Ok(api.catalog().await?)
    })
    .await;

    let mut all_rows: Vec<Value> = Vec::new();
    let mut all_items: Vec<(String, api::DashboardCatalogItem)> = Vec::new();
    for (profile, resp) in report_errors_and_collect_successes(per_profile)? {
        // Print the dashboards catalog page link to stderr once per
        // profile. Skip when there are no dashboards, since there's
        // nothing to view.
        if !resp.items.is_empty() {
            crate::execution::emit_console_link_for_profile(targets, &profile, |b| {
                crate::console_url::dashboards_url(b)
            })
            .await;
        }
        for item in resp.items {
            all_rows.push(catalog_item_to_json(&item, include_profile, &profile));
            all_items.push((profile.clone(), item));
        }
    }

    match output {
        OutputFormat::Json => render::render_json(&all_rows)?,
        OutputFormat::Toon => {
            let toon =
                toon_encode(&all_rows).map_err(|e| anyhow::anyhow!("TOON encoding failed: {e}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => {
            if all_items.is_empty() {
                render::print_no_results("No dashboards found.");
                return Ok(());
            }
            let rows: Vec<Vec<String>> = all_items
                .iter()
                .map(|(profile, item)| {
                    vec![
                        profile.clone(),
                        item.id.clone().unwrap_or_default(),
                        item.name.clone().unwrap_or_default(),
                        item.folder
                            .as_ref()
                            .and_then(|f| f.name.clone())
                            .unwrap_or_default(),
                        item.update_time.clone().unwrap_or_default(),
                        render::bool_display(item.is_pinned),
                        render::bool_display(item.is_locked),
                    ]
                })
                .collect();
            render::render_table(
                &["ID", "Name", "Folder", "Updated", "Pinned", "Locked"],
                rows,
                include_profile,
            );
        }
    }

    Ok(())
}

pub async fn run_search(
    targets: &[Arc<ExecutionTarget>],
    query_text: &str,
    limit: u32,
    output: OutputFormat,
) -> Result<()> {
    if query_text.trim().is_empty() {
        bail!("query text cannot be empty");
    }
    eprintln!(
        "{}",
        format!("Searching dashboard queries for: {query_text:?}…").dimmed()
    );

    let include_profile = targets.len() > 1;
    let all_results = collect_query_search_results(targets, query_text, limit).await?;

    match output {
        OutputFormat::Json => {
            let json_rows = query_search_merged_json_rows(&all_results, include_profile)?;
            render::render_json(&json_rows)?;
        }
        OutputFormat::Toon => {
            let json_rows = query_search_merged_json_rows(&all_results, include_profile)?;
            render::render_toon(&json_rows)?;
        }
        OutputFormat::Text => render_query_search_text_table(&all_results, include_profile),
    }

    Ok(())
}

pub async fn run_queries_by_field(
    targets: &[Arc<ExecutionTarget>],
    field_path: &str,
    limit: u32,
    output: OutputFormat,
) -> Result<()> {
    if field_path.trim().is_empty() {
        bail!("field path cannot be empty");
    }
    eprintln!(
        "{}",
        format!("Finding queries referencing field {field_path:?}…").dimmed()
    );

    let include_profile = targets.len() > 1;
    let all_results = collect_queries_by_field_results(targets, field_path, limit).await?;

    match output {
        OutputFormat::Json => {
            let json_rows = queries_by_field_merged_json_rows(&all_results, include_profile)?;
            render::render_json(&json_rows)?;
        }
        OutputFormat::Toon => {
            let json_rows = queries_by_field_merged_json_rows(&all_results, include_profile)?;
            render::render_toon(&json_rows)?;
        }
        OutputFormat::Text => {
            render_queries_by_field_text_table(&all_results, field_path, include_profile);
        }
    }

    Ok(())
}

/// Whether `err` means "no such dashboard of this type".
///
/// Custom: 400 (a Grafana-shaped uid is rejected) or 404. Grafana: 404, and
/// 403 when the id was only being tried as a Grafana uid (the proxy answers
/// 403 to users without Grafana access whatever the uid).
fn is_dashboard_miss(kind: DashboardType, err: &CxError, probing: bool) -> bool {
    match (kind, err) {
        (DashboardType::Custom, CxError::Api { status, .. }) => matches!(status, 400 | 404),
        (DashboardType::Grafana, CxError::Api { status: 404, .. }) => true,
        (DashboardType::Grafana, CxError::Permission(_)) => probing,
        _ => false,
    }
}

/// How a miss is listed in "not found (checked: ...)".
fn miss_label(kind: DashboardType, err: &CxError) -> &'static str {
    match (kind, err) {
        (DashboardType::Grafana, CxError::Permission(_)) => "grafana (no access)",
        _ => kind.as_str(),
    }
}

/// Fetch a dashboard by trying each type in `kinds`, in order.
async fn fetch_dashboard(
    client: &CxClient,
    id: &str,
    kinds: &[DashboardType],
) -> Result<(DashboardType, Value)> {
    let probing = kinds.len() > 1;
    let mut misses: Vec<&str> = Vec::new();
    let mut failures: Vec<(DashboardType, CxError)> = Vec::new();
    for &kind in kinds {
        let res = match kind {
            DashboardType::Custom => DashboardsApi::new(client).get(id).await,
            DashboardType::Grafana => GrafanaApi::new(client).get(id).await,
        };
        match res {
            Ok(v) => return Ok((kind, v)),
            Err(e) if is_dashboard_miss(kind, &e, probing) => misses.push(miss_label(kind, &e)),
            Err(e) => failures.push((kind, e)),
        }
    }
    if failures.is_empty() {
        bail!("Dashboard {id} not found (checked: {})", misses.join(", "));
    }
    if failures.len() == 1 && misses.is_empty() {
        let (_, e) = failures.remove(0);
        return Err(e.into());
    }
    let mut msg = format!("Failed to fetch dashboard {id}");
    if !misses.is_empty() {
        msg.push_str(&format!(": not a {} dashboard", misses.join(" or ")));
    }
    for (kind, e) in failures {
        msg.push_str(&format!("; {} lookup failed: {e}", kind.as_str()));
    }
    bail!(msg)
}

/// Get a custom or hosted Grafana dashboard by id or link.
///
/// A link names its type; a bare id is tried as `dashboard_type` if given,
/// else as a custom dashboard, then as a Grafana uid. The output is the
/// API's own JSON (`{dashboard, ...}`) plus `dashboardType`. A Grafana
/// dashboard's library panels are filled in from the library.
pub async fn run_get(
    targets: &[Arc<ExecutionTarget>],
    dashboard_ref: &str,
    dashboard_type: Option<DashboardType>,
    output: OutputFormat,
) -> Result<()> {
    let (dashboard_id, link_type) = parse_dashboard_ref(dashboard_ref);
    if dashboard_id.is_empty() {
        bail!("dashboard id cannot be empty");
    }
    let kinds = match link_type.or(dashboard_type) {
        Some(kind) => vec![kind],
        None => vec![DashboardType::Custom, DashboardType::Grafana],
    };
    eprintln!(
        "{}",
        format!("Fetching dashboard {dashboard_id}...").dimmed()
    );

    let include_profile = targets.len() > 1;
    let dashboard_id = dashboard_id.as_str();

    let per_profile = fan_out(targets, |target| {
        let kinds = kinds.clone();
        async move { fetch_dashboard(&target.client, dashboard_id, &kinds).await }
    })
    .await;

    let mut all_results: Vec<Value> = Vec::new();
    for (profile, (kind, mut val)) in report_errors_and_collect_successes(per_profile)? {
        if let Value::Object(ref mut m) = val {
            m.insert(
                "dashboardType".to_string(),
                Value::String(kind.as_str().to_string()),
            );
        }
        if include_profile {
            render::tag_get_result(&mut val, &profile);
        }
        crate::execution::emit_console_link_for_profile(targets, &profile, |b| match kind {
            DashboardType::Custom => crate::console_url::dashboard_url(b, dashboard_id),
            DashboardType::Grafana => crate::console_url::grafana_dashboard_url(b, dashboard_id),
        })
        .await;
        all_results.push(val);
    }

    match output {
        OutputFormat::Json => render::render_json_auto(&all_results)?,
        OutputFormat::Toon => {
            let toon = toon_encode(&all_results)
                .map_err(|e| anyhow::anyhow!("TOON encoding failed: {e}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => {
            render::render_get_text(
                &all_results,
                include_profile,
                "Dashboard not found.",
                Some(&|val| {
                    let field = |keys: &[&str]| {
                        keys.iter()
                            .find_map(|k| {
                                val.get(*k)
                                    .or_else(|| val.get("dashboard").and_then(|d| d.get(*k)))
                                    .and_then(|v| v.as_str())
                            })
                            .unwrap_or("")
                    };
                    let name = field(&["name", "title"]);
                    let id = field(&["id", "uid"]);
                    let desc = field(&["description"]);
                    let kind = field(&["dashboardType"]);

                    println!(
                        "{}: {}",
                        "Name".bold(),
                        if name.is_empty() { "-" } else { name }
                    );
                    println!(
                        "{}:   {}",
                        "ID".bold(),
                        if id.is_empty() { "-" } else { id }
                    );
                    println!("{}: {}", "Type".bold(), kind);
                    if !desc.is_empty() {
                        println!("{}: {}", "Desc".bold(), desc);
                    }
                }),
            )?;
        }
    }

    Ok(())
}

// ── Create ────────────────────────────────────────────────────────────────────

/// Generate a random hex string for the `requestId` envelope field.
fn new_request_id() -> String {
    let mut rng = rand::rng();
    (0..16)
        .map(|_| format!("{:02x}", rng.random::<u8>()))
        .collect()
}

/// Read a JSON payload from a file path or stdin (when `from_file == "-"`),
/// and normalize it into the inner `dashboard` object expected by the
/// `CreateDashboard` API. Accepts either the bare dashboard JSON or the
/// `{ "dashboard": {...} }` wrapper form.
fn read_dashboard_body(from_file: &str) -> Result<Value> {
    let raw = if from_file == "-" {
        eprintln!("{}", "Reading dashboard definition from stdin...".dimmed());
        let mut buf = String::new();
        std::io::stdin().read_to_string(&mut buf)?;
        buf
    } else {
        eprintln!(
            "{}",
            format!("Reading dashboard definition from {from_file}...").dimmed()
        );
        std::fs::read_to_string(from_file)?
    };

    let parsed: Value = serde_json::from_str(&raw)?;

    // Allow either a bare dashboard doc or a pre-wrapped request payload.
    let dashboard = if parsed.get("dashboard").is_some() {
        parsed
            .get("dashboard")
            .cloned()
            .unwrap_or_else(|| json!({}))
    } else {
        parsed
    };

    if !dashboard.is_object() {
        bail!("Dashboard JSON must be a JSON object (got {})", dashboard);
    }
    if dashboard.get("layout").is_none() {
        bail!(
            "Dashboard JSON is missing required 'layout' field. See `cx dashboards create --help`."
        );
    }

    Ok(dashboard)
}

pub async fn run_create(
    targets: &[Arc<ExecutionTarget>],
    from_file: &str,
    folder_id: Option<&str>,
    output: OutputFormat,
) -> Result<()> {
    let mut dashboard = read_dashboard_body(from_file)?;

    // Inject folder assignment if the caller provided one.
    if let Some(folder) = folder_id {
        if let Value::Object(ref mut m) = dashboard {
            m.insert(
                "folderId".to_string(),
                json!({ "value": folder.to_string() }),
            );
        }
    }

    let name = dashboard
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("<unnamed>")
        .to_string();

    eprintln!("{}", format!("Creating dashboard '{name}'...").dimmed());

    let include_profile = targets.len() > 1;

    let per_profile = fan_out(targets, |t| {
        let dashboard = dashboard.clone();
        async move {
            let body = json!({
                "requestId": new_request_id(),
                "dashboard": dashboard,
            });
            let api = DashboardsApi::new(&t.client);
            Ok(api.create(&body).await?)
        }
    })
    .await;

    let mut all_results: Vec<Value> = Vec::new();
    for (profile, mut resp) in report_errors_and_collect_successes(per_profile)? {
        let created_id = dashboard_id_from_response(&resp);
        render::print_created(
            "Created",
            "dashboard",
            Some(&name),
            created_id.as_deref(),
            &profile,
        );
        if let Some(id) = &created_id {
            crate::execution::emit_console_link_for_profile(targets, &profile, |b| {
                crate::console_url::dashboard_url(b, id)
            })
            .await;
        }
        if include_profile {
            render::tag_get_result(&mut resp, &profile);
        }
        all_results.push(resp);
    }

    match output {
        OutputFormat::Json => render::render_json_auto(&all_results)?,
        OutputFormat::Toon => {
            let toon = toon_encode(&all_results)
                .map_err(|e| anyhow::anyhow!("TOON encoding failed: {e}"))?;
            println!("{toon}");
        }
        // Status lines already printed to stderr via `print_created`.
        OutputFormat::Text => {}
    }

    Ok(())
}

// ── Replace ──────────────────────────────────────────────────────────────────

pub async fn run_replace(
    targets: &[Arc<ExecutionTarget>],
    from_file: &str,
    output: OutputFormat,
    yes: bool,
    agent_mode: bool,
) -> Result<()> {
    let dashboard = read_dashboard_body(from_file)?;

    let dash_id = dashboard
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "Dashboard JSON is missing required 'id' field. \
                 Use `cx dashboards get <id> -o json` to fetch the full definition, \
                 then pass the edited JSON to `cx dashboards replace`."
            )
        })?;

    let name = dashboard
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("<unnamed>")
        .to_string();

    confirm_destructive(
        &format!("Replace dashboard '{name}' ({dash_id})?"),
        yes,
        agent_mode,
    )?;

    eprintln!("{}", format!("Replacing dashboard '{name}'...").dimmed());

    let include_profile = targets.len() > 1;

    let per_profile = fan_out(targets, |t| {
        let dashboard = dashboard.clone();
        async move {
            let body = json!({
                "requestId": new_request_id(),
                "dashboard": dashboard,
            });
            let api = DashboardsApi::new(&t.client);
            Ok(api.replace(&body).await?)
        }
    })
    .await;

    let mut all_results: Vec<Value> = Vec::new();
    for (profile, mut resp) in report_errors_and_collect_successes(per_profile)? {
        // The request already carried the dashboard's id (`dash_id`, required above), so
        // fall back to it when the replace response comes back without one — some
        // deployments return an empty body on a successful replace.
        let replaced_id = dashboard_id_from_response(&resp).or_else(|| Some(dash_id.to_string()));
        render::print_created(
            "Replaced",
            "dashboard",
            Some(&name),
            replaced_id.as_deref(),
            &profile,
        );
        if let Some(id) = &replaced_id {
            crate::execution::emit_console_link_for_profile(targets, &profile, |b| {
                crate::console_url::dashboard_url(b, id)
            })
            .await;
        }
        if include_profile {
            render::tag_get_result(&mut resp, &profile);
        }
        all_results.push(resp);
    }

    match output {
        OutputFormat::Json => render::render_json_auto(&all_results)?,
        OutputFormat::Toon => {
            let toon = toon_encode(&all_results)
                .map_err(|e| anyhow::anyhow!("TOON encoding failed: {e}"))?;
            println!("{toon}");
        }
        // Status lines already printed to stderr via `print_created`.
        OutputFormat::Text => {}
    }

    Ok(())
}

// ── Delete ────────────────────────────────────────────────────────────────────

pub async fn run_delete(targets: &[Arc<ExecutionTarget>], id: &str) -> Result<()> {
    eprintln!("{}", format!("Deleting dashboard {id}...").dimmed());
    let dashboard_id_owned = id.to_string();
    let per_profile = fan_out(targets, |target| {
        let dashboard_id_clone = dashboard_id_owned.clone();
        async move {
            let api = DashboardsApi::new(&target.client);
            api.delete(&dashboard_id_clone).await?;
            Ok(())
        }
    })
    .await;
    for (profile, ()) in report_errors_and_collect_successes(per_profile)? {
        eprintln!(
            "{}",
            format!("Dashboard {id} deleted in profile '{profile}'.").green()
        );
    }
    Ok(())
}

// ── Folders ───────────────────────────────────────────────────────────────────

pub async fn run_folders_list(
    targets: &[Arc<ExecutionTarget>],
    output: OutputFormat,
) -> Result<()> {
    eprintln!("{}", "Fetching dashboard folders...".dimmed());

    let include_profile = targets.len() > 1;

    let per_profile = fan_out(targets, |t| async move {
        let api = DashboardsApi::new(&t.client);
        Ok(api.folders().await?)
    })
    .await;

    let mut all_rows: Vec<Value> = Vec::new();
    let mut all_items: Vec<(String, DashboardFolderItem)> = Vec::new();
    for (profile, resp) in report_errors_and_collect_successes(per_profile)? {
        // Folders live in the same catalog UI as the dashboards themselves,
        // so link to the same page. Skip when there are no folders.
        if !resp.folders.is_empty() {
            crate::execution::emit_console_link_for_profile(targets, &profile, |b| {
                crate::console_url::dashboards_url(b)
            })
            .await;
        }
        for item in resp.folders {
            all_rows.push(folder_item_to_json(&item, include_profile, &profile));
            all_items.push((profile.clone(), item));
        }
    }

    match output {
        OutputFormat::Json => render::render_json(&all_rows)?,
        OutputFormat::Toon => {
            let toon =
                toon_encode(&all_rows).map_err(|e| anyhow::anyhow!("TOON encoding failed: {e}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => {
            if all_items.is_empty() {
                render::print_no_results("No dashboard folders found.");
                return Ok(());
            }
            let rows: Vec<Vec<String>> = all_items
                .iter()
                .map(|(profile, item)| {
                    vec![
                        profile.clone(),
                        item.id_str().unwrap_or("").to_string(),
                        item.name.clone().unwrap_or_default(),
                        item.parent_id_str().unwrap_or("").to_string(),
                    ]
                })
                .collect();
            render::render_table(&["ID", "Name", "Parent ID"], rows, include_profile);
        }
    }

    Ok(())
}

pub async fn run_folders_create(
    targets: &[Arc<ExecutionTarget>],
    name: &str,
    parent_id: Option<&str>,
    output: OutputFormat,
) -> Result<()> {
    if name.trim().is_empty() {
        bail!("folder name cannot be empty");
    }
    eprintln!(
        "{}",
        format!("Creating dashboard folder '{name}'...").dimmed()
    );

    let include_profile = targets.len() > 1;
    let name_owned = name.to_string();
    let parent_id_owned = parent_id.map(|s| s.to_string());

    let per_profile = fan_out(targets, |t| {
        let name = name_owned.clone();
        let parent_id = parent_id_owned.clone();
        async move {
            let mut folder = json!({ "name": name });
            if let (Some(p), Value::Object(ref mut m)) = (parent_id.as_ref(), &mut folder) {
                m.insert("parentId".to_string(), Value::String(p.clone()));
            }
            let body = json!({
                "requestId": new_request_id(),
                "folder": folder,
            });
            let api = DashboardsApi::new(&t.client);
            Ok(api.folders_create(&body).await?)
        }
    })
    .await;

    let mut all_results: Vec<Value> = Vec::new();
    for (profile, mut resp) in report_errors_and_collect_successes(per_profile)? {
        let created_id = folder_id_from_response(&resp);
        render::print_created(
            "Created",
            "dashboard folder",
            Some(name),
            created_id.as_deref(),
            &profile,
        );
        if include_profile {
            render::tag_get_result(&mut resp, &profile);
        }
        all_results.push(resp);
    }

    match output {
        OutputFormat::Json => render::render_json_auto(&all_results)?,
        OutputFormat::Toon => {
            let toon = toon_encode(&all_results)
                .map_err(|e| anyhow::anyhow!("TOON encoding failed: {e}"))?;
            println!("{toon}");
        }
        // Status lines already printed to stderr via `print_created`.
        OutputFormat::Text => {}
    }

    Ok(())
}

pub async fn run_folders_delete(targets: &[Arc<ExecutionTarget>], id: &str) -> Result<()> {
    eprintln!("{}", format!("Deleting dashboard folder {id}...").dimmed());
    let folder_id_owned = id.to_string();
    let per_profile = fan_out(targets, |target| {
        let folder_id_clone = folder_id_owned.clone();
        async move {
            let api = DashboardsApi::new(&target.client);
            api.folders_delete(&folder_id_clone).await?;
            Ok(())
        }
    })
    .await;
    for (profile, ()) in report_errors_and_collect_successes(per_profile)? {
        eprintln!(
            "{}",
            format!("Folder {id} deleted in profile '{profile}'.").green()
        );
    }
    Ok(())
}

// ── Check (CheckDashboard) ────────────────────────────────────────────────────

/// Build the `CheckDashboardRequest` JSON body for the `dashboardId` oneof arm.
fn check_body_from_id(dashboard_id: &str) -> Value {
    json!({ "dashboardId": dashboard_id })
}

/// Build the `CheckDashboardRequest` JSON body for the `dashboard` oneof arm,
/// reusing `read_dashboard_body` to normalize a bare doc or a
/// `{ "dashboard": {...} }` wrapper into the inner dashboard object.
fn check_body_from_file(from_file: &str) -> Result<Value> {
    let dashboard = read_dashboard_body(from_file)?;
    Ok(json!({ "dashboard": dashboard }))
}

/// Colorize a severity string for text output.
fn severity_colored(severity: IssueSeverity) -> String {
    let s = match severity {
        IssueSeverity::SeverityError => "SEVERITY_ERROR",
        IssueSeverity::SeverityWarning => "SEVERITY_WARNING",
        IssueSeverity::SeverityUnspecified => "SEVERITY_UNSPECIFIED",
    };
    match severity {
        IssueSeverity::SeverityError => s.red().to_string(),
        IssueSeverity::SeverityWarning => s.yellow().to_string(),
        IssueSeverity::SeverityUnspecified => s.dimmed().to_string(),
    }
}

/// Build one issue row as JSON for `json` / `toon` output.
fn issue_json_row(issue: &api::DashboardCheckIssue, profile: &str, include_profile: bool) -> Value {
    let mut row = serde_json::to_value(issue).unwrap_or_else(|_| json!({}));
    if include_profile {
        if let Value::Object(ref mut m) = row {
            m.insert(
                JSON_KEY_PROFILE.to_string(),
                Value::String(profile.to_string()),
            );
        }
    }
    row
}

/// Validate a dashboard definition without persisting it
/// (`DashboardsService.CheckDashboard`).
///
/// Exactly one of `from_file` or `dashboard_id` must be supplied:
/// - `from_file` — path to a JSON file (or `-` for stdin) holding either a
///   bare dashboard doc or a `{ "dashboard": {...} }` wrapper.
/// - `dashboard_id` — validate a stored dashboard by id.
///
/// Read-only. Exits non-zero if any error-severity issue is found (CI gate).
/// In multi-profile fan-out, any profile returning error-severity issues
/// causes a non-zero exit, even if other profiles are clean — this is a
/// deliberate carve-out from the usual "exit 0 if any profile succeeds" rule,
/// because `check` is a validation gate first.
pub async fn run_check(
    targets: &[Arc<ExecutionTarget>],
    from_file: Option<&str>,
    dashboard_id: Option<&str>,
    output: OutputFormat,
) -> Result<()> {
    // Mutually exclusive sources. clap enforces "both" via `conflicts_with`;
    // we guard "neither" here with a clear message.
    let body = match (from_file, dashboard_id) {
        (Some(path), None) => {
            eprintln!("{}", "Checking dashboard from file...".dimmed());
            check_body_from_file(path)?
        }
        (None, Some(id)) => {
            if id.trim().is_empty() {
                bail!("dashboard id cannot be empty");
            }
            eprintln!("{}", format!("Checking dashboard {id}...").dimmed());
            check_body_from_id(id)
        }
        (Some(_), Some(_)) => {
            bail!("`--from-file` and `<dashboard_id>` are mutually exclusive; specify one")
        }
        (None, None) => {
            bail!("specify either `--from-file <path>` or a `<dashboard_id>` to check")
        }
    };

    let include_profile = targets.len() > 1;

    let per_profile = fan_out(targets, |t| {
        let body = body.clone();
        async move {
            let api = DashboardsApi::new(&t.client);
            Ok(api.check(&body).await?)
        }
    })
    .await;

    let mut all_issues: Vec<(String, Vec<api::DashboardCheckIssue>)> = Vec::new();
    for (profile, resp) in report_errors_and_collect_successes(per_profile)? {
        if let Some(id) = dashboard_id {
            crate::execution::emit_console_link_for_profile(targets, &profile, |b| {
                crate::console_url::dashboard_url(b, id)
            })
            .await;
        }
        all_issues.push((profile, resp.issues));
    }

    // CI-gate semantics: any error-severity issue (in any profile) fails.
    let total_errors = all_issues
        .iter()
        .flat_map(|(_, issues)| issues.iter())
        .filter(|i| i.severity.is_failure())
        .count();
    let total_issues = all_issues.iter().map(|(_, i)| i.len()).sum::<usize>();

    match output {
        OutputFormat::Json => {
            let mut rows: Vec<Value> = Vec::new();
            for (profile, issues) in &all_issues {
                for issue in issues {
                    rows.push(issue_json_row(issue, profile, include_profile));
                }
            }
            render::render_json(&rows)?;
        }
        OutputFormat::Toon => {
            let mut rows: Vec<Value> = Vec::new();
            for (profile, issues) in &all_issues {
                for issue in issues {
                    rows.push(issue_json_row(issue, profile, include_profile));
                }
            }
            render::render_toon(&rows)?;
        }
        OutputFormat::Text => {
            if total_issues == 0 {
                println!("{}", "Dashboard is valid (no issues)".green());
            } else {
                let mut rows: Vec<Vec<String>> = Vec::new();
                for (profile, issues) in &all_issues {
                    for issue in issues {
                        let row = vec![
                            profile.clone(),
                            severity_colored(issue.severity),
                            issue.location.clone().unwrap_or_default(),
                            issue.message.clone().unwrap_or_default(),
                        ];
                        rows.push(row);
                    }
                }
                render::render_table(&["Severity", "Location", "Message"], rows, include_profile);
            }
        }
    }

    if total_errors > 0 {
        bail!(
            "dashboard check found {total_errors} error(s) across profile(s); {} warning(s) ignored",
            total_issues - total_errors
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grafana_hit(uid: &str) -> GrafanaSearchHit {
        GrafanaSearchHit {
            dashboard_id: uid.into(),
            dashboard_name: None,
            dashboard_folder: None,
            url: None,
        }
    }

    fn forbidden() -> anyhow::Error {
        CxError::Permission("no grafana".into()).into()
    }

    #[test]
    fn grafana_search_lenient_skips_failures() {
        let rows = merge_grafana_search_results(
            vec![
                ("a".into(), Err(forbidden())),
                ("b".into(), Err(anyhow::anyhow!("boom"))),
            ],
            false,
        )
        .unwrap();
        assert!(rows.is_empty());
    }

    #[test]
    fn grafana_search_strict_fails_on_403() {
        let err = merge_grafana_search_results(vec![("a".into(), Err(forbidden()))], true)
            .expect_err("strict 403 must fail");
        assert!(format!("{err:#}").contains("Permission denied"), "{err:#}");
    }

    #[test]
    fn grafana_search_strict_keeps_partial_successes() {
        let rows = merge_grafana_search_results(
            vec![
                ("a".into(), Ok(vec![grafana_hit("u1")])),
                ("b".into(), Err(forbidden())),
            ],
            true,
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, "a");
        assert_eq!(rows[0].1.dashboard_id, "u1");
    }

    #[test]
    fn grafana_403_miss_says_no_access() {
        let forbidden = CxError::Permission("x".into());
        let not_found = CxError::Api {
            status: 404,
            message: "x".into(),
        };
        assert_eq!(
            miss_label(DashboardType::Grafana, &forbidden),
            "grafana (no access)"
        );
        assert_eq!(miss_label(DashboardType::Grafana, &not_found), "grafana");
        assert_eq!(miss_label(DashboardType::Custom, &not_found), "custom");
    }

    #[test]
    fn parses_bare_id() {
        assert_eq!(parse_dashboard_ref(" abc123 "), ("abc123".into(), None));
    }

    #[test]
    fn parses_grafana_links() {
        for link in [
            "https://team.app.eu2.coralogix.com/#/grafana/d/aws_ebs/aws-ebs?orgId=31&var-x=a",
            "https://team.app.eu2.coralogix.com/grafana/d/aws_ebs",
            "(https://team.app.eu2.coralogix.com/grafana/d/aws_ebs)",
        ] {
            assert_eq!(
                parse_dashboard_ref(link),
                ("aws_ebs".into(), Some(DashboardType::Grafana)),
                "{link}"
            );
        }
    }

    #[test]
    fn parses_custom_links() {
        assert_eq!(
            parse_dashboard_ref("https://t.app.eu2.coralogix.com/#/dashboards/AbC?from=now-1h"),
            ("AbC".into(), Some(DashboardType::Custom))
        );
    }

    /// Regression guard for the `render_table` profile-column contract.
    ///
    /// `format_table` strips the first cell of every row when
    /// `include_profile` is false (single-profile mode). Callers must
    /// therefore push the profile as the first element unconditionally;
    /// conditional placement causes the severity column to be dropped and
    /// the remaining columns to shift left. This test constructs rows the
    /// same way `run_check` does and asserts the severity text survives
    /// rendering in single-profile mode.
    #[test]
    fn run_check_rows_preserve_severity_in_single_profile_output() {
        let profile = "mock-profile";
        let issue = api::DashboardCheckIssue {
            severity: api::IssueSeverity::SeverityWarning,
            message: Some("Query uses deprecated function 'timeShift'".to_string()),
            location: Some("/sections/1/rows/0/widgets/0/queries/0".to_string()),
        };

        // Mirrors the row construction in `run_check`'s Text branch.
        let row = vec![
            profile.to_string(),
            severity_colored(issue.severity),
            issue.location.clone().unwrap_or_default(),
            issue.message.clone().unwrap_or_default(),
        ];

        let rendered = render::format_table(
            &["Severity", "Location", "Message"],
            vec![row],
            false, // single-profile mode
        );

        // Severity text must be present (the bug dropped it via skip(1)).
        assert!(
            rendered.contains("SEVERITY_WARNING"),
            "severity column dropped in single-profile output: {rendered}"
        );
        assert!(
            rendered.contains("/sections/1/rows/0/widgets/0/queries/0"),
            "location column missing in single-profile output: {rendered}"
        );
        assert!(
            rendered.contains("Query uses deprecated function 'timeShift'"),
            "message column missing in single-profile output: {rendered}"
        );
    }
}
