pub mod api;

use std::collections::BTreeSet;
use std::sync::Arc;

use anyhow::{bail, Result};
use colored::Colorize;
use serde_json::{json, Map, Value};
use toon_format::encode_default as toon_encode;

use super::api::{InfraApi, ResourceTypeMapping};
use crate::config::OutputFormat;
use crate::execution::{fan_out, report_errors_and_collect_successes, ExecutionTarget};
use crate::render;
use api::HealthRulesApi;

fn read_from_file(path: &str) -> Result<Value> {
    let raw = if path == "-" {
        eprintln!("{}", "Reading health rule from stdin...".dimmed());
        use std::io::Read;
        let mut buf = String::new();
        std::io::stdin().read_to_string(&mut buf)?;
        buf
    } else {
        eprintln!("{}", format!("Reading health rule from {path}...").dimmed());
        std::fs::read_to_string(path)?
    };
    Ok(serde_json::from_str(&raw)?)
}

/// Reads a create or update body and removes the fields only the server
/// sets, so a rule saved with `get` can be sent back. Names what it removed
/// on stderr.
fn read_rule_body(path: &str) -> Result<Value> {
    let (body, removed) = api::strip_read_only_fields(read_from_file(path)?)?;
    if let Some(notice) = removed_fields_notice(&removed) {
        eprintln!("{}", notice.dimmed());
    }
    Ok(body)
}

fn removed_fields_notice(removed: &[String]) -> Option<String> {
    if removed.is_empty() {
        return None;
    }
    Some(format!(
        "Removed read-only fields from the file before sending (the server sets them): {}",
        removed.join(", ")
    ))
}

fn field_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(value)) => value.clone(),
        Some(Value::Null) | None => String::new(),
        Some(value) => value.to_string(),
    }
}

/// Which rules or policies to keep.
#[derive(Debug, Clone, PartialEq)]
pub enum ResourceTypeSelector {
    All,
    /// A resource type as the API names it.
    Exact(String),
    /// A category and type as `cx infra resources types` lists them.
    CategoryType {
        category: String,
        type_name: Option<String>,
    },
}

/// The resource type flags of `list` and `policies`.
#[derive(clap::Args, Clone, Debug, Default)]
pub struct ResourceTypeArgs {
    /// Only this category (discover with `cx infra resources types`).
    #[arg(long)]
    pub category: Option<String>,
    /// Only this type within the category.
    #[arg(long, requires = "category")]
    pub r#type: Option<String>,
    /// Only this exact resource type, as the API names it (for example: host_id).
    #[arg(long, conflicts_with_all = ["category", "type"])]
    pub resource_type: Option<String>,
}

impl ResourceTypeArgs {
    pub fn selector(&self) -> ResourceTypeSelector {
        match (&self.resource_type, &self.category) {
            (Some(resource_type), _) => ResourceTypeSelector::Exact(resource_type.clone()),
            (None, Some(category)) => ResourceTypeSelector::CategoryType {
                category: category.clone(),
                type_name: self.r#type.clone(),
            },
            (None, None) => ResourceTypeSelector::All,
        }
    }
}

/// Finds the API resource type of a category and type in the resource type catalog.
fn resolve_resource_type(
    mappings: &[ResourceTypeMapping],
    category: &str,
    type_name: Option<&str>,
) -> Result<String> {
    let wanted = match type_name {
        Some(type_name) => format!("{category} / {type_name}"),
        None => category.to_string(),
    };
    let matches: BTreeSet<&str> = mappings
        .iter()
        .filter(|mapping| {
            let Some(category_type) = mapping.category_type.as_ref() else {
                return false;
            };
            let same = |have: Option<&str>, want: &str| {
                have.is_some_and(|have| have.eq_ignore_ascii_case(want))
            };
            same(category_type.category.as_deref(), category)
                && type_name
                    .is_none_or(|type_name| same(category_type.type_name.as_deref(), type_name))
        })
        .filter_map(|mapping| mapping.resource_type.as_deref())
        .filter(|resource_type| !resource_type.is_empty())
        .collect();

    let mut matches = matches.into_iter();
    match (matches.next(), matches.next()) {
        (Some(resource_type), None) => Ok(resource_type.to_string()),
        (None, _) => bail!(
            "{wanted} is not a resource type. Run `cx infra resources types` to list them."
        ),
        (Some(_), Some(_)) if type_name.is_none() => bail!(
            "--category {category} covers several resource types; add --type. Run `cx infra resources types` to list them."
        ),
        (Some(_), Some(_)) => bail!(
            "{wanted} covers several resource types; pass one with --resource-type. Run `cx infra resources types` to list them."
        ),
    }
}

/// The `resource_type` query value of one profile. A category and type are
/// looked up with `cx infra resources types`.
async fn selected_resource_type(
    infra: &InfraApi<'_>,
    selector: &ResourceTypeSelector,
) -> Result<Option<String>> {
    match selector {
        ResourceTypeSelector::All => Ok(None),
        ResourceTypeSelector::Exact(resource_type) => Ok(Some(resource_type.clone())),
        ResourceTypeSelector::CategoryType {
            category,
            type_name,
        } => {
            let mappings = infra.available_types().await?.resource_types;
            resolve_resource_type(&mappings, category, type_name.as_deref()).map(Some)
        }
    }
}

fn rule_row(rule: &Value, profile: &str) -> Vec<String> {
    let policies = rule
        .get("policies")
        .and_then(Value::as_array)
        .map(|policies| policies.len().to_string())
        .unwrap_or_default();
    vec![
        profile.to_string(),
        field_text(rule.get("id")),
        field_text(rule.get("name")),
        field_text(rule.get("resourceType")),
        field_text(rule.get("enabled")),
        policies,
    ]
}

fn policy_row(policy: &Value, profile: &str) -> Vec<String> {
    vec![
        profile.to_string(),
        field_text(policy.get("id")),
        field_text(policy.get("name")),
        field_text(policy.get("resourceType")),
        field_text(policy.get("threshold")),
        unit_text(policy.get("thresholdUnit")),
        field_text(policy.get("semanticKey")),
        field_text(policy.get("enabled")),
    ]
}

/// `THRESHOLD_UNIT_RATIO` reads as `ratio`; `THRESHOLD_UNIT_UNSPECIFIED` as no unit.
fn unit_text(value: Option<&Value>) -> String {
    let unit = field_text(value);
    match unit.strip_prefix("THRESHOLD_UNIT_").unwrap_or(&unit) {
        "UNSPECIFIED" => String::new(),
        unit => unit.to_ascii_lowercase(),
    }
}

fn tag_profile(value: &mut Value, include_profile: bool, profile: &str) {
    if include_profile {
        if let Value::Object(object) = value {
            object.insert("profile".to_string(), Value::String(profile.to_string()));
        }
    }
}

fn next_page_command(
    profile: &str,
    selector: &ResourceTypeSelector,
    page_size: Option<u16>,
    page_token: &str,
) -> String {
    fn quote(value: &str) -> String {
        format!("'{}'", value.replace('\'', "'\\''"))
    }

    let mut args = vec![
        "cx".to_string(),
        "--profile".to_string(),
        quote(profile),
        "infra".to_string(),
        "health-rules".to_string(),
        "list".to_string(),
    ];
    match selector {
        ResourceTypeSelector::All => {}
        ResourceTypeSelector::Exact(resource_type) => {
            args.extend(["--resource-type".to_string(), quote(resource_type)]);
        }
        ResourceTypeSelector::CategoryType {
            category,
            type_name,
        } => {
            args.extend(["--category".to_string(), quote(category)]);
            if let Some(type_name) = type_name {
                args.extend(["--type".to_string(), quote(type_name)]);
            }
        }
    }
    if let Some(page_size) = page_size {
        args.extend(["--page-size".to_string(), page_size.to_string()]);
    }
    args.extend(["--page-token".to_string(), quote(page_token)]);
    args.join(" ")
}

fn validate_page_token_for_profiles(profile_count: usize, page_token: Option<&str>) -> Result<()> {
    if profile_count > 1 && page_token.is_some() {
        bail!(
            "`--page-token` is profile-specific. Continue with a separate `--profile <name>` command for each profile's token."
        );
    }
    Ok(())
}

/// `cx infra health-rules list` - one page of the team's health rules.
pub async fn run_list(
    targets: &[Arc<ExecutionTarget>],
    selector: &ResourceTypeSelector,
    page_size: Option<u16>,
    page_token: Option<&str>,
    output: OutputFormat,
) -> Result<()> {
    validate_page_token_for_profiles(targets.len(), page_token)?;
    eprintln!("{}", "Fetching health rules...".dimmed());
    let include_profile = targets.len() > 1;
    let owned_page_token = page_token.map(str::to_string);
    let per_profile = fan_out(targets, |target| {
        let page_token = owned_page_token.clone();
        async move {
            let infra = InfraApi::new(&target.client);
            let resource_type = selected_resource_type(&infra, selector).await?;
            let api = HealthRulesApi::new(&target.client);
            Ok(api
                .list(resource_type.as_deref(), page_size, page_token.as_deref())
                .await?)
        }
    })
    .await;

    let mut all_json = Vec::new();
    let mut all_rows = Vec::new();
    let mut next_page_tokens = Map::new();
    for (profile, response) in report_errors_and_collect_successes(per_profile)? {
        if let Some(token) = response.next_page_token.filter(|token| !token.is_empty()) {
            next_page_tokens.insert(profile.clone(), Value::String(token));
        }
        for mut rule in response.rules {
            tag_profile(&mut rule, include_profile, &profile);
            all_rows.push(rule_row(&rule, &profile));
            all_json.push(rule);
        }
    }

    if !next_page_tokens.is_empty() {
        eprintln!(
            "{}",
            "More health rules are available. Continue separately for each profile, reusing the same filter and --page-size options; next-page tokens are included in JSON and TOON output."
                .yellow()
        );
    }

    match output {
        OutputFormat::Json | OutputFormat::Toon => {
            let mut response = json!({ "rules": all_json });
            if !next_page_tokens.is_empty() {
                response["next_page_tokens"] = Value::Object(next_page_tokens);
            }
            if output == OutputFormat::Json {
                render::render_json_auto(&[response])?;
            } else {
                let toon = toon_encode(&response)
                    .map_err(|error| anyhow::anyhow!("TOON encoding failed: {error}"))?;
                println!("{toon}");
            }
        }
        OutputFormat::Text => {
            if all_rows.is_empty() {
                render::print_no_results("No health rules found.");
                return Ok(());
            }
            render::render_table(
                &["ID", "Name", "Resource type", "Enabled", "Policies"],
                all_rows,
                include_profile,
            );
            for (profile, token) in next_page_tokens {
                let token = token
                    .as_str()
                    .expect("next-page tokens are stored as strings");
                eprintln!(
                    "{}",
                    format!(
                        "Next page for profile '{profile}': {}",
                        next_page_command(&profile, selector, page_size, token)
                    )
                    .dimmed()
                );
            }
        }
    }
    Ok(())
}

/// `cx infra health-rules get <id>` - one health rule.
pub async fn run_get(
    targets: &[Arc<ExecutionTarget>],
    id: &str,
    output: OutputFormat,
) -> Result<()> {
    eprintln!("{}", format!("Fetching health rule {id}...").dimmed());
    let include_profile = targets.len() > 1;
    let id = id.to_string();
    let per_profile = fan_out(targets, |target| {
        let id = id.clone();
        async move {
            let api = HealthRulesApi::new(&target.client);
            Ok(api.get(&id).await?)
        }
    })
    .await;

    let mut results = Vec::new();
    for (profile, mut rule) in report_errors_and_collect_successes(per_profile)? {
        if include_profile {
            render::tag_get_result(&mut rule, &profile);
        }
        results.push(rule);
    }
    match output {
        OutputFormat::Json => render::render_json_auto(&results)?,
        OutputFormat::Toon => {
            let toon = toon_encode(&results)
                .map_err(|error| anyhow::anyhow!("TOON encoding failed: {error}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => render::render_get_text(
            &results,
            include_profile,
            "Health rule not found.",
            None::<&dyn Fn(&Value)>,
        )?,
    }
    Ok(())
}

/// `cx infra health-rules policies` - the built-in policies a rule can run.
pub async fn run_policies(
    targets: &[Arc<ExecutionTarget>],
    selector: &ResourceTypeSelector,
    output: OutputFormat,
) -> Result<()> {
    eprintln!("{}", "Fetching built-in health policies...".dimmed());
    let include_profile = targets.len() > 1;
    let per_profile = fan_out(targets, |target| async move {
        let infra = InfraApi::new(&target.client);
        let resource_type = selected_resource_type(&infra, selector).await?;
        let api = HealthRulesApi::new(&target.client);
        Ok(api.built_in_policies(resource_type.as_deref()).await?)
    })
    .await;

    let mut all_json = Vec::new();
    let mut all_rows = Vec::new();
    for (profile, response) in report_errors_and_collect_successes(per_profile)? {
        for mut policy in response.policies {
            tag_profile(&mut policy, include_profile, &profile);
            all_rows.push(policy_row(&policy, &profile));
            all_json.push(policy);
        }
    }

    match output {
        OutputFormat::Json => render::render_json_auto(&[json!({ "policies": all_json })])?,
        OutputFormat::Toon => {
            let toon = toon_encode(&json!({ "policies": all_json }))
                .map_err(|error| anyhow::anyhow!("TOON encoding failed: {error}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => {
            if all_rows.is_empty() {
                render::print_no_results("No built-in health policies found.");
                return Ok(());
            }
            render::render_table(
                &[
                    "ID",
                    "Name",
                    "Resource type",
                    "Threshold",
                    "Unit",
                    "Threshold key",
                    "Enabled",
                ],
                all_rows,
                include_profile,
            );
        }
    }
    Ok(())
}

/// `cx infra health-rules create` - create a rule from a JSON file.
pub async fn run_create(
    targets: &[Arc<ExecutionTarget>],
    from_file: &str,
    output: OutputFormat,
) -> Result<()> {
    let body = read_rule_body(from_file)?;
    eprintln!("{}", "Creating health rule...".dimmed());
    let per_profile = fan_out(targets, |target| {
        let body = body.clone();
        async move {
            let api = HealthRulesApi::new(&target.client);
            Ok(api.create(&body).await?)
        }
    })
    .await;
    collect_write_results(per_profile, targets.len() > 1, output, "Created")
}

/// `cx infra health-rules update <id>` - change the fields `update_mask`
/// names, with the values from a JSON file.
pub async fn run_update(
    targets: &[Arc<ExecutionTarget>],
    id: &str,
    update_mask: &str,
    from_file: &str,
    output: OutputFormat,
) -> Result<()> {
    let body = read_rule_body(from_file)?;
    let missing = mask_paths_missing_from(update_mask, &body);
    if !missing.is_empty() {
        bail!(
            "--update-mask names fields the file does not hold: {}. A masked field missing \
             from the file is cleared on the server; add it, or set it to null to clear it \
             on purpose.",
            missing.join(", ")
        );
    }
    eprintln!("{}", format!("Updating health rule {id}...").dimmed());
    patch_rule(targets, id, update_mask, body, output, "Updated").await
}

/// The mask paths the body does not hold. The server clears a masked field
/// sent without a value; an explicit `null` counts as held.
fn mask_paths_missing_from(update_mask: &str, body: &Value) -> Vec<String> {
    update_mask
        .split(',')
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .filter(|path| {
            path.split('.')
                .try_fold(body, |value, key| value.get(key))
                .is_none()
        })
        .map(String::from)
        .collect()
}

/// `cx infra health-rules enable|disable <id>` - an update of `enabled` only.
pub async fn run_set_enabled(
    targets: &[Arc<ExecutionTarget>],
    id: &str,
    enabled: bool,
    output: OutputFormat,
) -> Result<()> {
    let (progress, verb) = if enabled {
        ("Enabling", "Enabled")
    } else {
        ("Disabling", "Disabled")
    };
    eprintln!("{}", format!("{progress} health rule {id}...").dimmed());
    patch_rule(
        targets,
        id,
        "enabled",
        json!({ "enabled": enabled }),
        output,
        verb,
    )
    .await
}

async fn patch_rule(
    targets: &[Arc<ExecutionTarget>],
    id: &str,
    update_mask: &str,
    body: Value,
    output: OutputFormat,
    verb: &str,
) -> Result<()> {
    let id = id.to_string();
    let update_mask = update_mask.to_string();
    let per_profile = fan_out(targets, |target| {
        let body = body.clone();
        let id = id.clone();
        let update_mask = update_mask.clone();
        async move {
            let api = HealthRulesApi::new(&target.client);
            Ok(api.update(&id, &update_mask, &body).await?)
        }
    })
    .await;
    collect_write_results(per_profile, targets.len() > 1, output, verb)
}

fn collect_write_results(
    per_profile: Vec<(String, Result<Value>)>,
    include_profile: bool,
    output: OutputFormat,
    verb: &str,
) -> Result<()> {
    let mut results = Vec::new();
    for (profile, mut rule) in report_errors_and_collect_successes(per_profile)? {
        let name = rule.get("name").and_then(Value::as_str);
        let id = rule.get("id").and_then(Value::as_str);
        render::print_created(verb, "health rule", name, id, &profile);
        tag_profile(&mut rule, include_profile, &profile);
        results.push(rule);
    }
    match output {
        OutputFormat::Json => render::render_json_auto(&results)?,
        OutputFormat::Toon => {
            let toon = toon_encode(&results)
                .map_err(|error| anyhow::anyhow!("TOON encoding failed: {error}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => {}
    }
    Ok(())
}

/// `cx infra health-rules delete <id>` - delete a rule.
pub async fn run_delete(targets: &[Arc<ExecutionTarget>], id: &str) -> Result<()> {
    eprintln!("{}", format!("Deleting health rule {id}...").dimmed());
    let id = id.to_string();
    let per_profile = fan_out(targets, |target| {
        let id = id.clone();
        async move {
            let api = HealthRulesApi::new(&target.client);
            api.delete(&id).await?;
            Ok(())
        }
    })
    .await;
    for (profile, ()) in report_errors_and_collect_successes(per_profile)? {
        eprintln!(
            "{}",
            format!("Health rule deleted in profile '{profile}'.").green()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notice_names_the_removed_fields_and_is_silent_without_any() {
        assert_eq!(
            removed_fields_notice(&["id".to_string(), "policies[].policyId".to_string()])
                .as_deref(),
            Some(
                "Removed read-only fields from the file before sending (the server sets them): id, policies[].policyId"
            )
        );
        assert!(removed_fields_notice(&[]).is_none());
    }

    #[test]
    fn mask_paths_missing_from_the_body_are_named() {
        let body = json!({
            "name": "Renamed",
            "labels": null,
            "ruleScope": { "filters": [] }
        });
        assert!(mask_paths_missing_from("name, labels,ruleScope.filters", &body).is_empty());
        assert!(mask_paths_missing_from("ruleScope", &body).is_empty());
        assert_eq!(
            mask_paths_missing_from("name,enabled,ruleScope.excluded,,policies", &body),
            ["enabled", "ruleScope.excluded", "policies"]
        );
        assert_eq!(
            mask_paths_missing_from("labels.team", &body),
            ["labels.team"]
        );
    }

    #[test]
    fn continuation_command_keeps_profile_and_page_options() {
        assert_eq!(
            next_page_command(
                "staging profile",
                &ResourceTypeSelector::Exact("host_id".to_string()),
                Some(25),
                "opaque-token"
            ),
            "cx --profile 'staging profile' infra health-rules list --resource-type 'host_id' --page-size 25 --page-token 'opaque-token'"
        );
        assert_eq!(
            next_page_command(
                "default",
                &ResourceTypeSelector::CategoryType {
                    category: "Kubernetes".to_string(),
                    type_name: Some("Deployments".to_string()),
                },
                None,
                "t"
            ),
            "cx --profile 'default' infra health-rules list --category 'Kubernetes' --type 'Deployments' --page-token 't'"
        );
        assert_eq!(
            next_page_command("default", &ResourceTypeSelector::All, None, "t"),
            "cx --profile 'default' infra health-rules list --page-token 't'"
        );
    }

    #[test]
    fn page_token_is_rejected_for_multi_profile_lists() {
        let error = validate_page_token_for_profiles(2, Some("profile-a-token")).unwrap_err();
        assert!(error.to_string().contains("profile-specific"));
        assert!(validate_page_token_for_profiles(1, Some("token")).is_ok());
        assert!(validate_page_token_for_profiles(2, None).is_ok());
    }

    #[test]
    fn rule_row_counts_the_policies() {
        let rule = json!({
            "id": "rule-1",
            "name": "Production deployments",
            "resourceType": "k8s_cluster_name:k8s_deployment_name:k8s_namespace_name",
            "enabled": true,
            "policies": [{ "builtinPolicyId": "a" }, { "builtinPolicyId": "b" }]
        });
        assert_eq!(
            rule_row(&rule, "default"),
            [
                "default",
                "rule-1",
                "Production deployments",
                "k8s_cluster_name:k8s_deployment_name:k8s_namespace_name",
                "true",
                "2"
            ]
        );
    }

    #[test]
    fn policy_row_leaves_a_missing_threshold_empty() {
        let policy = json!({
            "id": "policy-1",
            "name": "Pod restarts",
            "resourceType": "k8s_pod",
            "enabled": true
        });
        assert_eq!(
            policy_row(&policy, "default"),
            [
                "default",
                "policy-1",
                "Pod restarts",
                "k8s_pod",
                "",
                "",
                "",
                "true"
            ]
        );
    }

    #[test]
    fn policy_row_shows_the_threshold_unit_and_key() {
        let policy = json!({
            "id": "policy-1",
            "name": "Pod CPU utilization high",
            "resourceType": "k8s_pod",
            "enabled": true,
            "threshold": 0.8,
            "thresholdUnit": "THRESHOLD_UNIT_RATIO",
            "semanticKey": "cpu_utilization_threshold"
        });
        assert_eq!(
            policy_row(&policy, "default")[4..7],
            ["0.8", "ratio", "cpu_utilization_threshold"]
        );
    }

    #[test]
    fn policy_row_shows_no_unit_for_an_unspecified_one() {
        let policy = json!({
            "id": "6e4e8287-8111-4a87-a69a-7a0cd2e39a9c",
            "name": "Deployment pod restarts high",
            "resourceType": "k8s_cluster_name:k8s_deployment_name:k8s_namespace_name",
            "enabled": true,
            "threshold": 0,
            "semanticKey": "max_restart_count",
            "thresholdUnit": "THRESHOLD_UNIT_UNSPECIFIED"
        });
        assert_eq!(
            policy_row(&policy, "default")[4..7],
            ["0", "", "max_restart_count"]
        );
        assert_eq!(
            unit_text(Some(&json!("THRESHOLD_UNIT_MILLICORES"))),
            "millicores"
        );
        assert_eq!(unit_text(Some(&json!("THRESHOLD_UNIT_BYTES"))), "bytes");
    }

    fn mapping(category: &str, type_name: &str, resource_type: &str) -> ResourceTypeMapping {
        serde_json::from_value(json!({
            "categoryType": { "category": category, "type": type_name },
            "resourceType": resource_type
        }))
        .unwrap()
    }

    fn mappings() -> Vec<ResourceTypeMapping> {
        vec![
            mapping("Hosts", "EC2_Instances", "host_id"),
            mapping("Hosts", "Azure_VMs", "host_id"),
            mapping(
                "Kubernetes",
                "Pods",
                "k8s_cluster_name:k8s_namespace_name:k8s_pod_name",
            ),
            mapping(
                "Kubernetes",
                "Deployments",
                "k8s_cluster_name:k8s_deployment_name:k8s_namespace_name",
            ),
        ]
    }

    #[test]
    fn resolve_finds_the_resource_type_of_a_category_and_type() {
        assert_eq!(
            resolve_resource_type(&mappings(), "kubernetes", Some("deployments")).unwrap(),
            "k8s_cluster_name:k8s_deployment_name:k8s_namespace_name"
        );
    }

    #[test]
    fn resolve_takes_a_category_alone_when_its_types_share_one_resource_type() {
        assert_eq!(
            resolve_resource_type(&mappings(), "Hosts", None).unwrap(),
            "host_id"
        );
    }

    #[test]
    fn resolve_asks_for_a_type_when_the_category_has_several_resource_types() {
        let error = resolve_resource_type(&mappings(), "Kubernetes", None).unwrap_err();
        assert!(error.to_string().contains("add --type"), "{error}");
    }

    #[test]
    fn resolve_refuses_an_unknown_category_or_type() {
        let error =
            resolve_resource_type(&mappings(), "Kubernetes", Some("Deploymnts")).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Kubernetes / Deploymnts is not a resource type"),
            "{error}"
        );
        assert!(resolve_resource_type(&[], "Hosts", None).is_err());
    }

    #[test]
    fn selector_prefers_the_exact_resource_type() {
        assert_eq!(
            ResourceTypeArgs {
                resource_type: Some("host_id".to_string()),
                ..Default::default()
            }
            .selector(),
            ResourceTypeSelector::Exact("host_id".to_string())
        );
        assert_eq!(
            ResourceTypeArgs {
                category: Some("Hosts".to_string()),
                ..Default::default()
            }
            .selector(),
            ResourceTypeSelector::CategoryType {
                category: "Hosts".to_string(),
                type_name: None
            }
        );
        assert_eq!(
            ResourceTypeArgs::default().selector(),
            ResourceTypeSelector::All
        );
    }
}
