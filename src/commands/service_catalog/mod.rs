use std::sync::Arc;

use anyhow::{anyhow, bail, Result};
use colored::Colorize;
use serde_json::{json, Value};
use toon_format::encode_default as toon_encode;

pub mod api;

use api::{
    normalize_entity_type, normalize_proto_enum, short_enum_name, ApmFilterInput, ColumnMetadata,
    DataParams, EntitiesDataResult, EntitiesInsightDrilldownParams, EntitiesInsightsParams,
    EntityFacetsParams, EntityInsightDrilldownParams, EntityInsightsParams, EntityItem, EntityRef,
    EntityTypeInfo, EntityTypeMetadata, InsightScope, InsightSelection, ServiceCatalogApi,
    TableRow, DIMENSION_FACETS, ENTITY_TYPE_PREFIX, ENVIRONMENT_MATCH_PREFIX,
    EVALUATION_STATUS_PREFIX, FACETED_ENTITY_TYPES, FACET_ID_PREFIX, INSIGHT_ARCHIVE_FILTER_ALL,
    INSIGHT_ARCHIVE_FILTER_ARCHIVED_ONLY, INSIGHT_BREAKDOWN_SORT_PREFIX, INSIGHT_CATEGORY_PREFIX,
    INSIGHT_DIMENSION_PREFIX, INSIGHT_DRILLDOWN_SORT_PREFIX, INSIGHT_TYPE_PREFIX,
    INSIGHT_UNCHECKED_REASON_PREFIX, REQUEST_KIND_PREFIX, SERVICE_ENTITY_TYPE,
    SERVICE_SOURCE_PREFIX, SPAN_KIND_CATEGORY_PREFIX, VALID_ENVIRONMENT_MATCHES, VALID_FACETS,
    VALID_HEALTH_STATUSES, VALID_INSIGHT_BREAKDOWN_SORTS, VALID_INSIGHT_CATEGORIES,
    VALID_INSIGHT_DIMENSIONS, VALID_INSIGHT_DRILLDOWN_SORTS, VALID_INSIGHT_TYPES,
    VALID_REQUEST_KINDS, VALID_SERVICE_SOURCES, VALID_SPAN_KIND_CATEGORIES,
};

use crate::config::OutputFormat;
use crate::execution::{fan_out, report_errors_and_collect_successes, ExecutionTarget};
use crate::render;

// ── Subcommand runners ────────────────────────────────────────────────────────

/// `cx service-catalog entity-types` - the entity types this account has data for.
pub async fn run_entity_types(
    targets: &[Arc<ExecutionTarget>],
    output: OutputFormat,
) -> Result<()> {
    eprintln!("{}", "Fetching entity types...".dimmed());

    let include_profile = targets.len() > 1;

    let per_profile = fan_out(targets, |target| async move {
        let api = ServiceCatalogApi::new(&target.client);
        Ok(api.list_entity_types().await?)
    })
    .await;

    let mut merged: Vec<(String, EntityTypeInfo)> = Vec::new();
    for (profile, resp) in report_errors_and_collect_successes(per_profile)? {
        for item in resp.entity_types {
            merged.push((profile.clone(), item));
        }
    }

    match output {
        OutputFormat::Json | OutputFormat::Toon => {
            let rows: Vec<Value> = merged
                .iter()
                .map(|(profile, item)| entity_type_info_to_json(item, include_profile, profile))
                .collect();
            render_machine_rows(output, &rows)?;
        }
        OutputFormat::Text => {
            if merged.is_empty() {
                render::print_no_results("No entity types found.");
                return Ok(());
            }
            let rows: Vec<Vec<String>> = merged
                .iter()
                .map(|(profile, item)| {
                    vec![
                        profile.clone(),
                        display_or_dash(item.entity_type.as_deref()),
                        display_or_dash(item.id.as_deref()),
                        display_or_dash(item.display_name.as_deref()),
                    ]
                })
                .collect();
            render::render_table(
                &["Entity Type", "ID", "Display Name"],
                rows,
                include_profile,
            );
        }
    }

    Ok(())
}

/// `cx service-catalog schema <entity-type>` - columns/labels schema for one entity type.
pub async fn run_schema(
    targets: &[Arc<ExecutionTarget>],
    entity_type: &str,
    output: OutputFormat,
) -> Result<()> {
    let normalized = normalize_entity_type(entity_type)?;

    eprintln!(
        "{}",
        format!("Fetching schema for entity type '{entity_type}'...").dimmed()
    );

    let include_profile = targets.len() > 1;

    let per_profile = fan_out(targets, |target| {
        let normalized = normalized.clone();
        async move {
            let api = ServiceCatalogApi::new(&target.client);
            Ok(api.entity_type_schema(&normalized).await?)
        }
    })
    .await;

    let mut results: Vec<Value> = Vec::new();
    for (profile, resp) in report_errors_and_collect_successes(per_profile)? {
        let mut val = entity_type_metadata_to_json(&resp);
        if include_profile {
            render::tag_get_result(&mut val, &profile);
        }
        results.push(val);
    }

    match output {
        OutputFormat::Json => render::render_json_auto(&results)?,
        OutputFormat::Toon => render::render_toon(&results)?,
        OutputFormat::Text => {
            render::render_get_text(
                &results,
                include_profile,
                "No schema found.",
                Some(&|val| {
                    println!(
                        "{}: {}",
                        "Display Name".bold(),
                        val.get("display_name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("-")
                    );
                    println!(
                        "{}: {}",
                        "Description".bold(),
                        val.get("description")
                            .and_then(|v| v.as_str())
                            .unwrap_or("-")
                    );
                    println!(
                        "{}: {}",
                        "Group By Limit".bold(),
                        val.get("group_by_limit")
                            .and_then(|v| v.as_i64())
                            .map(|n| n.to_string())
                            .unwrap_or_else(|| "-".to_string())
                    );
                }),
            )?;
        }
    }

    Ok(())
}

/// `cx service-catalog entities <entity-type>` - known entities of one entity type.
pub async fn run_entities(
    targets: &[Arc<ExecutionTarget>],
    entity_type: &str,
    output: OutputFormat,
) -> Result<()> {
    let normalized = normalize_entity_type(entity_type)?;

    eprintln!(
        "{}",
        format!("Fetching entities of type '{entity_type}'...").dimmed()
    );

    let include_profile = targets.len() > 1;

    let per_profile = fan_out(targets, |target| {
        let normalized = normalized.clone();
        async move {
            let api = ServiceCatalogApi::new(&target.client);
            Ok(api.list_entities(&normalized).await?)
        }
    })
    .await;

    let mut merged: Vec<(String, EntityItem)> = Vec::new();
    for (profile, resp) in report_errors_and_collect_successes(per_profile)? {
        for item in resp.entities {
            merged.push((profile.clone(), item));
        }
    }

    match output {
        OutputFormat::Json | OutputFormat::Toon => {
            let rows: Vec<Value> = merged
                .iter()
                .map(|(profile, item)| entity_item_to_json(item, include_profile, profile))
                .collect();
            render_machine_rows(output, &rows)?;
        }
        OutputFormat::Text => {
            if merged.is_empty() {
                render::print_no_results("No entities found.");
                return Ok(());
            }
            let rows: Vec<Vec<String>> = merged
                .iter()
                .map(|(profile, item)| {
                    vec![
                        profile.clone(),
                        display_or_dash(item.name.as_deref()),
                        display_or_dash(item.system.as_deref()),
                        display_or_dash(item.last_seen.as_deref()),
                    ]
                })
                .collect();
            render::render_table(&["Name", "System", "Last Seen"], rows, include_profile);
        }
    }

    Ok(())
}

/// The paging, sorting and name-search flags of `data`, as typed.
#[derive(Default)]
pub struct DataControls<'a> {
    pub page_size: Option<i32>,
    pub page_index: Option<i32>,
    pub sort_column: Option<&'a str>,
    pub sort_order: Option<&'a str>,
    pub name_search: Option<&'a str>,
}

/// `--owner`, `--language` and `--health` of `data`, `insights`, `insight-drilldown`
/// and `facets`.
#[derive(clap::Args, Debug, Default)]
pub struct PopulationFilterArgs {
    /// Owning team id, as `cx service-catalog facets --facet owner` lists
    /// it, e.g. `team-a` (matched case-insensitively). Repeatable or
    /// comma-separated; matches any. Services and databases only.
    #[arg(long = "owner", value_delimiter = ',')]
    pub owners: Vec<String>,

    /// Service language, as `cx service-catalog facets --facet language`
    /// lists it, e.g. java, go, nodejs, python (matched case-insensitively).
    /// Repeatable or comma-separated; matches any. Services only.
    #[arg(long = "language", value_delimiter = ',')]
    pub languages: Vec<String>,

    /// Service health: ok, warning, critical, not-available, or unmonitored
    /// (also accepts the full EVALUATION_STATUS_* name). Repeatable or
    /// comma-separated; matches any. Services only.
    #[arg(long = "health", value_delimiter = ',')]
    pub health_statuses: Vec<String>,
}

/// `--environment` of `insights` and `insight-drilldown`; also part of
/// [`DimensionFilterArgs`].
#[derive(clap::Args, Debug, Default)]
pub struct EnvironmentFilterArgs {
    /// Environment (the deployment_environment_name label), as `cx
    /// service-catalog facets --facet environment` lists it. Repeatable or
    /// comma-separated; matches any.
    #[arg(long = "environment", value_delimiter = ',')]
    pub environments: Vec<String>,
}

impl EnvironmentFilterArgs {
    /// The raw `--filter` values with `--environment` added as one more.
    pub fn with_filters(&self, filters: &[String]) -> Result<Vec<String>> {
        let mut merged = filters.to_vec();
        push_label_flag(
            &mut merged,
            "--environment",
            ENVIRONMENT_LABEL,
            &self.environments,
        )?;
        Ok(merged)
    }
}

/// `--environment` and the catalog dimensions, on `data`, `entity-data` and
/// `facets`. The insights do not narrow by the dimensions, so they take only
/// [`EnvironmentFilterArgs`].
#[derive(clap::Args, Debug, Default)]
pub struct DimensionFilterArgs {
    #[command(flatten)]
    pub environment: EnvironmentFilterArgs,

    /// Environment type (the deployment_environment_type label), as `cx
    /// service-catalog facets --facet environment-type` lists it. Repeatable
    /// or comma-separated; matches any. Fails when the account's metrics do
    /// not carry the label, as the API would drop the filter.
    #[arg(long = "environment-type", value_delimiter = ',')]
    pub environment_types: Vec<String>,

    /// Namespace (the service_namespace label), as `cx service-catalog facets
    /// --facet namespace` lists it. Repeatable or comma-separated; matches
    /// any. Fails when the account's metrics do not carry the label, as the
    /// API would drop the filter.
    #[arg(long = "namespace", value_delimiter = ',')]
    pub namespaces: Vec<String>,

    /// Kubernetes cluster (the k8s_cluster_name label), as `cx
    /// service-catalog facets --facet cluster` lists it. Repeatable or
    /// comma-separated; matches any.
    #[arg(long = "cluster", value_delimiter = ',')]
    pub clusters: Vec<String>,

    /// Tenant (the tenant_name label), as `cx service-catalog facets --facet
    /// tenant` lists it. Repeatable or comma-separated; matches any. Fails
    /// when the account's metrics do not carry the label, as the API would
    /// drop the filter.
    #[arg(long = "tenant", value_delimiter = ',')]
    pub tenants: Vec<String>,
}

impl DimensionFilterArgs {
    /// Each catalog dimension flag with its label and values.
    fn dimension_flags(&self) -> [(&'static str, &'static str, &[String]); 4] {
        [
            (
                "--environment-type",
                ENVIRONMENT_TYPE_LABEL,
                &self.environment_types,
            ),
            ("--namespace", NAMESPACE_LABEL, &self.namespaces),
            ("--cluster", CLUSTER_LABEL, &self.clusters),
            ("--tenant", TENANT_LABEL, &self.tenants),
        ]
    }

    /// The raw `--filter` values with each set flag added as one more.
    /// `entity_types` are as given on the command line. A dimension label is
    /// rejected, whether given as a flag or as `--filter`, on an entity type
    /// outside [`DIMENSIONED_ENTITY_TYPES`], whose schema lists it as neither
    /// filterable nor groupable: the server queries it anyway, and a label
    /// the metrics lack (a cluster on JVMs, any dimension on k8s pods)
    /// returns no rows.
    pub fn with_filters(&self, filters: &[String], entity_types: &[String]) -> Result<Vec<String>> {
        let mut merged = self.environment.with_filters(filters)?;
        for (flag, label, values) in self.dimension_flags() {
            push_label_flag(&mut merged, flag, label, values)?;
        }
        let labels: Vec<&str> = merged
            .iter()
            .filter_map(|raw| raw.split_once('='))
            .map(|(label, _)| label.trim())
            .collect();
        let dimension_set = self
            .dimension_flags()
            .into_iter()
            .find(|(_, label, _)| labels.contains(label));
        let environment_set = labels.contains(&ENVIRONMENT_LABEL);
        for entity_type in entity_types {
            let entity_type = normalize_entity_type(entity_type)?;
            if let Some((flag, label, _)) = dimension_set {
                if !DIMENSIONED_ENTITY_TYPES.contains(&entity_type.as_str()) {
                    bail!(
                        "{flag} (or --filter {label}=) filters services, databases, operations, \
                         database operations and transactions only"
                    );
                }
            }
            if environment_set && entity_type == K8S_POD_ENTITY_TYPE {
                bail!(
                    "--environment (or --filter {ENVIRONMENT_LABEL}=) does not filter k8s pods: \
                     their metrics carry no environment"
                );
            }
        }
        Ok(merged)
    }
}

const ENVIRONMENT_LABEL: &str = "deployment_environment_name";
const ENVIRONMENT_TYPE_LABEL: &str = "deployment_environment_type";
const NAMESPACE_LABEL: &str = "service_namespace";
const CLUSTER_LABEL: &str = "k8s_cluster_name";
const TENANT_LABEL: &str = "tenant_name";
const K8S_POD_ENTITY_TYPE: &str = "ENTITY_TYPE_K8S_POD";

/// The entity types whose schema lists the catalog dimensions as filterable
/// and groupable. k8s pods, JVMs and JVM GC list none: pod metrics carry
/// none of them, and JVM metrics carry service_namespace but no cluster.
const DIMENSIONED_ENTITY_TYPES: &[&str] = &[
    SERVICE_ENTITY_TYPE,
    "ENTITY_TYPE_DATABASE",
    "ENTITY_TYPE_OPERATION",
    "ENTITY_TYPE_DATABASE_OPERATION",
    "ENTITY_TYPE_TRANSACTION",
];

/// Fails on a dimension `--group-by` for an entity type outside
/// [`DIMENSIONED_ENTITY_TYPES`], as [`DimensionFilterArgs::with_filters`] does
/// for the filters: the API rejects cluster and namespace there, and drops
/// tenant and environment type, returning the results ungrouped.
fn reject_dimension_group_by(group_by: &[String], entity_type: &str) -> Result<()> {
    if DIMENSIONED_ENTITY_TYPES.contains(&entity_type) {
        return Ok(());
    }
    if let Some(label) = group_by
        .iter()
        .find(|label| DIMENSION_LABELS.contains(&label.as_str()))
    {
        bail!(
            "--group-by {label} groups services, databases, operations, database operations \
             and transactions only"
        );
    }
    Ok(())
}

/// The catalog dimension labels. The insights accept them but do not narrow
/// by them.
const DIMENSION_LABELS: [&str; 4] = [
    ENVIRONMENT_TYPE_LABEL,
    NAMESPACE_LABEL,
    CLUSTER_LABEL,
    TENANT_LABEL,
];

/// Appends a set flag to `filters` as `label=v1,v2`, so `parse_filters` reads
/// flags and `--filter` alike, and rejects a label given both ways.
fn push_label_flag(
    filters: &mut Vec<String>,
    flag: &str,
    label: &str,
    values: &[String],
) -> Result<()> {
    if values.is_empty() {
        return Ok(());
    }
    if filters.iter().any(|raw| {
        raw.split_once('=')
            .is_some_and(|(name, _)| name.trim() == label)
    }) {
        bail!("{flag} and --filter {label}= both filter {label}; give its values in one of them");
    }
    filters.push(format!(
        "{label}={}",
        trim_non_empty_values(values, flag)?.join(",")
    ));
    Ok(())
}

/// The insights accept the dimension labels but count every entity regardless.
/// Remove this check once the insights narrow by them (CX-75232).
fn reject_dimension_filters(filters: &[ApmFilterInput]) -> Result<()> {
    if let Some(filter) = filters
        .iter()
        .find(|filter| DIMENSION_LABELS.contains(&filter.label_name.as_str()))
    {
        bail!(
            "insights do not narrow by {}; filter them by deployment_environment_name, \
             service_name or the database labels",
            filter.label_name
        );
    }
    Ok(())
}

/// The `--filter` labels the insights read per entity type: a service's name,
/// or a database's system and name. The insights ignore each for the other
/// type, so a request including that type would count it unfiltered.
const INSIGHT_ENTITY_LABELS: [(&str, &[&str]); 2] = [
    (SERVICE_ENTITY_TYPE, &["service_name", "service.name"]),
    (
        "ENTITY_TYPE_DATABASE",
        &["db_system", "db.system", "db_name", "db_namespace"],
    ),
];

/// Fails on an insights `--filter` on a service or database label when another
/// requested entity type is in `entity_types` (full proto names).
fn reject_insight_filters_of_other_types(
    filters: &[ApmFilterInput],
    entity_types: &[String],
) -> Result<()> {
    for (owning_type, labels) in INSIGHT_ENTITY_LABELS {
        let filtered = filters
            .iter()
            .find(|filter| labels.contains(&filter.label_name.as_str()));
        if let Some(filter) = filtered {
            if entity_types.iter().any(|t| t != owning_type) {
                let owning = short_enum_name(owning_type, ENTITY_TYPE_PREFIX);
                let how = if entity_types.iter().any(|t| t == owning_type) {
                    "alone"
                } else {
                    "instead"
                };
                bail!(
                    "{} narrows only {owning}s; request {owning} {how}",
                    filter.label_name
                );
            }
        }
    }
    Ok(())
}

/// The dimension labels the API drops, from the filters (returning every
/// entity) and from `--group-by`, when the account's metrics do not carry them,
/// with their facets. A cluster filter is kept and then matches nothing.
const DROPPED_DIMENSION_FACETS: [(&str, &str); 3] = [
    (ENVIRONMENT_TYPE_LABEL, "FACET_ID_ENVIRONMENT_TYPE"),
    (NAMESPACE_LABEL, "FACET_ID_NAMESPACE"),
    (TENANT_LABEL, "FACET_ID_TENANT"),
];

/// The faceted entity type whose metrics carry `entity_type`'s dimensions.
fn faceted_entity_type(entity_type: &str) -> String {
    match entity_type {
        "ENTITY_TYPE_DATABASE" | "ENTITY_TYPE_DATABASE_OPERATION" => "ENTITY_TYPE_DATABASE",
        _ => SERVICE_ENTITY_TYPE,
    }
    .to_string()
}

/// Fails when `filters` or `group_by` name a label of
/// [`DROPPED_DIMENSION_FACETS`] that the metrics of `faceted_entity_types` do
/// not carry, since the API would drop it: a filter returns every entity, a
/// grouping returns the results ungrouped. One `facets` request, only when
/// such a label is named.
async fn ensure_named_dimensions_carried(
    api: &ServiceCatalogApi<'_>,
    faceted_entity_types: &[String],
    filters: &[ApmFilterInput],
    group_by: &[String],
    start: i64,
    end: i64,
) -> Result<()> {
    let filtered = |label: &str| filters.iter().any(|filter| filter.label_name == label);
    let named = |label: &str| filtered(label) || group_by.iter().any(|g| g == label);
    let facets: Vec<String> = DROPPED_DIMENSION_FACETS
        .iter()
        .filter(|(label, _)| named(label))
        .map(|(_, facet_id)| facet_id.to_string())
        .collect();
    if facets.is_empty() {
        return Ok(());
    }
    let response = api
        .entity_facets(&EntityFacetsParams {
            entity_types: faceted_entity_types,
            filters: &[],
            structured_filters: None,
            facets: &facets,
            start,
            end,
            values_search: None,
            values_limit: Some(1),
        })
        .await?;
    // The label, the flag as given, and what the API returns when it drops it
    // (active, then passive).
    let use_of = |facet_id: &str| {
        let label = DROPPED_DIMENSION_FACETS
            .iter()
            .find(|(_, id)| *id == facet_id)
            .map_or("", |(label, _)| *label);
        if filtered(label) {
            (
                label,
                format!("--{} (or --filter {label}=)", facet_name(facet_id)),
                "return every entity",
                "every entity returned",
            )
        } else {
            (
                label,
                format!("--group-by {label}"),
                "return the results ungrouped",
                "the results returned ungrouped",
            )
        }
    };
    for per_type in json_array(&response, "perType") {
        let entity_type = short_enum_name(json_str(per_type, "entityType"), ENTITY_TYPE_PREFIX);
        if let Some(facet_id) = missing_facets(per_type, &facets).first() {
            let (label, given, returns, _) = use_of(facet_id);
            bail!(
                "this account's {entity_type} metrics do not carry {label}, so the API would \
                 ignore {given} and {returns}"
            );
        }
        for facet_id in json_array(per_type, "unavailableFacets").filter_map(Value::as_str) {
            let (label, given, _, returned) = use_of(facet_id);
            eprintln!(
                "{}",
                format!(
                    "could not check that this account's {entity_type} metrics carry {label}; \
                     if they do not, {given} is ignored and {returned}"
                )
                .yellow()
            );
        }
    }
    Ok(())
}

/// Entity types whose metrics carry a span kind; the API rejects
/// `spanKindCategory` for the others.
const SPAN_KIND_ENTITY_TYPES: &[&str] = &[
    SERVICE_ENTITY_TYPE,
    "ENTITY_TYPE_OPERATION",
    "ENTITY_TYPE_TRANSACTION",
];

/// Entity types that record an owner; the API rejects an owner filter on the others.
const OWNED_ENTITY_TYPES: &[&str] = &[SERVICE_ENTITY_TYPE, "ENTITY_TYPE_DATABASE"];

/// The request's `structuredFilters`, `None` when nothing is set. `sources`
/// and `span_kind` are the raw `--source` / `--span-kind` values;
/// `entity_types` are full proto names, and each filter must apply to every
/// one of them, since the API ignores or rejects it for the others.
fn build_structured_filters(
    population: &PopulationFilterArgs,
    sources: &[String],
    span_kind: Option<&str>,
    entity_types: &[String],
) -> Result<Option<Value>> {
    let mut filters = serde_json::Map::new();
    if let Some(span_kind) = span_kind {
        if !entity_types
            .iter()
            .all(|t| SPAN_KIND_ENTITY_TYPES.contains(&t.as_str()))
        {
            bail!("--span-kind applies to service, operation and transaction only");
        }
        filters.insert(
            "spanKindCategory".to_string(),
            json!(normalize_proto_enum(
                span_kind,
                SPAN_KIND_CATEGORY_PREFIX,
                VALID_SPAN_KIND_CATEGORIES,
                "--span-kind",
            )?),
        );
    }
    let mut service = serde_json::Map::new();
    if !population.languages.is_empty() {
        service.insert(
            "languages".to_string(),
            json!(trim_non_empty_values(&population.languages, "--language")?),
        );
    }
    if !population.health_statuses.is_empty() {
        service.insert(
            "healthStatuses".to_string(),
            json!(normalize_insight_enums(
                &population.health_statuses,
                EVALUATION_STATUS_PREFIX,
                VALID_HEALTH_STATUSES,
                "--health",
            )?),
        );
    }
    if !sources.is_empty() {
        service.insert(
            "sources".to_string(),
            json!(normalize_insight_enums(
                sources,
                SERVICE_SOURCE_PREFIX,
                VALID_SERVICE_SOURCES,
                "--source",
            )?),
        );
    }
    if !service.is_empty() {
        if !entity_types.iter().all(|t| t == SERVICE_ENTITY_TYPE) {
            let flag = [
                ("languages", "--language"),
                ("healthStatuses", "--health"),
                ("sources", "--source"),
            ]
            .into_iter()
            .find(|(field, _)| service.contains_key(*field))
            .map_or("--language", |(_, flag)| flag);
            bail!("{flag} filters services only, not the other entity types");
        }
        filters.insert("service".to_string(), Value::Object(service));
    }
    if !population.owners.is_empty() {
        if !entity_types
            .iter()
            .all(|t| OWNED_ENTITY_TYPES.contains(&t.as_str()))
        {
            bail!("--owner filters services and databases only, not the other entity types");
        }
        filters.insert(
            "metadata".to_string(),
            json!({ "owners": trim_non_empty_values(&population.owners, "--owner")? }),
        );
    }
    Ok((!filters.is_empty()).then_some(Value::Object(filters)))
}

/// `cx service-catalog data <entity-type>` - column data across every entity of one type.
#[allow(clippy::too_many_arguments)]
pub async fn run_data(
    targets: &[Arc<ExecutionTarget>],
    entity_type: &str,
    start: &str,
    end: &str,
    columns: &[String],
    group_by: &[String],
    filters: &[String],
    population: &PopulationFilterArgs,
    sources: &[String],
    span_kind: Option<&str>,
    aggregation: &str,
    controls: &DataControls<'_>,
    output: OutputFormat,
) -> Result<()> {
    let normalized_entity_type = normalize_entity_type(entity_type)?;
    let (start_epoch, end_epoch) = parse_time_range(start, end)?;
    let validated_columns = validate_columns(columns)?;
    let validated_group_by = validate_group_by(group_by)?;
    reject_dimension_group_by(&validated_group_by, &normalized_entity_type)?;
    let validated_filters = parse_filters(filters)?;
    let structured_filters = build_structured_filters(
        population,
        sources,
        span_kind,
        std::slice::from_ref(&normalized_entity_type),
    )?;
    let aggregation_enum = parse_aggregation(aggregation)?;
    validate_table_controls_scope(aggregation_enum, controls, structured_filters.as_ref())?;
    let name_search = validate_name_search(&normalized_entity_type, controls.name_search)?;
    let sort_order_enum = controls.sort_order.map(parse_sort_order).transpose()?;

    eprintln!(
        "{}",
        format!("Fetching entities data for '{entity_type}'...").dimmed()
    );

    let include_profile = targets.len() > 1;
    let structured_filters = structured_filters.as_ref();

    let per_profile = fan_out(targets, |target| {
        let normalized_entity_type = normalized_entity_type.clone();
        let validated_columns = validated_columns.clone();
        let validated_group_by = validated_group_by.clone();
        let validated_filters = clone_filters(&validated_filters);
        async move {
            let api = ServiceCatalogApi::new(&target.client);
            ensure_named_dimensions_carried(
                &api,
                &[faceted_entity_type(&normalized_entity_type)],
                &validated_filters,
                &validated_group_by,
                start_epoch,
                end_epoch,
            )
            .await?;
            let params = DataParams {
                start: start_epoch,
                end: end_epoch,
                columns: &validated_columns,
                group_by: &validated_group_by,
                filters: &validated_filters,
                structured_filters,
                data_aggregation_type: aggregation_enum,
                page_size: controls.page_size,
                page_index: controls.page_index,
                sort_column: controls.sort_column,
                sort_order: sort_order_enum,
                name_search,
            };
            Ok(api.entities_data(&normalized_entity_type, &params).await?)
        }
    })
    .await;

    let results = report_errors_and_collect_successes(per_profile)?;
    let page = controls
        .page_size
        .map(|size| (i64::from(controls.page_index.unwrap_or(0)), i64::from(size)));
    render_entities_data_results(results, include_profile, output, page)
}

/// `cx service-catalog entity-data <entity-type> <entity-id>` - column data for one entity.
#[allow(clippy::too_many_arguments)]
pub async fn run_entity_data(
    targets: &[Arc<ExecutionTarget>],
    entity_type: &str,
    entity_id: &str,
    start: &str,
    end: &str,
    columns: &[String],
    group_by: &[String],
    filters: &[String],
    span_kind: Option<&str>,
    aggregation: &str,
    output: OutputFormat,
) -> Result<()> {
    let normalized_entity_type = normalize_entity_type(entity_type)?;
    let entity_id = require_non_empty(entity_id, "entity id")?.to_string();
    let (start_epoch, end_epoch) = parse_time_range(start, end)?;
    let validated_columns = validate_columns(columns)?;
    let validated_group_by = validate_group_by(group_by)?;
    reject_dimension_group_by(&validated_group_by, &normalized_entity_type)?;
    let validated_filters = parse_filters(filters)?;
    let structured_filters = build_structured_filters(
        &PopulationFilterArgs::default(),
        &[],
        span_kind,
        std::slice::from_ref(&normalized_entity_type),
    )?;
    let aggregation_enum = parse_aggregation(aggregation)?;

    eprintln!(
        "{}",
        format!("Fetching entity data for '{entity_id}' ({entity_type})...").dimmed()
    );

    let include_profile = targets.len() > 1;
    let structured_filters = structured_filters.as_ref();

    let per_profile = fan_out(targets, |target| {
        let normalized_entity_type = normalized_entity_type.clone();
        let entity_id = entity_id.clone();
        let validated_columns = validated_columns.clone();
        let validated_group_by = validated_group_by.clone();
        let validated_filters = clone_filters(&validated_filters);
        async move {
            let api = ServiceCatalogApi::new(&target.client);
            ensure_named_dimensions_carried(
                &api,
                &[faceted_entity_type(&normalized_entity_type)],
                &validated_filters,
                &validated_group_by,
                start_epoch,
                end_epoch,
            )
            .await?;
            let params = DataParams {
                start: start_epoch,
                end: end_epoch,
                columns: &validated_columns,
                group_by: &validated_group_by,
                filters: &validated_filters,
                structured_filters,
                data_aggregation_type: aggregation_enum,
                page_size: None,
                page_index: None,
                sort_column: None,
                sort_order: None,
                name_search: None,
            };
            Ok(api
                .entity_data(&normalized_entity_type, &entity_id, &params)
                .await?)
        }
    })
    .await;

    let results = report_errors_and_collect_successes(per_profile)?;
    render_entities_data_results(results, include_profile, output, None)
}

/// Raw `--type` / `--category` / `--exclude-type` / `--exclude-category` /
/// `--archived` values.
pub struct InsightSelectionInput<'a> {
    pub types: &'a [String],
    pub categories: &'a [String],
    pub excluded_types: &'a [String],
    pub excluded_categories: &'a [String],
    pub archived: Option<&'a str>,
}

/// `cx service-catalog insights <entity-type>...` - insights over every entity of the given types.
#[allow(clippy::too_many_arguments)]
pub async fn run_insights(
    targets: &[Arc<ExecutionTarget>],
    entity_types: &[String],
    filters: &[String],
    population: &PopulationFilterArgs,
    selection: &InsightSelectionInput<'_>,
    breakdowns: &[String],
    top_values_per_breakdown: Option<i32>,
    breakdown_sort: Option<&str>,
    output: OutputFormat,
) -> Result<()> {
    if entity_types.is_empty() {
        bail!("at least one entity type is required");
    }
    let normalized_entity_types = entity_types
        .iter()
        .map(|entity_type| normalize_entity_type(entity_type))
        .collect::<Result<Vec<_>>>()?;
    let validated_filters = parse_filters(filters)?;
    reject_dimension_filters(&validated_filters)?;
    reject_insight_filters_of_other_types(&validated_filters, &normalized_entity_types)?;
    let structured_filters =
        build_structured_filters(population, &[], None, &normalized_entity_types)?;
    let normalized_selection = normalize_insight_selection(selection)?;
    let normalized_breakdowns = normalize_breakdowns(breakdowns)?;
    let breakdown_sort_enum = breakdown_sort.map(parse_breakdown_sort).transpose()?;

    eprintln!("{}", "Fetching insights...".dimmed());

    let params = EntitiesInsightsParams {
        entity_types: &normalized_entity_types,
        filters: &validated_filters,
        structured_filters: structured_filters.as_ref(),
        selection: &normalized_selection,
        breakdowns: &normalized_breakdowns,
        top_values_per_breakdown,
        breakdown_sort: breakdown_sort_enum.as_deref(),
    };
    let per_profile = fan_out(targets, |target| {
        let params = &params;
        async move {
            let api = ServiceCatalogApi::new(&target.client);
            Ok(api.entities_insights(params).await?)
        }
    })
    .await;

    let results = report_errors_and_collect_successes(per_profile)?;
    render_insight_results(results, targets.len() > 1, output, print_entities_insights)
}

/// `cx service-catalog entity-insights <entity-type> <entity-id>` - insights of one entity.
#[allow(clippy::too_many_arguments)]
pub async fn run_entity_insights(
    targets: &[Arc<ExecutionTarget>],
    entity_type: &str,
    entity_id: &str,
    system: Option<&str>,
    environments: &[String],
    selection: &InsightSelectionInput<'_>,
    top_values_per_breakdown: Option<i32>,
    breakdown_sort: Option<&str>,
    output: OutputFormat,
) -> Result<()> {
    let normalized_entity_type = normalize_entity_type(entity_type)?;
    let entity_id = require_non_empty(entity_id, "entity id")?;
    let system = system
        .map(|s| require_non_empty(s, "--system"))
        .transpose()?;
    let validated_environments = trim_non_empty_values(environments, "--environment")?;
    let normalized_selection = normalize_insight_selection(selection)?;
    let breakdown_sort_enum = breakdown_sort.map(parse_breakdown_sort).transpose()?;

    eprintln!(
        "{}",
        format!("Fetching insights for '{entity_id}' ({entity_type})...").dimmed()
    );

    let params = EntityInsightsParams {
        entity: EntityRef {
            entity_type: &normalized_entity_type,
            name: entity_id,
            system,
        },
        environments: &validated_environments,
        selection: &normalized_selection,
        top_values_per_breakdown,
        breakdown_sort: breakdown_sort_enum.as_deref(),
    };
    let per_profile = fan_out(targets, |target| {
        let params = &params;
        async move {
            let api = ServiceCatalogApi::new(&target.client);
            Ok(api.entity_insights(params).await?)
        }
    })
    .await;

    let results = report_errors_and_collect_successes(per_profile)?;
    render_insight_results(results, targets.len() > 1, output, print_entity_insights)
}

/// `cx service-catalog insight-drilldown <insight-type> <entity-type>` - the entities behind one insight.
#[allow(clippy::too_many_arguments)]
pub async fn run_insight_drilldown(
    targets: &[Arc<ExecutionTarget>],
    insight_type: &str,
    entity_type: &str,
    filters: &[String],
    population: &PopulationFilterArgs,
    scope: Option<&str>,
    environment_match: Option<&str>,
    breakdowns: &[String],
    top_values_per_breakdown: i32,
    breakdown_sort: Option<&str>,
    sort: Option<&str>,
    sort_order: Option<&str>,
    page_index: Option<i32>,
    page_size: i32,
    name_search: Option<&str>,
    output: OutputFormat,
) -> Result<()> {
    let normalized_insight_type = normalize_insight_type(insight_type)?;
    let normalized_entity_type = normalize_entity_type(entity_type)?;
    let validated_filters = parse_filters(filters)?;
    reject_dimension_filters(&validated_filters)?;
    reject_insight_filters_of_other_types(
        &validated_filters,
        std::slice::from_ref(&normalized_entity_type),
    )?;
    let structured_filters = build_structured_filters(
        population,
        &[],
        None,
        std::slice::from_ref(&normalized_entity_type),
    )?;
    let normalized_breakdowns = normalize_breakdowns(breakdowns)?;
    let breakdown_sort_enum = breakdown_sort.map(parse_breakdown_sort).transpose()?;
    let parsed_scope = scope
        .map(|raw| parse_scope(raw, ENTITIES_DRILLDOWN_SCOPES))
        .transpose()?;
    let environment_match_enum = environment_match
        .map(|value| {
            normalize_proto_enum(
                value,
                ENVIRONMENT_MATCH_PREFIX,
                VALID_ENVIRONMENT_MATCHES,
                "--environment-match",
            )
        })
        .transpose()?;
    let sort_enum = sort
        .map(|value| {
            normalize_proto_enum(
                value,
                INSIGHT_DRILLDOWN_SORT_PREFIX,
                VALID_INSIGHT_DRILLDOWN_SORTS,
                "--sort",
            )
        })
        .transpose()?;
    let sort_order_enum = sort_order.map(parse_sort_order).transpose()?;

    eprintln!(
        "{}",
        format!("Fetching {entity_type} entities behind insight '{insight_type}'...").dimmed()
    );

    let params = EntitiesInsightDrilldownParams {
        insight_type: &normalized_insight_type,
        entity_type: &normalized_entity_type,
        filters: &validated_filters,
        structured_filters: structured_filters.as_ref(),
        scope: parsed_scope.as_ref(),
        environment_match: environment_match_enum.as_deref(),
        breakdowns: &normalized_breakdowns,
        breakdown_sort: breakdown_sort_enum.as_deref(),
        sort: sort_enum.as_deref(),
        sort_order: sort_order_enum,
        page_index,
        page_size,
        name_search,
    };
    let per_profile = fan_out(targets, |target| {
        let params = &params;
        async move {
            let api = ServiceCatalogApi::new(&target.client);
            Ok(api.entities_insight_drilldown(params).await?)
        }
    })
    .await;

    let mut results = report_errors_and_collect_successes(per_profile)?;
    for (_, response) in &mut results {
        keep_top_breakdown_values(response, top_values_per_breakdown);
    }
    let short_entity_type = short_enum_name(&normalized_entity_type, ENTITY_TYPE_PREFIX);
    render_insight_results(results, targets.len() > 1, output, |response| {
        print_entities_insight_drilldown(
            response,
            &short_entity_type,
            i64::from(page_index.unwrap_or(0)),
            i64::from(page_size),
        )
    })
}

/// `cx service-catalog entity-insight-drilldown <insight-type> <entity-type> <entity-id>` -
/// one entity's values of a dimension (environments by default) under one insight.
#[allow(clippy::too_many_arguments)]
pub async fn run_entity_insight_drilldown(
    targets: &[Arc<ExecutionTarget>],
    insight_type: &str,
    entity_type: &str,
    entity_id: &str,
    system: Option<&str>,
    dimension: &str,
    environments: &[String],
    scope: Option<&str>,
    output: OutputFormat,
) -> Result<()> {
    let normalized_insight_type = normalize_insight_type(insight_type)?;
    let normalized_entity_type = normalize_entity_type(entity_type)?;
    let entity_id = require_non_empty(entity_id, "entity id")?;
    let system = system
        .map(|s| require_non_empty(s, "--system"))
        .transpose()?;
    let normalized_dimension = normalize_proto_enum(
        dimension,
        INSIGHT_DIMENSION_PREFIX,
        VALID_INSIGHT_DIMENSIONS,
        "--dimension",
    )?;
    let validated_environments = trim_non_empty_values(environments, "--environment")?;
    let parsed_scope = scope
        .map(|raw| parse_scope(raw, ENTITY_DRILLDOWN_SCOPES))
        .transpose()?;

    eprintln!(
        "{}",
        format!("Fetching insight '{insight_type}' for '{entity_id}' ({entity_type})...").dimmed()
    );

    let params = EntityInsightDrilldownParams {
        insight_type: &normalized_insight_type,
        entity: EntityRef {
            entity_type: &normalized_entity_type,
            name: entity_id,
            system,
        },
        dimension: &normalized_dimension,
        environments: &validated_environments,
        scope: parsed_scope.as_ref(),
    };
    let per_profile = fan_out(targets, |target| {
        let params = &params;
        async move {
            let api = ServiceCatalogApi::new(&target.client);
            Ok(api.entity_insight_drilldown(params).await?)
        }
    })
    .await;

    let results = report_errors_and_collect_successes(per_profile)?;
    render_insight_results(
        results,
        targets.len() > 1,
        output,
        print_entity_insight_drilldown,
    )
}

/// `cx service-catalog facets <entity-type>...` - how many entities carry each
/// value of a facet, cross-filtered by every other filter.
#[allow(clippy::too_many_arguments)]
pub async fn run_facets(
    targets: &[Arc<ExecutionTarget>],
    entity_types: &[String],
    facets: &[String],
    filters: &[String],
    population: &PopulationFilterArgs,
    start: &str,
    end: &str,
    search: Option<&str>,
    top_values: Option<i32>,
    output: OutputFormat,
) -> Result<()> {
    if entity_types.is_empty() {
        bail!("at least one entity type is required");
    }
    let normalized_entity_types = entity_types
        .iter()
        .map(|entity_type| {
            normalize_proto_enum(
                entity_type,
                ENTITY_TYPE_PREFIX,
                FACETED_ENTITY_TYPES,
                "entity type for facets",
            )
        })
        .collect::<Result<Vec<_>>>()?;
    let mut normalized_facets = normalize_facets(facets)?;
    if normalized_facets.is_empty() {
        normalized_facets = default_facets(&normalized_entity_types);
    }
    reject_facets_not_offered(&normalized_facets, &normalized_entity_types)?;
    let names_dimension_facet = normalized_facets
        .iter()
        .any(|facet| DIMENSION_FACETS.contains(&facet.as_str()));
    if (search.is_some() || top_values.is_some()) && !names_dimension_facet {
        bail!(
            "--search and --top-values apply to the dimension facets; name one with \
             --facet environment-type, namespace, cluster or tenant"
        );
    }
    let validated_filters = parse_filters(filters)?;
    let structured_filters =
        build_structured_filters(population, &[], None, &normalized_entity_types)?;
    let (start_epoch, end_epoch) = parse_time_range(start, end)?;

    eprintln!("{}", "Fetching facets...".dimmed());

    let params = EntityFacetsParams {
        entity_types: &normalized_entity_types,
        filters: &validated_filters,
        structured_filters: structured_filters.as_ref(),
        facets: &normalized_facets,
        start: start_epoch,
        end: end_epoch,
        values_search: search,
        values_limit: top_values,
    };
    let per_profile = fan_out(targets, |target| {
        let params = &params;
        async move {
            let api = ServiceCatalogApi::new(&target.client);
            ensure_named_dimensions_carried(
                &api,
                params.entity_types,
                params.filters,
                &[],
                params.start,
                params.end,
            )
            .await?;
            let mut response = api.entity_facets(params).await?;
            cap_facet_values(&mut response);
            Ok(response)
        }
    })
    .await;

    let results = report_errors_and_collect_successes(per_profile)?;
    for (profile, response) in &results {
        for line in facets_not_returned(response, &normalized_facets) {
            let line = if targets.len() > 1 {
                format!("[{profile}] {line}")
            } else {
                line
            };
            eprintln!("{}", line.yellow());
        }
    }
    render_insight_results(results, targets.len() > 1, output, |response| {
        print_entity_facets(response, &normalized_facets)
    })
}

/// `--type` values as full proto names, checked before the archive prompt so a
/// typo fails without asking to confirm a company-wide write.
pub fn normalize_insight_types(types: &[String]) -> Result<Vec<String>> {
    normalize_insight_enums(types, INSIGHT_TYPE_PREFIX, VALID_INSIGHT_TYPES, "--type")
}

/// `cx service-catalog insight-types archive|unarchive --type <T>...` - archive
/// or unarchive insight types (full proto names, from `normalize_insight_types`)
/// for the whole company.
pub async fn run_archive_insight_types(
    targets: &[Arc<ExecutionTarget>],
    normalized_types: &[String],
    archive: bool,
    output: OutputFormat,
) -> Result<()> {
    let action = if archive { "Archiving" } else { "Unarchiving" };
    eprintln!("{}", format!("{action} insight types...").dimmed());

    let per_profile = fan_out(targets, |target| async move {
        let api = ServiceCatalogApi::new(&target.client);
        Ok(api.archive_insight_types(normalized_types, archive).await?)
    })
    .await;

    let results = report_errors_and_collect_successes(per_profile)?;
    render_insight_results(results, targets.len() > 1, output, |response| {
        let archived = archived_type_names(response);
        let listed = if archived.is_empty() {
            "none".to_string()
        } else {
            archived.join(", ")
        };
        println!("Archived insight types: {listed}");
    })
}

// ── Entity type / aggregation / sort-order enum mapping ─────────────────────────

const DATA_AGGREGATION_TABLE: &str = "DATA_AGGREGATION_TYPE_TABLE";
const DATA_AGGREGATION_TIMESERIES: &str = "DATA_AGGREGATION_TYPE_TIMESERIES";
const SORT_ORDER_ASC: &str = "SORT_ORDER_ASCENDING";
const SORT_ORDER_DESC: &str = "SORT_ORDER_DESCENDING";

fn parse_aggregation(aggregation: &str) -> Result<&'static str> {
    match aggregation.trim().to_lowercase().as_str() {
        "table" => Ok(DATA_AGGREGATION_TABLE),
        "timeseries" => Ok(DATA_AGGREGATION_TIMESERIES),
        other => bail!("unknown --aggregation '{other}'; allowed: table, timeseries"),
    }
}

fn parse_sort_order(sort_order: &str) -> Result<&'static str> {
    match sort_order.trim().to_lowercase().as_str() {
        "asc" => Ok(SORT_ORDER_ASC),
        "desc" => Ok(SORT_ORDER_DESC),
        other => bail!("unknown --sort-order '{other}'; allowed: asc, desc"),
    }
}

const SERVICE_SOURCE_SPANS: &str = "SERVICE_SOURCE_SPANS";

/// The ranked-page flags are TABLE-only. The API rejects them for TIMESERIES in
/// terms of its own fields, so the CLI names the flags instead, before any request.
/// `--page-index` needs `--page-size` (clap), so checking the size covers it.
/// The owner, language, health and non-spans source filters are TABLE-only
/// too (the backend rejects them for TIMESERIES).
fn validate_table_controls_scope(
    aggregation: &str,
    controls: &DataControls<'_>,
    structured_filters: Option<&Value>,
) -> Result<()> {
    if aggregation != DATA_AGGREGATION_TIMESERIES {
        return Ok(());
    }
    if controls.page_size.is_some()
        || controls.sort_column.is_some()
        || controls.sort_order.is_some()
    {
        bail!(
            "--page-size, --page-index, --sort-column, and --sort-order only apply to \
             --aggregation table"
        );
    }
    let filter = |pointer: &str| structured_filters.and_then(|filters| filters.pointer(pointer));
    let non_spans_source = filter("/service/sources")
        .and_then(Value::as_array)
        .is_some_and(|sources| !sources.contains(&json!(SERVICE_SOURCE_SPANS)));
    if filter("/metadata").is_some()
        || filter("/service/languages").is_some()
        || filter("/service/healthStatuses").is_some()
        || non_spans_source
    {
        bail!(
            "--owner, --language, --health and a --source without spans only apply to \
             --aggregation table"
        );
    }
    Ok(())
}

/// The entity types with a searchable name label in the API.
const NAME_SEARCH_ENTITY_TYPES: &[&str] = &["ENTITY_TYPE_OPERATION", "ENTITY_TYPE_TRANSACTION"];
/// The API's bounds on the trimmed `entityNameContains`.
const NAME_SEARCH_LENGTH: std::ops::RangeInclusive<usize> = 2..=256;

/// `--name-search`, trimmed, checked the way the API checks `entityNameContains`
/// so an error names the flag rather than the API field.
fn validate_name_search<'s>(
    entity_type: &str,
    name_search: Option<&'s str>,
) -> Result<Option<&'s str>> {
    let Some(text) = name_search.map(str::trim) else {
        return Ok(None);
    };
    if !NAME_SEARCH_ENTITY_TYPES.contains(&entity_type) {
        bail!("--name-search applies to operation and transaction only");
    }
    if !NAME_SEARCH_LENGTH.contains(&text.chars().count()) {
        bail!(
            "--name-search must be {}-{} characters",
            NAME_SEARCH_LENGTH.start(),
            NAME_SEARCH_LENGTH.end()
        );
    }
    Ok(Some(text))
}

// ── Validation helpers ────────────────────────────────────────────────────────

fn require_non_empty<'v>(value: &'v str, field_name: &str) -> Result<&'v str> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        bail!("{field_name} must not be empty");
    }
    Ok(trimmed)
}

/// Also fails on a window that has not started (`--start now` or later), for
/// which the API returns no rows rather than an error.
fn parse_time_range(start: &str, end: &str) -> Result<(i64, i64)> {
    let now = chrono::Utc::now().timestamp();
    let start_epoch = crate::time::parse_timestamp_epoch_seconds(start)?;
    let end_epoch = crate::time::parse_timestamp_epoch_seconds(end)?;
    if end_epoch <= start_epoch {
        bail!("--end ({end}) must be strictly after --start ({start})");
    }
    if start_epoch >= now {
        bail!("--start ({start}) must be before now: a window that has not started has no data");
    }
    Ok((start_epoch, end_epoch))
}

/// Discover valid column ids with `cx service-catalog schema <entity-type>` first -
/// the API rejects unknown ones anyway, so this only catches the empty case client-side.
fn validate_columns(columns: &[String]) -> Result<Vec<String>> {
    if columns.is_empty() {
        bail!(
            "--column is required and must be non-empty; run \
             `cx service-catalog schema <entity-type>` first to discover valid column ids"
        );
    }
    let trimmed: Vec<String> = columns.iter().map(|c| c.trim().to_string()).collect();
    if trimmed.iter().any(|c| c.is_empty()) {
        bail!("--column values must not be empty");
    }
    Ok(trimmed)
}

fn validate_group_by(group_by: &[String]) -> Result<Vec<String>> {
    trim_non_empty_values(group_by, "--group-by")
}

fn trim_non_empty_values(values: &[String], flag: &str) -> Result<Vec<String>> {
    let trimmed: Vec<String> = values.iter().map(|v| v.trim().to_string()).collect();
    if trimmed.iter().any(|v| v.is_empty()) {
        bail!("{flag} values must not be empty");
    }
    Ok(trimmed)
}

/// Parses repeatable `--filter label=value1,value2` flags into `ApmFilter` inputs.
///
/// Each `label` may be given at most once; combine multiple values for the same
/// label with commas rather than repeating `--filter` - repeating a label cannot
/// mean "either value" once combined with other filters (they all AND together).
fn parse_filters(filters: &[String]) -> Result<Vec<ApmFilterInput>> {
    let mut parsed: Vec<ApmFilterInput> = Vec::new();

    for raw in filters {
        let Some((label_name, values)) = raw.split_once('=') else {
            bail!("invalid --filter '{raw}': expected label=value1,value2,...");
        };
        let label_name = label_name.trim();
        if label_name.is_empty() {
            bail!("invalid --filter '{raw}': label name must not be empty");
        }
        let label_values: Vec<String> = values
            .split(',')
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(String::from)
            .collect();
        if label_values.is_empty() {
            bail!("invalid --filter '{raw}': must have at least one non-empty value");
        }
        if parsed.iter().any(|f| f.label_name == label_name) {
            bail!(
                "--filter label '{label_name}' given more than once; combine values with \
                 commas instead (--filter {label_name}=a,b) - filters AND together, so \
                 repeating a label cannot mean \"either value\""
            );
        }
        parsed.push(ApmFilterInput {
            label_name: label_name.to_string(),
            label_values,
        });
    }

    Ok(parsed)
}

fn clone_filters(filters: &[ApmFilterInput]) -> Vec<ApmFilterInput> {
    filters
        .iter()
        .map(|f| ApmFilterInput {
            label_name: f.label_name.clone(),
            label_values: f.label_values.clone(),
        })
        .collect()
}

// ── EntitiesDataResult flattening ────────────────────────────────────────────────
//
// `ColumnValue` is a protobuf `oneof` with a dozen possible shapes, so JSON keeps
// whichever single field was set. These mirror the shared Python implementation in
// cx-olly's `libs/common/src/common/tools/service_catalog_tools.py`, which the MCP
// server and Olly both use for the same v2 API - malformed/empty responses are
// treated as errors rather than silently producing an empty or partial result.

/// A `ColumnValue` object: exactly one value field, plus an optional `warning`.
fn flatten_column_value(column_value: &Value) -> Result<Value> {
    let obj = column_value
        .as_object()
        .ok_or_else(|| anyhow!("malformed service-catalog column value: expected an object"))?;
    let value_keys: Vec<&String> = obj.keys().filter(|k| k.as_str() != "warning").collect();
    if value_keys.len() != 1 {
        bail!(
            "malformed service-catalog column value: expected exactly one value field, got {:?}",
            value_keys
        );
    }
    let inner = obj[value_keys[0].as_str()].clone();
    match obj.get("warning") {
        Some(warning) if !warning.is_null() => Ok(json!({ "value": inner, "warning": warning })),
        _ => Ok(inner),
    }
}

/// A `ColumnResult`: either `{"value": ColumnValue}` or `{"error": ColumnError}`.
fn flatten_column_result(column_result: &Value) -> Result<Value> {
    let obj = column_result
        .as_object()
        .ok_or_else(|| anyhow!("malformed service-catalog column result: expected an object"))?;
    let has_value = obj.contains_key("value");
    let has_error = obj.contains_key("error");
    if has_value == has_error {
        bail!(
            "malformed service-catalog column result: expected exactly one of 'value' or 'error'"
        );
    }
    if has_value {
        return flatten_column_value(&obj["value"]);
    }
    let error = &obj["error"];
    let message = error
        .get("message")
        .and_then(|v| v.as_str())
        .or_else(|| error.get("code").and_then(|v| v.as_str()))
        .unwrap_or("unknown error");
    Ok(json!({ "error": message }))
}

fn flatten_table_row(row: &TableRow) -> Result<Value> {
    let mut flat = serde_json::Map::new();
    for (key, value) in &row.identity {
        flat.insert(key.clone(), json!(value));
    }
    for (column_id, column_result) in &row.values {
        flat.insert(column_id.clone(), flatten_column_result(column_result)?);
    }
    Ok(Value::Object(flat))
}

/// Flattens one profile's `EntitiesDataResult` into `{rows, columns}` (table) or
/// `{series, columns, total_series_count}` (timeseries). An empty/unrecognized
/// response (neither `table` nor `timeseries` set) is an error, not a silent `[]`.
fn format_entities_data_response(result: EntitiesDataResult) -> Result<Value> {
    if let Some(table) = result.table {
        let rows: Result<Vec<Value>> = table.rows.iter().map(flatten_table_row).collect();
        return Ok(json!({
            "rows": rows?,
            "columns": table.columns.iter().map(column_metadata_to_json).collect::<Vec<_>>(),
            "total_row_count": table.total_row_count,
        }));
    }
    if let Some(timeseries) = result.timeseries {
        return Ok(json!({
            "series": timeseries.series,
            "columns": timeseries.columns.iter().map(column_metadata_to_json).collect::<Vec<_>>(),
            "total_series_count": timeseries.total_series_count,
        }));
    }
    bail!(
        "service-catalog returned an empty or unrecognized response \
         (neither table nor timeseries data)"
    );
}

/// Merges and renders `data`/`entity-data` results across profiles.
///
/// Table responses merge rows (tagging each with `profile` when multi-profile,
/// same convention as `resource_to_json`); timeseries responses merge series.
/// Columns are taken from the first successful profile - callers request the
/// same `--column` set per profile, so they are expected to match.
///
/// Formatting (not just the HTTP call) can fail per profile - a malformed
/// `ColumnResult` in just one profile's payload must not discard another
/// profile's perfectly good rows, so formatting failures are routed through
/// the same `report_errors_and_collect_successes` semantics as the HTTP
/// fan-out: total failure bails, partial failure prints the bad profile and
/// renders the survivors.
///
/// `page` is the requested `(page_index, page_size)`, used to print where the
/// rows sit within `total_row_count`.
fn render_entities_data_results(
    results: Vec<(String, EntitiesDataResult)>,
    include_profile: bool,
    output: OutputFormat,
    page: Option<(i64, i64)>,
) -> Result<()> {
    let per_profile_formatted: Vec<(String, Result<Value>)> = results
        .into_iter()
        .map(|(profile, result)| (profile, format_entities_data_response(result)))
        .collect();
    let formatted = report_errors_and_collect_successes(per_profile_formatted)?;

    let is_timeseries = formatted
        .first()
        .map(|(_, v)| v.get("series").is_some())
        .unwrap_or(false);

    let columns = formatted
        .first()
        .and_then(|(_, v)| v.get("columns"))
        .cloned()
        .unwrap_or_else(|| json!([]));

    if is_timeseries {
        let mut series: Vec<Value> = Vec::new();
        let mut total_series_count: i64 = 0;
        for (profile, val) in &formatted {
            for item in val
                .get("series")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default()
            {
                series.push(tag_profile(item, include_profile, profile));
            }
            total_series_count += val
                .get("total_series_count")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
        }
        let envelope = json!({
            "series": series,
            "columns": columns,
            "total_series_count": total_series_count,
        });
        return render_data_envelope(output, &envelope, include_profile, None);
    }

    let envelope = table_envelope(&formatted, columns, include_profile);
    render_data_envelope(output, &envelope, include_profile, page)
}

/// Every profile's rows under one `columns`. Merged profiles have no single
/// ranking, so only a single profile's `total_row_count` is kept.
fn table_envelope(formatted: &[(String, Value)], columns: Value, include_profile: bool) -> Value {
    let mut rows: Vec<Value> = Vec::new();
    for (profile, val) in formatted {
        for item in val
            .get("rows")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
        {
            rows.push(tag_profile(item, include_profile, profile));
        }
    }
    let mut envelope = json!({ "rows": rows, "columns": columns });
    let total_row_count = formatted
        .first()
        .and_then(|(_, val)| val["total_row_count"].as_i64())
        .filter(|_| !include_profile);
    if let Some(total_row_count) = total_row_count {
        envelope["total_row_count"] = json!(total_row_count);
    }
    envelope
}

fn render_data_envelope(
    output: OutputFormat,
    envelope: &Value,
    include_profile: bool,
    page: Option<(i64, i64)>,
) -> Result<()> {
    match output {
        OutputFormat::Json => render::render_json_auto(std::slice::from_ref(envelope)),
        OutputFormat::Toon => {
            let encoded =
                toon_encode(envelope).map_err(|e| anyhow!("TOON encoding failed: {e}"))?;
            println!("{encoded}");
            Ok(())
        }
        OutputFormat::Text => {
            if let Some(series) = envelope.get("series").and_then(|v| v.as_array()) {
                if series.is_empty() {
                    render::print_no_results("No timeseries data found.");
                    return Ok(());
                }
                // Timeseries datapoints are nested and variable-shaped - printed as
                // JSON per series rather than forced into a flat table, same as the
                // dataprime pipeline's aggregate-query fallback.
                for item in series {
                    println!("{}", serde_json::to_string_pretty(item)?);
                }
                return Ok(());
            }

            let rows = envelope
                .get("rows")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let footer = data_page_footer(
                page,
                envelope["total_row_count"].as_i64(),
                rows.len() as i64,
            );
            if rows.is_empty() {
                render::print_no_results(footer.as_deref().unwrap_or("No data found."));
                return Ok(());
            }
            render_table_rows(&rows, include_profile);
            if let Some(footer) = footer {
                println!("{}", footer.dimmed());
            }
            Ok(())
        }
    }
}

/// The line under a ranked `data` page: its rows within `total_row_count`, or,
/// past the last page, the last `--page-index`. `None` when unpaged, when the
/// whole result is empty, or without a total (merged profiles).
fn data_page_footer(
    page: Option<(i64, i64)>,
    total_row_count: Option<i64>,
    shown: i64,
) -> Option<String> {
    let ((page_index, page_size), total) = page.zip(total_row_count)?;
    if shown > 0 {
        Some(format_page_range(
            page_index * page_size,
            shown,
            total,
            "rows",
        ))
    } else if total > 0 {
        Some(format_empty_page(page_index, page_size, total, "rows"))
    } else {
        None
    }
}

/// Renders flattened table rows with dynamically-discovered headers: the union
/// of every row's keys (identity fields plus requested columns), `profile`
/// pulled out to the front when multi-profile. Column sets can vary slightly
/// row-to-row (e.g. a column present for one entity but not another), so the
/// header is a union rather than just the first row's keys.
fn render_table_rows(rows: &[Value], include_profile: bool) {
    let mut headers: Vec<String> = Vec::new();
    for row in rows {
        if let Some(obj) = row.as_object() {
            for key in obj.keys() {
                if key != "profile" && !headers.contains(key) {
                    headers.push(key.clone());
                }
            }
        }
    }

    let table_rows: Vec<Vec<String>> = rows
        .iter()
        .map(|row| {
            let profile = row
                .get("profile")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let mut record = vec![profile];
            for key in &headers {
                record.push(display_json_or_dash(row.get(key)));
            }
            record
        })
        .collect();

    let header_refs: Vec<&str> = headers.iter().map(String::as_str).collect();
    render::render_table(&header_refs, table_rows, include_profile);
}

// ── Insights input parsing ───────────────────────────────────────────────────────

/// `--scope` kinds accepted by `insight-drilldown` and `entity-insight-drilldown`,
/// matching the `scope` oneof of each request.
const ENTITIES_DRILLDOWN_SCOPES: &[&str] = &["language", "request-kind"];
const ENTITY_DRILLDOWN_SCOPES: &[&str] =
    &["operation", "request-kind", "database", "external-services"];

fn normalize_insight_type(insight_type: &str) -> Result<String> {
    normalize_proto_enum(
        insight_type,
        INSIGHT_TYPE_PREFIX,
        VALID_INSIGHT_TYPES,
        "insight type",
    )
}

fn normalize_insight_enums(
    values: &[String],
    prefix: &str,
    valid: &[&str],
    flag: &str,
) -> Result<Vec<String>> {
    values
        .iter()
        .map(|value| normalize_proto_enum(value, prefix, valid, flag))
        .collect()
}

fn normalize_insight_selection(selection: &InsightSelectionInput<'_>) -> Result<InsightSelection> {
    let normalize_types = |values: &[String], flag: &str| {
        normalize_insight_enums(values, INSIGHT_TYPE_PREFIX, VALID_INSIGHT_TYPES, flag)
    };
    let normalize_categories = |values: &[String], flag: &str| {
        normalize_insight_enums(
            values,
            INSIGHT_CATEGORY_PREFIX,
            VALID_INSIGHT_CATEGORIES,
            flag,
        )
    };
    Ok(InsightSelection {
        types: normalize_types(selection.types, "--type")?,
        categories: normalize_categories(selection.categories, "--category")?,
        excluded_types: normalize_types(selection.excluded_types, "--exclude-type")?,
        excluded_categories: normalize_categories(
            selection.excluded_categories,
            "--exclude-category",
        )?,
        archive_filter: selection
            .archived
            .map(parse_archived)
            .transpose()?
            .flatten(),
    })
}

/// `--archived`: `exclude` (the default) sends no filter, which already leaves
/// archived types out.
fn parse_archived(archived: &str) -> Result<Option<&'static str>> {
    match archived.trim().to_lowercase().as_str() {
        "exclude" => Ok(None),
        "only" => Ok(Some(INSIGHT_ARCHIVE_FILTER_ARCHIVED_ONLY)),
        "include" => Ok(Some(INSIGHT_ARCHIVE_FILTER_ALL)),
        other => bail!("unknown --archived '{other}'; allowed: exclude, only, include"),
    }
}

fn normalize_breakdowns(breakdowns: &[String]) -> Result<Vec<String>> {
    normalize_insight_enums(
        breakdowns,
        INSIGHT_DIMENSION_PREFIX,
        VALID_INSIGHT_DIMENSIONS,
        "--breakdown",
    )
}

fn parse_breakdown_sort(breakdown_sort: &str) -> Result<String> {
    normalize_proto_enum(
        breakdown_sort,
        INSIGHT_BREAKDOWN_SORT_PREFIX,
        VALID_INSIGHT_BREAKDOWN_SORTS,
        "--breakdown-sort",
    )
}

/// Parses `--scope kind=value` into the request's `scope` oneof case. The text
/// output prints each insight's scope in this same syntax, so it can be pasted
/// back as a flag.
fn parse_scope(raw: &str, allowed: &[&str]) -> Result<InsightScope> {
    let (kind, value) = match raw.split_once('=') {
        Some((kind, value)) => (kind.trim(), Some(value.trim())),
        None => (raw.trim(), None),
    };
    if !allowed.contains(&kind) {
        bail!(
            "invalid --scope '{raw}': expected one of {}",
            allowed.join(", ")
        );
    }
    let required_value = || {
        value
            .filter(|v| !v.is_empty())
            .ok_or_else(|| anyhow!("invalid --scope '{raw}': expected {kind}=<value>"))
    };
    let scope = match kind {
        "language" => InsightScope {
            field: "language",
            value: json!({ "name": required_value()? }),
        },
        "operation" => InsightScope {
            field: "operation",
            value: json!({ "name": required_value()? }),
        },
        "request-kind" => InsightScope {
            field: "requestKind",
            value: json!({
                "kind": normalize_proto_enum(
                    required_value()?,
                    REQUEST_KIND_PREFIX,
                    VALID_REQUEST_KINDS,
                    "request kind",
                )?
            }),
        },
        "database" => {
            let (db_system, db_namespace) = required_value()?
                .split_once('/')
                .map(|(system, namespace)| (system.trim(), namespace.trim()))
                .filter(|(system, namespace)| !system.is_empty() && !namespace.is_empty())
                .ok_or_else(|| {
                    anyhow!("invalid --scope '{raw}': expected database=<db-system>/<db-namespace>")
                })?;
            InsightScope {
                field: "dependency",
                value: json!({ "database": { "dbSystem": db_system, "dbNamespace": db_namespace } }),
            }
        }
        "external-services" => {
            if value.is_some() {
                bail!("invalid --scope '{raw}': external-services takes no value");
            }
            InsightScope {
                field: "dependency",
                value: json!({ "externalServices": {} }),
            }
        }
        _ => unreachable!("kind was checked against the allowed scopes"),
    };
    Ok(scope)
}

/// `--facet` values as `FACET_ID_*` names, each once: the server rejects two
/// values queries for one facet.
fn normalize_facets(facets: &[String]) -> Result<Vec<String>> {
    let mut normalized: Vec<String> = Vec::new();
    for facet in facets {
        let facet_id = normalize_facet(facet)?;
        if !normalized.iter().any(|seen| seen == facet_id) {
            normalized.push(facet_id.to_string());
        }
    }
    Ok(normalized)
}

/// The facets asked for without `--facet`: those the types offer but the
/// dimension facets and related-service, which each add a metrics query.
fn default_facets(entity_types: &[String]) -> Vec<String> {
    VALID_FACETS
        .iter()
        .map(|(_, id, _)| *id)
        .filter(|id| !DIMENSION_FACETS.contains(id) && *id != RELATED_SERVICE_FACET)
        .filter(|id| {
            entity_types
                .iter()
                .any(|entity_type| offers_facet(entity_type, id))
        })
        .map(str::to_string)
        .collect()
}

const RELATED_SERVICE_FACET: &str = "FACET_ID_RELATED_SERVICE";
/// The API's cut of the related-service facet (`MAX_RELATED_SERVICE_VALUES`),
/// which it does not flag, so 50 values may or may not be all of them.
const RELATED_SERVICE_VALUES_LIMIT: usize = 50;

/// `--facet`: the CLI name (`owner`) or the facet's own name in short
/// (`metadata-owner`) or full (`FACET_ID_METADATA_OWNER`) form.
fn normalize_facet(facet: &str) -> Result<&'static str> {
    let wanted = facet.trim().to_lowercase().replace('_', "-");
    let wanted = wanted.strip_prefix("facet-id-").unwrap_or(&wanted);
    VALID_FACETS
        .iter()
        .find(|(name, id, _)| *name == wanted || short_enum_name(id, FACET_ID_PREFIX) == wanted)
        .map(|(_, id, _)| *id)
        .ok_or_else(|| {
            let supported: Vec<&str> = VALID_FACETS.iter().map(|(name, _, _)| *name).collect();
            anyhow!(
                "unknown --facet '{facet}'; supported: {}",
                supported.join(", ")
            )
        })
}

// ── Facets rendering ─────────────────────────────────────────────────────────────

/// One block per entity type, one line per facet, e.g.
/// `  environment: prod (12), staging (5); 2 unattributed`. A type that offers
/// none of the `requested` facets says so.
fn print_entity_facets(response: &Value, requested: &[String]) {
    let mut printed_any = false;
    for per_type in json_array(response, "perType") {
        let entity_type = json_str(per_type, "entityType");
        println!(
            "{}",
            short_enum_name(entity_type, ENTITY_TYPE_PREFIX).bold()
        );
        if !requested
            .iter()
            .any(|facet_id| offers_facet(entity_type, facet_id))
        {
            println!("  {}", "none of the named facets applies".dimmed());
        }
        for facet in json_array(per_type, "facets") {
            println!("  {}", format_facet(facet));
            printed_any = true;
        }
        let unavailable: Vec<String> = json_array(per_type, "unavailableFacets")
            .filter_map(Value::as_str)
            .map(facet_name)
            .collect();
        if !unavailable.is_empty() {
            println!(
                "{}",
                format!("  unavailable: {}", unavailable.join(", ")).yellow()
            );
            printed_any = true;
        }
    }
    if let Some(environments) = response.get("environmentAcrossTypes") {
        println!("{} {}", "across types".bold(), format_facet(environments));
        printed_any = true;
    }
    if !printed_any {
        render::print_no_results("No facet values found.");
    }
}

/// Values kept of a facet the server returns whole (owner, environment, ...),
/// the bound the dimension facets get from `--top-values`.
const MAX_FACET_VALUES: usize = 100;

/// Cuts each facet to its [`MAX_FACET_VALUES`] values with the most entities,
/// flagged as the server flags a dimension facet it cut. A related-service
/// list at the API's [`RELATED_SERVICE_VALUES_LIMIT`] is left unflagged: it may
/// be complete, and only its length says it may not be.
fn cap_facet_values(response: &mut Value) {
    let cap = |facet: &mut Value| {
        let Some(values) = facet.get_mut("values").and_then(Value::as_array_mut) else {
            return;
        };
        if values.len() > MAX_FACET_VALUES {
            values.sort_by_key(|value| std::cmp::Reverse(json_i64(value, "entityCount")));
            values.truncate(MAX_FACET_VALUES);
            facet["dimensionValuesPaging"] = json!({ "hasMoreValues": true });
        }
    };
    let per_types = response.get_mut("perType").and_then(Value::as_array_mut);
    for per_type in per_types.into_iter().flatten() {
        let facets = per_type.get_mut("facets").and_then(Value::as_array_mut);
        facets.into_iter().flatten().for_each(cap);
    }
    if let Some(environments) = response.get_mut("environmentAcrossTypes") {
        cap(environments);
    }
}

/// Fails on a `--facet` no requested type offers, which the server rejects in
/// terms of its `FACET_ID_*` names.
fn reject_facets_not_offered(facets: &[String], entity_types: &[String]) -> Result<()> {
    for (name, facet_id, offered_by) in VALID_FACETS {
        let named = facets.iter().any(|facet| facet == facet_id);
        if named && !entity_types.iter().any(|t| offers_facet(t, facet_id)) {
            let types: Vec<String> = offered_by
                .iter()
                .map(|t| short_enum_name(t, ENTITY_TYPE_PREFIX))
                .collect();
            bail!("--facet {name} applies to {} only", types.join(" and "));
        }
    }
    Ok(())
}

/// Whether `entity_type` offers `facet_id`: the server answers a facet only for
/// the requested types that offer it.
fn offers_facet(entity_type: &str, facet_id: &str) -> bool {
    VALID_FACETS
        .iter()
        .any(|(_, id, entity_types)| *id == facet_id && entity_types.contains(&entity_type))
}

/// The facets of `requested` that `per_type`'s entity type offers but its
/// response neither answers nor lists as unavailable. The server leaves out,
/// without a note, a dimension facet whose label the metrics do not carry and
/// a health, owner or related-service facet it could not read.
fn missing_facets<'f>(per_type: &Value, requested: &'f [String]) -> Vec<&'f str> {
    let entity_type = json_str(per_type, "entityType");
    let listed: Vec<&str> = json_array(per_type, "facets")
        .map(|facet| json_str(facet, "facetId"))
        .chain(json_array(per_type, "unavailableFacets").filter_map(Value::as_str))
        .collect();
    requested
        .iter()
        .map(String::as_str)
        .filter(|facet_id| offers_facet(entity_type, facet_id) && !listed.contains(facet_id))
        .collect()
}

/// One line per asked facet a type's response leaves out (see
/// [`missing_facets`]), saying why.
fn facets_not_returned(response: &Value, requested: &[String]) -> Vec<String> {
    json_array(response, "perType")
        .flat_map(|per_type| {
            let entity_type = short_enum_name(json_str(per_type, "entityType"), ENTITY_TYPE_PREFIX);
            missing_facets(per_type, requested)
                .into_iter()
                .map(move |facet_id| {
                    let name = facet_name(facet_id);
                    let reason = if DIMENSION_FACETS.contains(&facet_id) {
                        format!(
                            "not carried by this account's metrics; no {entity_type} has a \
                             value and --{name} cannot filter by it"
                        )
                    } else {
                        "could not be read (values unknown, not none)".to_string()
                    };
                    format!("{entity_type} {name}: {reason}")
                })
        })
        .collect()
}

fn format_facet(facet: &Value) -> String {
    let values = json_array(facet, "values")
        .map(|value| {
            let label = match value.get("healthStatus").and_then(Value::as_str) {
                Some(status) => short_enum_name(status, EVALUATION_STATUS_PREFIX),
                None => display_or_dash(Some(json_str(value, "text"))),
            };
            format!("{label} ({})", json_i64(value, "entityCount"))
        })
        .collect::<Vec<_>>()
        .join(", ");
    let mut line = format!(
        "{}: {}",
        facet_name(json_str(facet, "facetId")),
        display_or_dash(Some(&values))
    );
    let unattributed = json_i64(facet, "unattributedCount");
    if unattributed > 0 {
        line.push_str(&format!("; {unattributed} unattributed"));
    }
    let facet_id = json_str(facet, "facetId");
    let has_more_values = facet
        .pointer("/dimensionValuesPaging/hasMoreValues")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    // A cut list is ranked by entity count, so when its last value is at 0,
    // every value left out is at 0 too and narrowing would not list them.
    let last_count = json_array(facet, "values")
        .last()
        .map(|value| json_i64(value, "entityCount"));
    if has_more_values && last_count == Some(0) {
        line.push_str("; more values, all at 0");
    } else if has_more_values {
        let narrow = if DIMENSION_FACETS.contains(&facet_id) {
            "raise --top-values or narrow with --search".to_string()
        } else {
            // The catalog facets keep zero-count values under any filter, so
            // narrowing does not shorten their list.
            format!("the {MAX_FACET_VALUES} with the most entities are listed")
        };
        line.push_str(&format!("; more values ({narrow})"));
    } else if facet_id == RELATED_SERVICE_FACET
        && json_array(facet, "values").count() >= RELATED_SERVICE_VALUES_LIMIT
    {
        line.push_str(&format!(
            "; maybe more values (the API lists at most {RELATED_SERVICE_VALUES_LIMIT})"
        ));
    }
    line
}

/// The `--facet` name of a `FACET_ID_*`.
fn facet_name(facet_id: &str) -> String {
    VALID_FACETS
        .iter()
        .find(|(_, id, _)| *id == facet_id)
        .map_or_else(
            || short_enum_name(facet_id, FACET_ID_PREFIX),
            |(name, _, _)| name.to_string(),
        )
}

// ── Insights rendering ───────────────────────────────────────────────────────────
//
// The insights responses stay raw JSON from `api.rs` on: json/toon output is
// the API response as-is (camelCase, proto enum names), since the insight
// payloads are nested `oneof`s with per-environment measurements that a flat
// row would lose. Text output summarizes each response as tables.

fn render_insight_results(
    results: Vec<(String, Value)>,
    include_profile: bool,
    output: OutputFormat,
    print_text: impl Fn(&Value),
) -> Result<()> {
    let tag_profiles = |results: Vec<(String, Value)>| -> Vec<Value> {
        results
            .into_iter()
            .map(|(profile, mut response)| {
                if include_profile {
                    render::tag_get_result(&mut response, &profile);
                }
                response
            })
            .collect()
    };
    match output {
        OutputFormat::Json => render::render_json_auto(&tag_profiles(results)),
        OutputFormat::Toon => render::render_toon(&tag_profiles(results)),
        OutputFormat::Text => {
            for (profile, response) in &results {
                if include_profile {
                    println!("{}", format!("[{profile}]").dimmed());
                }
                print_text(response);
            }
            Ok(())
        }
    }
}

fn print_entities_insights(response: &Value) {
    let mut insight_rows: Vec<Vec<String>> = Vec::new();
    let mut unchecked_rows: Vec<Vec<String>> = Vec::new();
    let mut coverage_lines: Vec<String> = Vec::new();
    let mut breakdown_lines: Vec<String> = Vec::new();
    for per_entity_type in json_array(response, "perEntityType") {
        let entity_type =
            short_enum_name(json_str(per_entity_type, "entityType"), ENTITY_TYPE_PREFIX);
        coverage_lines.extend(format_behavior_coverage(&entity_type, per_entity_type));
        for insight in json_array(per_entity_type, "insights") {
            insight_rows.push(listed_insight_row(&entity_type, insight));
            breakdown_lines.extend(format_insight_breakdowns(&entity_type, insight));
        }
        for unchecked in json_array(per_entity_type, "uncheckedInsights") {
            unchecked_rows.push(unchecked_insight_row(Some(&entity_type), unchecked));
        }
    }
    for insight in json_array(response, "companyInsights") {
        insight_rows.push(listed_insight_row("company", insight));
    }
    for unchecked in json_array(response, "uncheckedCompanyInsights") {
        unchecked_rows.push(unchecked_insight_row(Some("company"), unchecked));
    }

    if insight_rows.is_empty() {
        render::print_no_results("No insights found.");
    } else {
        render::render_table(
            &[
                "Entity Type",
                "Type",
                "Category",
                "Scope",
                "Affected",
                "Title",
            ],
            insight_rows,
            false,
        );
    }
    for line in coverage_lines
        .into_iter()
        .chain(format_archive_notes(response))
    {
        println!("{}", line.dimmed());
    }
    print_breakdowns(breakdown_lines);
    print_unchecked_insights(&["Entity Type", "Type", "Reason"], unchecked_rows);
}

fn print_breakdowns(lines: Vec<String>) {
    if lines.is_empty() {
        return;
    }
    println!();
    println!("{}", "Breakdowns:".bold());
    for line in lines {
        println!("{line}");
    }
}

/// The `--breakdown` top values under a heading naming the insight as the
/// table does, one line per dimension, e.g.
/// `    owner (19 values, 26 unattributed): team-a 6/9 (66.7%), team-b 4/9 (44.4%)`.
/// `unattributed` counts affected entities with no value for the dimension.
fn format_insight_breakdowns(entity_type: &str, insight: &Value) -> Vec<String> {
    let dimension_lines: Vec<String> = json_array(insight, "breakdowns")
        .map(|breakdown| {
            let value_count = json_i64(breakdown, "affectedValueCount");
            let mut counts = format!(
                "{value_count} {}",
                if value_count == 1 { "value" } else { "values" }
            );
            let unattributed = json_i64(breakdown, "unattributedCount");
            if unattributed > 0 {
                counts.push_str(&format!(", {unattributed} unattributed"));
            }
            let top_values = json_array(breakdown, "topValues")
                .map(|top_value| {
                    format!(
                        "{} {}",
                        json_str(top_value, "value"),
                        format_affected_count(top_value)
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "    {} ({counts}): {top_values}",
                short_enum_name(json_str(breakdown, "dimension"), INSIGHT_DIMENSION_PREFIX)
            )
        })
        .collect();
    if dimension_lines.is_empty() {
        return dimension_lines;
    }
    let mut heading = format!("  {entity_type} {}", insight_type_short(insight));
    let scope = format_insight_scope(insight);
    if scope != "-" {
        heading.push(' ');
        heading.push_str(&scope);
    }
    std::iter::once(heading).chain(dimension_lines).collect()
}

fn print_entity_insights(response: &Value) {
    let insight_rows: Vec<Vec<String>> = json_array(response, "insights")
        .map(|insight| {
            vec![
                String::new(),
                insight_type_short(insight),
                insight_category_short(insight),
                format_insight_scope(insight),
                json_str_list(insight, "environments"),
                display_or_dash(Some(json_str(insight, "title"))),
            ]
        })
        .collect();
    let unchecked_rows: Vec<Vec<String>> = json_array(response, "uncheckedInsights")
        .map(|unchecked| unchecked_insight_row(None, unchecked))
        .collect();

    if insight_rows.is_empty() {
        render::print_no_results("No insights found.");
    } else {
        render::render_table(
            &["Type", "Category", "Scope", "Environments", "Title"],
            insight_rows,
            false,
        );
    }
    for line in format_archive_notes(response) {
        println!("{}", line.dimmed());
    }
    print_unchecked_insights(&["Type", "Reason"], unchecked_rows);
}

fn print_entities_insight_drilldown(
    response: &Value,
    entity_type: &str,
    page_index: i64,
    page_size: i64,
) {
    print_drilldown_title(response);
    let entity_rows: Vec<Vec<String>> = json_array(response, "entities")
        .map(|entity| {
            vec![
                String::new(),
                display_or_dash(entity.pointer("/entity/name").and_then(Value::as_str)),
                display_or_dash(entity.pointer("/entity/system").and_then(Value::as_str)),
                format!(
                    "{}/{}",
                    json_i64(entity, "affectedEnvironmentCount"),
                    json_i64(entity, "environmentCount")
                ),
                format!("{:.1}%", json_f64(entity, "percentage")),
                json_str_list(entity, "affectedEnvironments"),
            ]
        })
        .collect();

    let total = json_i64(response, "totalEntities");
    if entity_rows.is_empty() && total > 0 {
        render::print_no_results(&format_empty_page(page_index, page_size, total, "entities"));
    } else if entity_rows.is_empty() {
        render::print_no_results("No affected entities found.");
    } else {
        let shown = entity_rows.len() as i64;
        render::render_table(
            &[
                "Name",
                "System",
                "Affected Envs",
                "Percentage",
                "Affected Environments",
            ],
            entity_rows,
            false,
        );
        println!(
            "{}",
            format_page_range(page_index * page_size, shown, total, "entities").dimmed()
        );
    }
    if let Some(insight) = response.get("insight") {
        print_breakdowns(format_insight_breakdowns(entity_type, insight));
    }
}

/// The drilldown API returns every value of a breakdown, already ranked by
/// `--breakdown-sort` (by percentage when omitted); keep the first
/// `top_values` of each, as `insights` gets them from the server.
/// `affectedValueCount` still counts them all.
fn keep_top_breakdown_values(response: &mut Value, top_values: i32) {
    let Some(breakdowns) = response
        .pointer_mut("/insight/breakdowns")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for breakdown in breakdowns {
        if let Some(values) = breakdown.get_mut("topValues").and_then(Value::as_array_mut) {
            values.truncate(usize::try_from(top_values).unwrap_or(0));
        }
    }
}

/// A page past the last one, named by `--page-index` (zero-based) so the
/// last page can be requested as printed.
fn format_empty_page(page_index: i64, page_size: i64, total: i64, noun: &str) -> String {
    format!(
        "No {noun} on --page-index {page_index}: {total} in total, the last page is --page-index {}.",
        (total - 1) / page_size
    )
}

/// The rows on screen within the whole result, e.g. `201-300 of 977 entities`.
fn format_page_range(first_row: i64, shown: i64, total: i64, noun: &str) -> String {
    format!("{}-{} of {total} {noun}", first_row + 1, first_row + shown)
}

/// How many service changes the deployment insights compared, when they were
/// requested: without it, no deployment insight would read as nothing regressed.
fn format_behavior_coverage(entity_type: &str, per_entity_type: &Value) -> Option<String> {
    let coverage = per_entity_type.get("behaviorComparisonCoverage")?;
    Some(format!(
        "{entity_type}: {} of {} eligible changes compared",
        json_i64(coverage, "compared"),
        json_i64(coverage, "eligibleChanges")
    ))
}

/// The company's archived insight types, which the default request leaves out,
/// so a type listed here was hidden rather than not firing.
fn format_archive_notes(response: &Value) -> Vec<String> {
    let mut notes = Vec::new();
    let archived = archived_type_names(response);
    if !archived.is_empty() {
        notes.push(format!(
            "Archived (hidden by default): {}",
            archived.join(", ")
        ));
    }
    if response
        .get("archiveUnavailable")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        notes.push(
            "The archive could not be read: every insight type is shown, archived or not."
                .to_string(),
        );
    }
    notes
}

fn archived_type_names(response: &Value) -> Vec<String> {
    json_array(response, "archivedTypes")
        .filter_map(Value::as_str)
        .map(|insight_type| short_enum_name(insight_type, INSIGHT_TYPE_PREFIX))
        .collect()
}

fn print_entity_insight_drilldown(response: &Value) {
    print_drilldown_title(response);
    let value_rows: Vec<Vec<String>> = json_array(response, "values")
        .map(|dimension_value| {
            vec![
                String::new(),
                display_or_dash(Some(json_str(dimension_value, "value"))),
                render::bool_display(Some(
                    dimension_value
                        .get("isAffected")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                )),
                json_str_list(dimension_value, "affectedEnvironments"),
            ]
        })
        .collect();

    if value_rows.is_empty() {
        render::print_no_results("No values found.");
    } else {
        render::render_table(
            &["Value", "Affected", "Affected Environments"],
            value_rows,
            false,
        );
    }
}

/// Both drilldown responses carry the insight itself, or an unchecked insight
/// when its source could not be read.
fn print_drilldown_title(response: &Value) {
    if let Some(title) = response.pointer("/insight/title").and_then(Value::as_str) {
        println!("{}", title.bold());
    }
    if let Some(unchecked) = response.get("uncheckedInsight") {
        println!(
            "{}",
            format!("Not checked: {}", unchecked_reason(unchecked)).yellow()
        );
    }
}

fn print_unchecked_insights(headers: &[&str], rows: Vec<Vec<String>>) {
    if rows.is_empty() {
        return;
    }
    println!();
    println!("{}", "Not checked:".bold());
    render::render_table(headers, rows, false);
}

fn listed_insight_row(entity_type: &str, insight: &Value) -> Vec<String> {
    vec![
        String::new(),
        entity_type.to_string(),
        insight_type_short(insight),
        insight_category_short(insight),
        format_insight_scope(insight),
        format_insight_affected(insight),
        display_or_dash(Some(json_str(insight, "title"))),
    ]
}

fn unchecked_insight_row(entity_type: Option<&str>, unchecked: &Value) -> Vec<String> {
    let mut row = vec![String::new()];
    row.extend(entity_type.map(String::from));
    row.push(insight_type_short(unchecked));
    row.push(unchecked_reason(unchecked));
    row
}

fn unchecked_reason(unchecked: &Value) -> String {
    match unchecked.get("description").and_then(Value::as_str) {
        Some(description) if !description.is_empty() => description.to_string(),
        _ => short_enum_name(
            json_str(unchecked, "reason"),
            INSIGHT_UNCHECKED_REASON_PREFIX,
        ),
    }
}

fn insight_type_short(insight: &Value) -> String {
    short_enum_name(json_str(insight, "type"), INSIGHT_TYPE_PREFIX)
}

fn insight_category_short(insight: &Value) -> String {
    short_enum_name(json_str(insight, "category"), INSIGHT_CATEGORY_PREFIX)
}

/// The `affected` oneof as `count/total (pct%)`. Environment and behavior
/// coverage report the entities affected in at least one environment.
fn format_insight_affected(insight: &Value) -> String {
    if let Some(cap_usage) = insight.get("capUsage") {
        return format!(
            "{}/{} cap ({:.1}%)",
            json_i64(cap_usage, "used"),
            json_i64(cap_usage, "cap"),
            json_f64(cap_usage, "percentage")
        );
    }
    insight
        .get("entities")
        .or_else(|| insight.pointer("/environmentCoverage/atLeastOne"))
        .or_else(|| insight.pointer("/behaviorCoverage/atLeastOne"))
        .map_or_else(|| "-".to_string(), format_affected_count)
}

/// An affected count or a breakdown value as `count/total (pct%)`.
fn format_affected_count(count: &Value) -> String {
    format!(
        "{}/{} ({:.1}%)",
        json_i64(count, "insightCount"),
        json_i64(count, "totalEntities"),
        json_f64(count, "percentage")
    )
}

/// The `scope` oneof in `--scope` syntax, e.g. `request-kind=server`.
fn format_insight_scope(insight: &Value) -> String {
    if let Some(name) = insight.pointer("/language/name").and_then(Value::as_str) {
        return format!("language={name}");
    }
    if let Some(name) = insight.pointer("/operation/name").and_then(Value::as_str) {
        return format!("operation={name}");
    }
    if let Some(kind) = insight.pointer("/requestKind/kind").and_then(Value::as_str) {
        return format!(
            "request-kind={}",
            short_enum_name(kind, REQUEST_KIND_PREFIX)
        );
    }
    if let Some(database) = insight.pointer("/dependency/database") {
        return format!(
            "database={}/{}",
            json_str(database, "dbSystem"),
            json_str(database, "dbNamespace")
        );
    }
    if insight.pointer("/dependency/externalServices").is_some() {
        return "external-services".to_string();
    }
    "-".to_string()
}

// Proto JSON omits fields holding their default value, so a missing number
// is 0, a missing string is empty and a missing list is empty.

fn json_array<'v>(value: &'v Value, key: &str) -> impl Iterator<Item = &'v Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn json_str<'v>(value: &'v Value, key: &str) -> &'v str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

fn json_i64(value: &Value, key: &str) -> i64 {
    value.get(key).and_then(Value::as_i64).unwrap_or(0)
}

fn json_f64(value: &Value, key: &str) -> f64 {
    value.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

fn json_str_list(value: &Value, key: &str) -> String {
    let joined = json_array(value, key)
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    display_or_dash(Some(&joined))
}

// ── JSON row builders ────────────────────────────────────────────────────────────

fn render_machine_rows(output: OutputFormat, rows: &[Value]) -> Result<()> {
    match output {
        OutputFormat::Json => render::render_json(rows),
        OutputFormat::Toon => render::render_toon(rows),
        OutputFormat::Text => {
            unreachable!("callers render text themselves; only Json/Toon reach here")
        }
    }
}

fn tag_profile(mut v: Value, include_profile: bool, profile: &str) -> Value {
    if include_profile {
        if let Value::Object(ref mut m) = v {
            m.insert("profile".to_string(), Value::String(profile.to_string()));
        }
    }
    v
}

fn entity_type_info_to_json(item: &EntityTypeInfo, include_profile: bool, profile: &str) -> Value {
    let v = json!({
        "entity_type": item.entity_type,
        "id": item.id,
        "display_name": item.display_name,
        "description": item.description,
    });
    tag_profile(v, include_profile, profile)
}

fn column_metadata_to_json(c: &ColumnMetadata) -> Value {
    json!({
        "id": c.id,
        "display_name": c.display_name,
        "unit": c.unit,
    })
}

fn entity_type_metadata_to_json(m: &EntityTypeMetadata) -> Value {
    json!({
        "entity_id": m.entity_id,
        "display_name": m.display_name,
        "description": m.description,
        "columns": m.columns.iter().map(column_metadata_to_json).collect::<Vec<_>>(),
        "default_columns": m.default_columns,
        "groupable_labels": m.groupable_labels,
        "group_by_limit": m.group_by_limit,
        "default_group_by": m.default_group_by,
        "filterable_labels": m.filterable_labels,
        "required_filters": m.required_filters,
    })
}

fn entity_item_to_json(item: &EntityItem, include_profile: bool, profile: &str) -> Value {
    let v = json!({
        "name": item.name,
        "system": item.system,
        "last_seen": item.last_seen,
        "deployments": item.deployments,
        "environments": item.environments.iter().map(|e| json!({
            "name": e.name,
            "last_seen": e.last_seen,
        })).collect::<Vec<_>>(),
    });
    tag_profile(v, include_profile, profile)
}

fn display_or_dash(value: Option<&str>) -> String {
    value.filter(|s| !s.is_empty()).unwrap_or("-").to_string()
}

fn display_json_or_dash(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "-".to_string(),
        Some(Value::String(s)) if s.is_empty() => "-".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

// ── Tests ──────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    // ── parse_aggregation / parse_sort_order ─────────────────────────────────

    #[test]
    fn parse_aggregation_accepts_known_values_case_insensitively() {
        assert_eq!(parse_aggregation("table").unwrap(), DATA_AGGREGATION_TABLE);
        assert_eq!(
            parse_aggregation("TIMESERIES").unwrap(),
            DATA_AGGREGATION_TIMESERIES
        );
    }

    #[test]
    fn parse_aggregation_rejects_unknown_value() {
        let err = parse_aggregation("chart").unwrap_err();
        assert!(err.to_string().contains("unknown --aggregation 'chart'"));
    }

    #[test]
    fn parse_sort_order_accepts_asc_and_desc() {
        assert_eq!(parse_sort_order("asc").unwrap(), SORT_ORDER_ASC);
        assert_eq!(parse_sort_order("DESC").unwrap(), SORT_ORDER_DESC);
    }

    #[test]
    fn parse_sort_order_rejects_unknown_value() {
        assert!(parse_sort_order("up").is_err());
    }

    // ── validate_table_controls_scope ────────────────────────────────────────

    #[test]
    fn table_controls_allowed_for_table_aggregation() {
        let controls = DataControls {
            page_size: Some(10),
            sort_column: Some("latency"),
            sort_order: Some("asc"),
            ..DataControls::default()
        };
        let owners = json!({ "metadata": { "owners": ["team-a"] } });
        assert!(
            validate_table_controls_scope(DATA_AGGREGATION_TABLE, &controls, Some(&owners)).is_ok()
        );
    }

    #[test]
    fn table_controls_rejected_for_timeseries_aggregation() {
        let controls = DataControls {
            page_size: Some(10),
            ..DataControls::default()
        };
        let err = validate_table_controls_scope(DATA_AGGREGATION_TIMESERIES, &controls, None)
            .unwrap_err();
        assert!(err
            .to_string()
            .contains("only apply to --aggregation table"));
    }

    #[test]
    fn timeseries_without_table_controls_is_fine() {
        assert!(validate_table_controls_scope(
            DATA_AGGREGATION_TIMESERIES,
            &DataControls::default(),
            None
        )
        .is_ok());
        let spans_and_span_kind = json!({
            "spanKindCategory": "SPAN_KIND_CATEGORY_INTERNAL",
            "service": { "sources": ["SERVICE_SOURCE_SPANS", "SERVICE_SOURCE_MESSAGING_CLIENT_METRICS"] }
        });
        assert!(validate_table_controls_scope(
            DATA_AGGREGATION_TIMESERIES,
            &DataControls::default(),
            Some(&spans_and_span_kind)
        )
        .is_ok());
    }

    #[test]
    fn table_only_filters_rejected_for_timeseries_aggregation() {
        for filters in [
            json!({ "metadata": { "owners": ["team-a"] } }),
            json!({ "service": { "languages": ["go"] } }),
            json!({ "service": { "healthStatuses": ["EVALUATION_STATUS_OK"] } }),
            json!({ "service": { "sources": ["SERVICE_SOURCE_MESSAGING_CLIENT_METRICS"] } }),
        ] {
            let err = validate_table_controls_scope(
                DATA_AGGREGATION_TIMESERIES,
                &DataControls::default(),
                Some(&filters),
            )
            .unwrap_err();
            assert_eq!(
                err.to_string(),
                "--owner, --language, --health and a --source without spans only apply to \
                 --aggregation table",
                "{filters}"
            );
        }
    }

    #[test]
    fn name_search_is_trimmed_and_checked_like_the_api() {
        assert_eq!(
            validate_name_search("ENTITY_TYPE_OPERATION", Some(" check ")).unwrap(),
            Some("check")
        );
        assert_eq!(
            validate_name_search("ENTITY_TYPE_TRANSACTION", Some("ab")).unwrap(),
            Some("ab")
        );
        assert_eq!(
            validate_name_search("ENTITY_TYPE_SERVICE", None).unwrap(),
            None
        );

        let longest = "a".repeat(256);
        assert!(validate_name_search("ENTITY_TYPE_OPERATION", Some(&longest)).is_ok());
        for (entity_type, text, expected) in [
            (
                "ENTITY_TYPE_SERVICE",
                "checkout",
                "applies to operation and transaction only",
            ),
            ("ENTITY_TYPE_OPERATION", " a ", "must be 2-256 characters"),
            (
                "ENTITY_TYPE_OPERATION",
                &"a".repeat(257),
                "must be 2-256 characters",
            ),
        ] {
            let err = validate_name_search(entity_type, Some(text)).unwrap_err();
            assert_eq!(
                err.to_string(),
                format!("--name-search {expected}"),
                "{text}"
            );
        }
    }

    // ── validate_columns / validate_group_by ─────────────────────────────────

    #[test]
    fn validate_columns_rejects_empty_list() {
        let err = validate_columns(&[]).unwrap_err();
        assert!(err.to_string().contains("--column is required"));
    }

    #[test]
    fn validate_columns_trims_and_rejects_blank_entries() {
        assert_eq!(
            validate_columns(&[" latency_p99 ".to_string()]).unwrap(),
            vec!["latency_p99".to_string()]
        );
        assert!(validate_columns(&["  ".to_string()]).is_err());
    }

    #[test]
    fn dimension_group_by_is_rejected_for_types_without_dimensions() {
        for label in DIMENSION_LABELS {
            let group_by = strings(&["service_name", label]);
            for entity_type in DIMENSIONED_ENTITY_TYPES {
                assert!(reject_dimension_group_by(&group_by, entity_type).is_ok());
            }
            for entity_type in [
                "ENTITY_TYPE_K8S_POD",
                "ENTITY_TYPE_JVM",
                "ENTITY_TYPE_JVM_GC",
            ] {
                assert_eq!(
                    reject_dimension_group_by(&group_by, entity_type)
                        .unwrap_err()
                        .to_string(),
                    format!(
                        "--group-by {label} groups services, databases, operations, database \
                         operations and transactions only"
                    )
                );
            }
        }
        assert!(reject_dimension_group_by(&strings(&["pod"]), "ENTITY_TYPE_K8S_POD").is_ok());
    }

    #[test]
    fn validate_group_by_allows_empty() {
        assert!(validate_group_by(&[]).unwrap().is_empty());
    }

    // ── parse_filters ─────────────────────────────────────────────────────────

    #[test]
    fn parse_filters_splits_comma_separated_values() {
        let filters = parse_filters(&["environment=prod,staging".to_string()]).unwrap();
        assert_eq!(filters.len(), 1);
        assert_eq!(filters[0].label_name, "environment");
        assert_eq!(filters[0].label_values, vec!["prod", "staging"]);
    }

    #[test]
    fn parse_filters_rejects_missing_equals() {
        let err = parse_filters(&["environment".to_string()]).unwrap_err();
        assert!(err.to_string().contains("expected label=value1,value2"));
    }

    #[test]
    fn parse_filters_rejects_empty_values() {
        let err = parse_filters(&["environment=".to_string()]).unwrap_err();
        assert!(err.to_string().contains("at least one non-empty value"));
    }

    #[test]
    fn parse_filters_rejects_repeated_label() {
        let err = parse_filters(&["a=1".to_string(), "a=2".to_string()]).unwrap_err();
        assert!(err.to_string().contains("given more than once"));
    }

    #[test]
    fn parse_filters_allows_distinct_labels() {
        let filters =
            parse_filters(&["environment=prod".to_string(), "team=core".to_string()]).unwrap();
        assert_eq!(filters.len(), 2);
    }

    // ── flatten_column_value / flatten_column_result ─────────────────────────

    #[test]
    fn flatten_column_value_returns_the_single_set_field() {
        let value = flatten_column_value(&json!({ "metric": 42.5 })).unwrap();
        assert_eq!(value, json!(42.5));
    }

    #[test]
    fn flatten_column_value_wraps_with_warning_when_present() {
        let value = flatten_column_value(
            &json!({ "metric": 1.0, "warning": { "code": "CODE_RATE_LIMITED" } }),
        )
        .unwrap();
        assert_eq!(value["value"], json!(1.0));
        assert_eq!(value["warning"]["code"], json!("CODE_RATE_LIMITED"));
    }

    #[test]
    fn flatten_column_value_rejects_zero_value_fields() {
        let err = flatten_column_value(&json!({ "warning": null })).unwrap_err();
        assert!(err.to_string().contains("expected exactly one value field"));
    }

    #[test]
    fn flatten_column_value_rejects_multiple_value_fields() {
        let err = flatten_column_value(&json!({ "metric": 1.0, "health": {} })).unwrap_err();
        assert!(err.to_string().contains("expected exactly one value field"));
    }

    #[test]
    fn flatten_column_result_unwraps_value() {
        let value = flatten_column_result(&json!({ "value": { "metric": 7.0 } })).unwrap();
        assert_eq!(value, json!(7.0));
    }

    #[test]
    fn flatten_column_result_maps_error_message() {
        let value = flatten_column_result(&json!({
            "error": { "code": "CODE_QUERY_TIMEOUT", "message": "took too long" }
        }))
        .unwrap();
        assert_eq!(value["error"], json!("took too long"));
    }

    #[test]
    fn flatten_column_result_falls_back_to_error_code() {
        let value =
            flatten_column_result(&json!({ "error": { "code": "CODE_RATE_LIMITED" } })).unwrap();
        assert_eq!(value["error"], json!("CODE_RATE_LIMITED"));
    }

    #[test]
    fn flatten_column_result_rejects_neither_value_nor_error() {
        let err = flatten_column_result(&json!({})).unwrap_err();
        assert!(err
            .to_string()
            .contains("expected exactly one of 'value' or 'error'"));
    }

    #[test]
    fn flatten_column_result_rejects_both_value_and_error() {
        let err = flatten_column_result(&json!({ "value": {}, "error": {} })).unwrap_err();
        assert!(err
            .to_string()
            .contains("expected exactly one of 'value' or 'error'"));
    }

    #[test]
    fn flatten_table_row_merges_identity_and_values() {
        let mut identity = BTreeMap::new();
        identity.insert("name".to_string(), "checkout".to_string());
        let mut values = BTreeMap::new();
        values.insert(
            "latency_p99".to_string(),
            json!({ "value": { "metric": 42.0 } }),
        );
        let row = TableRow { identity, values };

        let flat = flatten_table_row(&row).unwrap();
        assert_eq!(flat["name"], json!("checkout"));
        assert_eq!(flat["latency_p99"], json!(42.0));
    }

    #[test]
    fn flatten_table_row_propagates_malformed_column_errors() {
        let mut values = BTreeMap::new();
        values.insert("latency_p99".to_string(), json!({}));
        let row = TableRow {
            identity: BTreeMap::new(),
            values,
        };
        assert!(flatten_table_row(&row).is_err());
    }

    // ── format_entities_data_response ────────────────────────────────────────

    #[test]
    fn format_entities_data_response_flattens_table() {
        let result: EntitiesDataResult = serde_json::from_value(json!({
            "table": {
                "rows": [
                    {
                        "identity": { "name": "checkout" },
                        "values": { "latency_p99": { "value": { "metric": 42.0 } } }
                    }
                ],
                "columns": [{ "id": "latency_p99", "displayName": "P99 Latency" }],
                "totalRowCount": 977
            }
        }))
        .unwrap();

        let formatted = format_entities_data_response(result).unwrap();
        assert_eq!(formatted["rows"][0]["name"], json!("checkout"));
        assert_eq!(formatted["rows"][0]["latency_p99"], json!(42.0));
        assert_eq!(formatted["columns"][0]["id"], json!("latency_p99"));
        assert_eq!(formatted["total_row_count"], json!(977));
    }

    #[test]
    fn format_entities_data_response_passes_through_timeseries() {
        let result: EntitiesDataResult = serde_json::from_value(json!({
            "timeseries": {
                "series": [{ "columnId": "latency_p99" }],
                "columns": [{ "id": "latency_p99" }],
                "totalSeriesCount": 1
            }
        }))
        .unwrap();

        let formatted = format_entities_data_response(result).unwrap();
        assert_eq!(formatted["series"][0]["columnId"], json!("latency_p99"));
        assert_eq!(formatted["total_series_count"], json!(1));
    }

    #[test]
    fn format_entities_data_response_rejects_empty_result() {
        let result: EntitiesDataResult = serde_json::from_value(json!({})).unwrap();
        let err = format_entities_data_response(result).unwrap_err();
        assert!(err
            .to_string()
            .contains("neither table nor timeseries data"));
    }

    // ── display helpers ──────────────────────────────────────────────────────

    #[test]
    fn display_or_dash_falls_back_on_none_and_empty() {
        assert_eq!(display_or_dash(Some("value")), "value");
        assert_eq!(display_or_dash(Some("")), "-");
        assert_eq!(display_or_dash(None), "-");
    }

    #[test]
    fn display_json_or_dash_unwraps_strings_and_stringifies_others() {
        assert_eq!(display_json_or_dash(Some(&json!("checkout"))), "checkout");
        assert_eq!(display_json_or_dash(Some(&json!(42.5))), "42.5");
        assert_eq!(display_json_or_dash(Some(&Value::Null)), "-");
        assert_eq!(display_json_or_dash(None), "-");
    }

    #[test]
    fn tag_profile_inserts_key_only_when_multi_profile() {
        let tagged = tag_profile(json!({"a": 1}), true, "prod");
        assert_eq!(tagged["profile"], "prod");
        let untagged = tag_profile(json!({"a": 1}), false, "prod");
        assert!(untagged.get("profile").is_none());
    }

    // ── insights input parsing ───────────────────────────────────────────────

    #[test]
    fn normalize_insight_selection_names_the_offending_flag() {
        let categories = vec!["deployment".to_string()];
        let excluded_types = vec!["slow".to_string()];
        let err = normalize_insight_selection(&InsightSelectionInput {
            types: &[],
            categories: &categories,
            excluded_types: &excluded_types,
            excluded_categories: &[],
            archived: None,
        })
        .unwrap_err();
        assert!(
            err.to_string().contains("unknown --exclude-type 'slow'"),
            "got: {err}"
        );
    }

    #[test]
    fn normalize_insight_selection_expands_short_forms() {
        let types = vec!["no-slo".to_string()];
        let selection = normalize_insight_selection(&InsightSelectionInput {
            types: &types,
            categories: &[],
            excluded_types: &[],
            excluded_categories: &[],
            archived: None,
        })
        .unwrap();
        assert_eq!(selection.types, vec!["INSIGHT_TYPE_NO_SLO"]);
        assert_eq!(selection.archive_filter, None);
    }

    #[test]
    fn parse_archived_maps_exclude_to_no_filter() {
        assert_eq!(parse_archived("exclude").unwrap(), None);
        assert_eq!(
            parse_archived("Only").unwrap(),
            Some("INSIGHT_ARCHIVE_FILTER_ARCHIVED_ONLY")
        );
        assert_eq!(
            parse_archived("include").unwrap(),
            Some("INSIGHT_ARCHIVE_FILTER_ALL")
        );
        let err = parse_archived("all").unwrap_err();
        assert!(
            err.to_string()
                .contains("unknown --archived 'all'; allowed: exclude, only, include"),
            "got: {err}"
        );
    }

    #[test]
    fn parse_scope_maps_each_kind_to_its_oneof_case() {
        let request_kind = parse_scope("request-kind=server", ENTITY_DRILLDOWN_SCOPES).unwrap();
        assert_eq!(request_kind.field, "requestKind");
        assert_eq!(request_kind.value, json!({ "kind": "REQUEST_KIND_SERVER" }));

        let operation = parse_scope("operation=GET /cart?a=b", ENTITY_DRILLDOWN_SCOPES).unwrap();
        assert_eq!(operation.field, "operation");
        assert_eq!(operation.value, json!({ "name": "GET /cart?a=b" }));

        let database = parse_scope("database=postgresql/orders", ENTITY_DRILLDOWN_SCOPES).unwrap();
        assert_eq!(database.field, "dependency");
        assert_eq!(
            database.value,
            json!({ "database": { "dbSystem": "postgresql", "dbNamespace": "orders" } })
        );

        let external = parse_scope("external-services", ENTITY_DRILLDOWN_SCOPES).unwrap();
        assert_eq!(external.value, json!({ "externalServices": {} }));

        let language = parse_scope("language=java", ENTITIES_DRILLDOWN_SCOPES).unwrap();
        assert_eq!(language.field, "language");
        assert_eq!(language.value, json!({ "name": "java" }));
    }

    #[test]
    fn parse_scope_rejects_a_kind_the_request_does_not_take() {
        let err = parse_scope("operation=GET /cart", ENTITIES_DRILLDOWN_SCOPES).unwrap_err();
        assert!(
            err.to_string()
                .contains("expected one of language, request-kind"),
            "got: {err}"
        );
    }

    #[test]
    fn parse_scope_rejects_missing_or_malformed_values() {
        assert!(parse_scope("operation", ENTITY_DRILLDOWN_SCOPES).is_err());
        assert!(parse_scope("database=postgresql", ENTITY_DRILLDOWN_SCOPES).is_err());
        for empty_half in ["database=/orders", "database=postgresql/", "database= / "] {
            let err = parse_scope(empty_half, ENTITY_DRILLDOWN_SCOPES).unwrap_err();
            assert!(
                err.to_string()
                    .contains("expected database=<db-system>/<db-namespace>"),
                "{empty_half}: {err}"
            );
        }
        assert!(parse_scope("request-kind=client", ENTITY_DRILLDOWN_SCOPES).is_err());
        assert!(parse_scope("external-services=x", ENTITY_DRILLDOWN_SCOPES).is_err());
    }

    // ── insights rendering helpers ───────────────────────────────────────────

    #[test]
    fn format_insight_scope_round_trips_through_parse_scope() {
        let insights = [
            json!({ "operation": { "name": "GET /cart" } }),
            json!({ "requestKind": { "kind": "REQUEST_KIND_CONSUMER" } }),
            json!({ "dependency": { "database": { "dbSystem": "redis", "dbNamespace": "0" } } }),
            json!({ "dependency": { "externalServices": {} } }),
        ];
        for insight in insights {
            let printed = format_insight_scope(&insight);
            let parsed = parse_scope(&printed, ENTITY_DRILLDOWN_SCOPES).unwrap();
            assert_eq!(insight[parsed.field], parsed.value, "scope {printed}");
        }
        assert_eq!(format_insight_scope(&json!({})), "-");
    }

    #[test]
    fn format_insight_affected_covers_each_oneof_case() {
        assert_eq!(
            format_insight_affected(&json!({
                "entities": { "insightCount": 3, "totalEntities": 12, "percentage": 25 }
            })),
            "3/12 (25.0%)"
        );
        assert_eq!(
            format_insight_affected(&json!({
                "environmentCoverage": {
                    "atLeastOne": { "insightCount": 2, "totalEntities": 4, "percentage": 50 },
                    "every": { "totalEntities": 4 }
                }
            })),
            "2/4 (50.0%)"
        );
        assert_eq!(
            format_insight_affected(&json!({
                "behaviorCoverage": { "atLeastOne": { "insightCount": 1, "totalEntities": 8, "percentage": 12.5 } }
            })),
            "1/8 (12.5%)"
        );
        assert_eq!(
            format_insight_affected(&json!({
                "capUsage": { "used": 9500, "cap": 10000, "percentage": 95 }
            })),
            "9500/10000 cap (95.0%)"
        );
        assert_eq!(format_insight_affected(&json!({})), "-");
    }

    #[test]
    fn format_page_range_counts_from_the_page_offset() {
        assert_eq!(
            format_page_range(0, 3, 77, "entities"),
            "1-3 of 77 entities"
        );
        assert_eq!(
            format_page_range(200, 100, 977, "entities"),
            "201-300 of 977 entities"
        );
    }

    #[test]
    fn table_envelope_keeps_the_total_of_a_single_profile_only() {
        let page = |name: &str, total: Value| json!({ "rows": [{ "name": name }], "total_row_count": total });
        let single = vec![("prod".to_string(), page("checkout", json!(409)))];
        assert_eq!(
            table_envelope(&single, json!([]), false)["total_row_count"],
            json!(409)
        );

        let merged = vec![
            ("prod".to_string(), page("checkout", json!(409))),
            ("staging".to_string(), page("cart", json!(12))),
        ];
        let envelope = table_envelope(&merged, json!([]), true);
        assert!(envelope.get("total_row_count").is_none(), "{envelope}");
        assert_eq!(envelope["rows"][1]["profile"], json!("staging"));

        let unranked = vec![("prod".to_string(), page("checkout", Value::Null))];
        assert!(table_envelope(&unranked, json!([]), false)
            .get("total_row_count")
            .is_none());
    }

    #[test]
    fn data_page_footer_places_the_page_in_the_row_total() {
        assert_eq!(
            data_page_footer(Some((1, 50)), Some(409), 50).as_deref(),
            Some("51-100 of 409 rows")
        );
        assert_eq!(
            data_page_footer(Some((7, 4)), Some(11), 0).as_deref(),
            Some("No rows on --page-index 7: 11 in total, the last page is --page-index 2.")
        );
        assert_eq!(data_page_footer(Some((0, 10)), Some(0), 0), None);
        assert_eq!(
            data_page_footer(Some((0, 50)), None, 50),
            None,
            "merged profiles have no total"
        );
        assert_eq!(data_page_footer(None, None, 3), None, "unpaged");
    }

    #[test]
    fn format_empty_page_names_the_last_page_index() {
        assert_eq!(
            format_empty_page(5, 50, 74, "entities"),
            "No entities on --page-index 5: 74 in total, the last page is --page-index 1."
        );
        assert_eq!(
            format_empty_page(1, 50, 50, "entities"),
            "No entities on --page-index 1: 50 in total, the last page is --page-index 0."
        );
    }

    #[test]
    fn format_insight_breakdowns_lists_top_values_per_dimension() {
        let insight = json!({
            "type": "INSIGHT_TYPE_MISSING_RUNTIME_METRICS",
            "language": { "name": "java" },
            "breakdowns": [
                {
                    "dimension": "INSIGHT_DIMENSION_ENVIRONMENT",
                    "topValues": [
                        { "value": "prod", "insightCount": 3, "totalEntities": 19, "percentage": 15.8 },
                        { "value": "staging", "insightCount": 1, "totalEntities": 4, "percentage": 25 }
                    ],
                    "affectedValueCount": 12
                },
                {
                    "dimension": "INSIGHT_DIMENSION_OWNER",
                    "topValues": [
                        { "value": "team-a", "insightCount": 6, "totalEntities": 9, "percentage": 66.7 }
                    ],
                    "affectedValueCount": 1,
                    "unattributedCount": 26
                }
            ]
        });
        assert_eq!(
            format_insight_breakdowns("service", &insight),
            vec![
                "  service missing-runtime-metrics language=java",
                "    environment (12 values): prod 3/19 (15.8%), staging 1/4 (25.0%)",
                "    owner (1 value, 26 unattributed): team-a 6/9 (66.7%)",
            ]
        );
        assert!(format_insight_breakdowns(
            "service",
            &json!({ "type": "INSIGHT_TYPE_NO_OWNER", "breakdowns": [] })
        )
        .is_empty());
    }

    #[test]
    fn format_behavior_coverage_only_when_deployment_insights_ran() {
        assert_eq!(
            format_behavior_coverage(
                "service",
                &json!({ "behaviorComparisonCoverage": { "eligibleChanges": 2000, "compared": 275 } })
            )
            .as_deref(),
            Some("service: 275 of 2000 eligible changes compared")
        );
        // Proto JSON omits zero counts.
        assert_eq!(
            format_behavior_coverage("service", &json!({ "behaviorComparisonCoverage": {} }))
                .as_deref(),
            Some("service: 0 of 0 eligible changes compared")
        );
        assert_eq!(format_behavior_coverage("service", &json!({})), None);
    }

    #[test]
    fn format_archive_notes_lists_archived_types_in_short_form() {
        assert_eq!(
            format_archive_notes(&json!({
                "archivedTypes": ["INSIGHT_TYPE_NO_SLO", "INSIGHT_TYPE_NO_OWNER"]
            })),
            vec!["Archived (hidden by default): no-slo, no-owner"]
        );
        assert!(format_archive_notes(&json!({ "archivedTypes": [] })).is_empty());
        assert!(format_archive_notes(&json!({})).is_empty());
    }

    #[test]
    fn format_archive_notes_says_when_the_archive_could_not_be_read() {
        assert_eq!(
            format_archive_notes(&json!({ "archiveUnavailable": true })),
            vec!["The archive could not be read: every insight type is shown, archived or not."]
        );
        assert!(format_archive_notes(&json!({ "archiveUnavailable": false })).is_empty());
    }

    #[test]
    fn unchecked_reason_prefers_description_over_reason_enum() {
        assert_eq!(
            unchecked_reason(&json!({
                "reason": "INSIGHT_UNCHECKED_REASON_PERMISSION_DENIED",
                "description": "Missing SLO read permission"
            })),
            "Missing SLO read permission"
        );
        assert_eq!(
            unchecked_reason(&json!({ "reason": "INSIGHT_UNCHECKED_REASON_SOURCE_UNAVAILABLE" })),
            "source-unavailable"
        );
    }

    // ── build_structured_filters ─────────────────────────────────────────────

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| v.to_string()).collect()
    }

    fn service_types() -> Vec<String> {
        strings(&[SERVICE_ENTITY_TYPE])
    }

    fn population_only(population: &PopulationFilterArgs) -> Result<Option<Value>> {
        build_structured_filters(population, &[], None, &service_types())
    }

    #[test]
    fn structured_filters_are_absent_when_nothing_is_set() {
        assert_eq!(
            population_only(&PopulationFilterArgs::default()).unwrap(),
            None
        );
    }

    #[test]
    fn structured_filters_map_each_population_flag_to_its_field() {
        let cases = [
            (
                PopulationFilterArgs {
                    owners: strings(&[" team-a ", "team-b"]),
                    ..PopulationFilterArgs::default()
                },
                json!({ "metadata": { "owners": ["team-a", "team-b"] } }),
            ),
            (
                PopulationFilterArgs {
                    languages: strings(&["go", "Java"]),
                    ..PopulationFilterArgs::default()
                },
                json!({ "service": { "languages": ["go", "Java"] } }),
            ),
            (
                PopulationFilterArgs {
                    health_statuses: strings(&["not-available", "EVALUATION_STATUS_CRITICAL"]),
                    ..PopulationFilterArgs::default()
                },
                json!({ "service": { "healthStatuses": [
                    "EVALUATION_STATUS_NOT_AVAILABLE",
                    "EVALUATION_STATUS_CRITICAL"
                ] } }),
            ),
        ];
        for (population, expected) in cases {
            assert_eq!(population_only(&population).unwrap(), Some(expected));
        }
    }

    #[test]
    fn structured_filters_map_source_and_span_kind() {
        let population = PopulationFilterArgs::default();
        assert_eq!(
            build_structured_filters(
                &population,
                &strings(&["messaging-client-metrics"]),
                None,
                &service_types()
            )
            .unwrap(),
            Some(json!({ "service": { "sources": ["SERVICE_SOURCE_MESSAGING_CLIENT_METRICS"] } }))
        );
        assert_eq!(
            build_structured_filters(&population, &[], Some("web"), &service_types()).unwrap(),
            Some(json!({ "spanKindCategory": "SPAN_KIND_CATEGORY_WEB" }))
        );
    }

    #[test]
    fn structured_filters_combine_every_filter() {
        let population = PopulationFilterArgs {
            owners: strings(&["team-a"]),
            languages: strings(&["nodejs"]),
            health_statuses: strings(&["ok", "warning"]),
        };
        assert_eq!(
            build_structured_filters(
                &population,
                &strings(&["spans", "messaging-client-metrics"]),
                Some("incoming"),
                &service_types(),
            )
            .unwrap(),
            Some(json!({
                "spanKindCategory": "SPAN_KIND_CATEGORY_INCOMING",
                "service": {
                    "languages": ["nodejs"],
                    "healthStatuses": ["EVALUATION_STATUS_OK", "EVALUATION_STATUS_WARNING"],
                    "sources": ["SERVICE_SOURCE_SPANS", "SERVICE_SOURCE_MESSAGING_CLIENT_METRICS"]
                },
                "metadata": { "owners": ["team-a"] }
            }))
        );
    }

    #[test]
    fn structured_filters_reject_invalid_values_naming_the_flag() {
        let population = PopulationFilterArgs::default();
        let errors = [
            (
                population_only(&PopulationFilterArgs {
                    health_statuses: strings(&["healthy"]),
                    ..PopulationFilterArgs::default()
                }),
                "unknown --health 'healthy'; supported: ok, warning, critical, not-available, unmonitored",
            ),
            (
                population_only(&PopulationFilterArgs {
                    owners: strings(&[" "]),
                    ..PopulationFilterArgs::default()
                }),
                "--owner values must not be empty",
            ),
            (
                population_only(&PopulationFilterArgs {
                    languages: strings(&[""]),
                    ..PopulationFilterArgs::default()
                }),
                "--language values must not be empty",
            ),
            (
                build_structured_filters(&population, &strings(&["logs"]), None, &service_types()),
                "unknown --source 'logs'; supported: spans, messaging-client-metrics",
            ),
            (
                build_structured_filters(&population, &[], Some("server"), &service_types()),
                "unknown --span-kind 'server'; supported: incoming, outgoing, internal, all, web",
            ),
        ];
        for (result, expected) in errors {
            assert_eq!(result.unwrap_err().to_string(), expected);
        }
    }

    #[test]
    fn structured_filters_must_apply_to_every_entity_type() {
        let languages = PopulationFilterArgs {
            languages: strings(&["go"]),
            ..PopulationFilterArgs::default()
        };
        let owner = PopulationFilterArgs {
            owners: strings(&["team-a"]),
            ..PopulationFilterArgs::default()
        };
        let service_and_database = strings(&["ENTITY_TYPE_SERVICE", "ENTITY_TYPE_DATABASE"]);
        for entity_types in [
            strings(&["ENTITY_TYPE_DATABASE"]),
            service_and_database.clone(),
        ] {
            let err = build_structured_filters(&languages, &[], None, &entity_types).unwrap_err();
            assert_eq!(
                err.to_string(),
                "--language filters services only, not the other entity types"
            );
        }
        let database = strings(&["ENTITY_TYPE_DATABASE"]);
        let health = PopulationFilterArgs {
            health_statuses: strings(&["ok"]),
            ..PopulationFilterArgs::default()
        };
        let err = build_structured_filters(&health, &[], None, &database).unwrap_err();
        assert!(err
            .to_string()
            .starts_with("--health filters services only"));
        let err = build_structured_filters(
            &PopulationFilterArgs::default(),
            &strings(&["spans"]),
            None,
            &database,
        )
        .unwrap_err();
        assert!(err
            .to_string()
            .starts_with("--source filters services only"));
        assert!(
            build_structured_filters(&owner, &[], None, &service_and_database)
                .unwrap()
                .is_some()
        );
        for entity_type in ["ENTITY_TYPE_OPERATION", "ENTITY_TYPE_TRANSACTION"] {
            let span_kind = build_structured_filters(
                &PopulationFilterArgs::default(),
                &[],
                Some("outgoing"),
                &strings(&[entity_type]),
            );
            assert!(span_kind.unwrap().is_some(), "{entity_type}");
        }
        for entity_type in [
            "ENTITY_TYPE_DATABASE",
            "ENTITY_TYPE_DATABASE_OPERATION",
            "ENTITY_TYPE_K8S_POD",
        ] {
            let err = build_structured_filters(
                &PopulationFilterArgs::default(),
                &[],
                Some("outgoing"),
                &strings(&[entity_type]),
            )
            .unwrap_err();
            assert_eq!(
                err.to_string(),
                "--span-kind applies to service, operation and transaction only",
                "{entity_type}"
            );
        }
        for entity_types in [
            strings(&["ENTITY_TYPE_K8S_POD"]),
            strings(&["ENTITY_TYPE_SERVICE", "ENTITY_TYPE_K8S_POD"]),
        ] {
            let err = build_structured_filters(&owner, &[], None, &entity_types).unwrap_err();
            assert_eq!(
                err.to_string(),
                "--owner filters services and databases only, not the other entity types"
            );
        }
    }

    // ── facets ────────────────────────────────────────────────────────────────

    #[test]
    fn facets_not_returned_names_the_asked_facets_a_type_offers_but_leaves_out() {
        let response = json!({
            "perType": [
                {
                    "entityType": "ENTITY_TYPE_SERVICE",
                    "facets": [{ "facetId": "FACET_ID_ENVIRONMENT" }],
                    "unavailableFacets": ["FACET_ID_CLUSTER"]
                },
                {
                    "entityType": "ENTITY_TYPE_DATABASE",
                    "facets": [{ "facetId": "FACET_ID_ENVIRONMENT" }, { "facetId": "FACET_ID_TENANT" }]
                }
            ]
        });
        assert!(facets_not_returned(&response, &[]).is_empty());
        let requested = strings(&[
            "FACET_ID_ENVIRONMENT",
            "FACET_ID_HEALTH",
            "FACET_ID_RELATED_SERVICE",
            "FACET_ID_CLUSTER",
            "FACET_ID_TENANT",
        ]);
        assert_eq!(
            facets_not_returned(&response, &requested),
            vec![
                "service health: could not be read (values unknown, not none)",
                "service tenant: not carried by this account's metrics; no service has a value \
                 and --tenant cannot filter by it",
                "database related-service: could not be read (values unknown, not none)",
                "database cluster: not carried by this account's metrics; no database has a \
                 value and --cluster cannot filter by it",
            ]
        );
    }

    #[test]
    fn cap_facet_values_keeps_the_values_with_the_most_entities() {
        let values = |counts: std::ops::Range<i64>| -> Vec<Value> {
            counts
                .map(|count| json!({ "text": format!("v{count:03}"), "entityCount": count }))
                .collect()
        };
        let mut response = json!({
            "perType": [{
                "entityType": "ENTITY_TYPE_SERVICE",
                "facets": [
                    { "facetId": "FACET_ID_METADATA_OWNER", "values": values(0..101) },
                    { "facetId": "FACET_ID_LANGUAGE", "values": values(0..3) }
                ]
            }],
            "environmentAcrossTypes": { "facetId": "FACET_ID_ENVIRONMENT", "values": values(0..150) }
        });
        cap_facet_values(&mut response);

        let owner = &response["perType"][0]["facets"][0];
        assert_eq!(owner["values"].as_array().unwrap().len(), MAX_FACET_VALUES);
        assert_eq!(owner["values"][0]["text"], "v100");
        assert_eq!(owner["values"][99]["text"], "v001");
        assert_eq!(
            format_facet(
                &json!({ "facetId": "FACET_ID_METADATA_OWNER", "values": [], "dimensionValuesPaging": owner["dimensionValuesPaging"] })
            ),
            "owner: -; more values (the 100 with the most entities are listed)"
        );
        assert_eq!(
            response["perType"][0]["facets"][1]["values"],
            json!(values(0..3))
        );
        assert!(response["perType"][0]["facets"][1]
            .get("dimensionValuesPaging")
            .is_none());
        let environments = &response["environmentAcrossTypes"];
        assert_eq!(
            environments["values"].as_array().unwrap().len(),
            MAX_FACET_VALUES
        );
        assert_eq!(environments["dimensionValuesPaging"]["hasMoreValues"], true);
    }

    #[test]
    fn a_related_service_list_at_the_api_limit_says_maybe_more_and_stays_unflagged() {
        let related = |count: usize| -> Value {
            let values: Vec<Value> = (0..count)
                .map(|i| json!({ "text": format!("s{i:02}"), "entityCount": 1 }))
                .collect();
            let mut response = json!({
                "perType": [{
                    "entityType": "ENTITY_TYPE_DATABASE",
                    "facets": [{ "facetId": "FACET_ID_RELATED_SERVICE", "values": values }]
                }]
            });
            cap_facet_values(&mut response);
            response["perType"][0]["facets"][0].clone()
        };

        let at_limit = related(RELATED_SERVICE_VALUES_LIMIT);
        assert!(at_limit.get("dimensionValuesPaging").is_none());
        assert_eq!(
            at_limit["values"].as_array().unwrap().len(),
            RELATED_SERVICE_VALUES_LIMIT
        );
        assert!(format_facet(&at_limit)
            .ends_with("s49 (1); maybe more values (the API lists at most 50)"));

        let below = related(RELATED_SERVICE_VALUES_LIMIT - 1);
        assert!(below.get("dimensionValuesPaging").is_none());
        assert!(format_facet(&below).ends_with("s48 (1)"));
    }

    #[test]
    fn normalize_facet_accepts_cli_short_and_full_names() {
        assert_eq!(normalize_facet("owner").unwrap(), "FACET_ID_METADATA_OWNER");
        assert_eq!(
            normalize_facet("metadata-owner").unwrap(),
            "FACET_ID_METADATA_OWNER"
        );
        assert_eq!(
            normalize_facet("FACET_ID_ENVIRONMENT_TYPE").unwrap(),
            "FACET_ID_ENVIRONMENT_TYPE"
        );
        assert_eq!(
            normalize_facet(" environment_type ").unwrap(),
            "FACET_ID_ENVIRONMENT_TYPE"
        );
        assert_eq!(normalize_facet("Cluster").unwrap(), "FACET_ID_CLUSTER");
    }

    #[test]
    fn normalize_facet_rejects_deprecated_and_unknown_facets() {
        for facet in [
            "db-system",
            "calling-service",
            "producing-service",
            "unspecified",
            "team",
        ] {
            let err = normalize_facet(facet).unwrap_err().to_string();
            assert!(err.contains(&format!("unknown --facet '{facet}'")), "{err}");
            assert!(err.contains("owner, system, related-service"), "{err}");
        }
    }

    #[test]
    fn facet_name_prints_the_cli_name() {
        assert_eq!(facet_name("FACET_ID_METADATA_OWNER"), "owner");
        assert_eq!(facet_name("FACET_ID_TENANT"), "tenant");
        assert_eq!(facet_name("FACET_ID_CALLING_SERVICE"), "calling-service");
    }

    #[test]
    fn default_facets_are_the_offered_catalog_facets() {
        let defaults = |entity_types: &[&str]| {
            let entity_types: Vec<String> = entity_types.iter().map(|t| t.to_string()).collect();
            default_facets(&entity_types)
        };
        assert_eq!(
            defaults(&["ENTITY_TYPE_SERVICE"]),
            [
                "FACET_ID_ENVIRONMENT",
                "FACET_ID_HEALTH",
                "FACET_ID_LANGUAGE",
                "FACET_ID_METADATA_OWNER"
            ]
        );
        assert_eq!(
            defaults(&["ENTITY_TYPE_DATABASE"]),
            [
                "FACET_ID_ENVIRONMENT",
                "FACET_ID_METADATA_OWNER",
                "FACET_ID_SYSTEM"
            ]
        );
        assert_eq!(
            defaults(&["ENTITY_TYPE_SERVICE", "ENTITY_TYPE_DATABASE"]).len(),
            5
        );
    }

    #[test]
    fn normalize_facets_keeps_each_facet_once_in_order() {
        let facets = strings(&["cluster", "owner", "FACET_ID_CLUSTER", "Cluster"]);
        assert_eq!(
            normalize_facets(&facets).unwrap(),
            strings(&["FACET_ID_CLUSTER", "FACET_ID_METADATA_OWNER"])
        );
    }

    #[test]
    fn format_facet_lists_values_unattributed_and_more() {
        let facet = json!({
            "facetId": "FACET_ID_HEALTH",
            "values": [
                { "healthStatus": "EVALUATION_STATUS_CRITICAL", "entityCount": 2 },
                { "healthStatus": "EVALUATION_STATUS_OK", "entityCount": 7 }
            ]
        });
        assert_eq!(format_facet(&facet), "health: critical (2), ok (7)");

        let facet = json!({
            "facetId": "FACET_ID_CLUSTER",
            "values": [{ "text": "eu-1", "entityCount": 3 }],
            "unattributedCount": 4,
            "dimensionValuesPaging": { "hasMoreValues": true }
        });
        assert_eq!(
            format_facet(&facet),
            "cluster: eu-1 (3); 4 unattributed; more values (raise --top-values or narrow with --search)"
        );

        let facet = json!({
            "facetId": "FACET_ID_NAMESPACE",
            "values": [{ "text": "payments", "entityCount": 3 }, { "text": "zzz" }],
            "dimensionValuesPaging": { "hasMoreValues": true }
        });
        assert_eq!(
            format_facet(&facet),
            "namespace: payments (3), zzz (0); more values, all at 0"
        );

        let facet = json!({ "facetId": "FACET_ID_LANGUAGE" });
        assert_eq!(format_facet(&facet), "language: -");
    }

    // ── environment and dimension flags ───────────────────────────────────────

    fn label_filters_of(merged: &[String]) -> Vec<(String, Vec<String>)> {
        parse_filters(merged)
            .unwrap()
            .into_iter()
            .map(|filter| (filter.label_name, filter.label_values))
            .collect()
    }

    #[test]
    fn dimension_flags_add_nothing_when_unset() {
        let filters = strings(&["service_name=checkout"]);
        let merged = DimensionFilterArgs::default()
            .with_filters(&filters, &strings(&["k8s-pod"]))
            .unwrap();
        assert_eq!(merged, filters);
        assert_eq!(
            EnvironmentFilterArgs::default()
                .with_filters(&filters)
                .unwrap(),
            filters
        );
    }

    #[test]
    fn dimension_flags_become_one_filter_each_beside_the_raw_ones() {
        let flags = DimensionFilterArgs {
            environment: EnvironmentFilterArgs {
                environments: strings(&["prod"]),
            },
            environment_types: strings(&["production"]),
            namespaces: strings(&[" payments "]),
            clusters: strings(&["eu-1", "eu-2"]),
            tenants: strings(&["acme"]),
        };
        let merged = flags
            .with_filters(&strings(&["service_name=checkout"]), &strings(&["service"]))
            .unwrap();
        assert_eq!(
            label_filters_of(&merged),
            vec![
                ("service_name".to_string(), strings(&["checkout"])),
                (
                    "deployment_environment_name".to_string(),
                    strings(&["prod"])
                ),
                (
                    "deployment_environment_type".to_string(),
                    strings(&["production"])
                ),
                ("service_namespace".to_string(), strings(&["payments"])),
                ("k8s_cluster_name".to_string(), strings(&["eu-1", "eu-2"])),
                ("tenant_name".to_string(), strings(&["acme"])),
            ]
        );
    }

    #[test]
    fn a_label_set_by_flag_and_filter_is_rejected() {
        let flags = DimensionFilterArgs {
            clusters: strings(&["eu-1"]),
            ..DimensionFilterArgs::default()
        };
        let err = flags
            .with_filters(
                &strings(&[" k8s_cluster_name =eu-2"]),
                &strings(&["service"]),
            )
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            "--cluster and --filter k8s_cluster_name= both filter k8s_cluster_name; \
             give its values in one of them"
        );
    }

    #[test]
    fn dimension_flags_reject_empty_values_and_entity_types_without_the_labels() {
        let flags = DimensionFilterArgs {
            tenants: strings(&["acme", " "]),
            ..DimensionFilterArgs::default()
        };
        let err = flags.with_filters(&[], &strings(&["service"])).unwrap_err();
        assert_eq!(err.to_string(), "--tenant values must not be empty");

        let dimensioned = [
            "service",
            "database",
            "operation",
            "database-operation",
            "transaction",
        ];
        let cluster = DimensionFilterArgs {
            clusters: strings(&["eu-1"]),
            ..DimensionFilterArgs::default()
        };
        let raw_cluster = strings(&["k8s_cluster_name=eu-1"]);
        for entity_type in ["k8s-pod", "jvm", "jvm-gc"] {
            for result in [
                cluster.with_filters(&[], &strings(&[entity_type])),
                DimensionFilterArgs::default().with_filters(&raw_cluster, &strings(&[entity_type])),
            ] {
                assert_eq!(
                    result.unwrap_err().to_string(),
                    "--cluster (or --filter k8s_cluster_name=) filters services, databases, \
                     operations, database operations and transactions only"
                );
            }
        }
        for entity_type in dimensioned {
            assert!(cluster.with_filters(&[], &strings(&[entity_type])).is_ok());
        }
        let err = DimensionFilterArgs::default()
            .with_filters(&strings(&["tenant_name=acme"]), &strings(&["jvm"]))
            .unwrap_err();
        assert!(
            err.to_string()
                .starts_with("--tenant (or --filter tenant_name=) filters services"),
            "{err}"
        );

        let environment = DimensionFilterArgs {
            environment: EnvironmentFilterArgs {
                environments: strings(&["prod"]),
            },
            ..DimensionFilterArgs::default()
        };
        let raw_environment = strings(&["deployment_environment_name=prod"]);
        for result in [
            environment.with_filters(&[], &strings(&["k8s-pod"])),
            DimensionFilterArgs::default().with_filters(&raw_environment, &strings(&["k8s-pod"])),
        ] {
            let err = result.unwrap_err();
            assert!(
                err.to_string()
                    .starts_with("--environment (or --filter deployment_environment_name=) does not filter k8s pods"),
                "{err}"
            );
        }
        for entity_type in dimensioned.into_iter().chain(["jvm", "jvm-gc"]) {
            assert!(
                environment
                    .with_filters(&[], &strings(&[entity_type]))
                    .is_ok(),
                "{entity_type}"
            );
        }
    }

    #[test]
    fn parse_time_range_rejects_a_window_that_has_not_started() {
        let future = "2999-01-01T00:00:00Z";
        assert!(parse_time_range("now-1h", "now").is_ok());
        // An end past now still reads the window up to now.
        assert!(parse_time_range("now-1h", future).is_ok());
        for start in ["now", future] {
            assert_eq!(
                parse_time_range(start, "2999-01-01T01:00:00Z")
                    .unwrap_err()
                    .to_string(),
                format!(
                    "--start ({start}) must be before now: a window that has not started has no data"
                )
            );
        }
        assert_eq!(
            parse_time_range("now", "now-1h").unwrap_err().to_string(),
            "--end (now-1h) must be strictly after --start (now)"
        );
    }

    #[test]
    fn insights_reject_the_dimension_labels() {
        let filters = parse_filters(&strings(&["deployment_environment_name=prod"])).unwrap();
        assert!(reject_dimension_filters(&filters).is_ok());
        let filters = parse_filters(&strings(&["service_namespace=payments"])).unwrap();
        let err = reject_dimension_filters(&filters).unwrap_err();
        assert!(
            err.to_string()
                .starts_with("insights do not narrow by service_namespace"),
            "{err}"
        );
    }

    #[test]
    fn insights_reject_service_and_database_labels_for_the_other_type() {
        let check = |filter: &str, entity_types: &[&str]| {
            let filters = parse_filters(&strings(&[filter])).unwrap();
            reject_insight_filters_of_other_types(&filters, &strings(entity_types))
        };
        let service = "ENTITY_TYPE_SERVICE";
        let database = "ENTITY_TYPE_DATABASE";
        assert!(check("service_name=checkout", &[service]).is_ok());
        assert!(check("db_system=postgresql", &[database]).is_ok());
        assert!(check("deployment_environment_name=prod", &[service, database]).is_ok());
        let error = |filter: &str, entity_types: &[&str]| {
            check(filter, entity_types).unwrap_err().to_string()
        };
        assert_eq!(
            error("service.name=checkout", &[database]),
            "service.name narrows only services; request service instead"
        );
        assert_eq!(
            error("service.name=checkout", &[service, database]),
            "service.name narrows only services; request service alone"
        );
        assert_eq!(
            error("db_namespace=orders", &[service]),
            "db_namespace narrows only databases; request database instead"
        );
        assert_eq!(
            error("db_namespace=orders", &[service, database]),
            "db_namespace narrows only databases; request database alone"
        );
    }
}
