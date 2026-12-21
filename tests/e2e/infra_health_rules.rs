//! `cx infra health-rules` E2E coverage.
//!
//! The lifecycle rule's scope matches no resource, so it does not raise
//! alerts on the test team even during the enable/disable step.

use std::collections::HashSet;

use crate::harness;
use serde_json::{json, Value};

/// Valid UUID shape so the backend treats it as unknown, not malformed.
const UNKNOWN_RULE_ID: &str = "00000000-0000-4000-8000-000000000000";

/// The fields only the server sets. `get` returns them; create and update
/// remove them from the file.
const READ_ONLY_FIELDS: &[&str] = &["id", "createdAt", "updatedAt", "createdBy", "modifiedBy"];

fn assert_not_found(stderr: &str) {
    assert!(
        stderr.contains("404") || stderr.to_lowercase().contains("not found"),
        "expected a not-found error: {stderr}"
    );
}

/// The first built-in policy of the test team, if it has any.
fn first_built_in_policy() -> Option<Value> {
    let policies = harness::run_ok_json(&["infra", "health-rules", "policies", "-o", "json"]);
    policies.get("policies")?.as_array()?.first().cloned()
}

/// Follow the continuation token until the rule appears or the API has no
/// more pages.
fn list_contains_id(id: &str) -> bool {
    let mut page_token: Option<String> = None;
    let mut seen_tokens = HashSet::new();
    loop {
        let mut args = vec!["infra", "health-rules", "list", "--page-size", "100"];
        if let Some(token) = page_token.as_deref() {
            args.extend(["--page-token", token]);
        }
        args.extend(["-o", "json"]);

        let response = harness::run_ok_json(&args);
        if response
            .get("rules")
            .and_then(Value::as_array)
            .is_some_and(|rules| {
                rules
                    .iter()
                    .any(|rule| rule.get("id").and_then(Value::as_str) == Some(id))
            })
        {
            return true;
        }

        let next_token = response
            .get("next_page_tokens")
            .and_then(Value::as_object)
            .and_then(|tokens| tokens.values().find_map(Value::as_str))
            .map(str::to_string);
        let Some(next_token) = next_token else {
            return false;
        };
        if !seen_tokens.insert(next_token.clone()) {
            return false;
        }
        page_token = Some(next_token);
    }
}

#[test]
#[ignore]
fn infra_health_rules_list() {
    if harness::require_creds("infra_health_rules_list").is_none() {
        return;
    }
    let v = harness::run_ok_json(&["infra", "health-rules", "list", "-o", "json"]);
    harness::assert_array_of_objects_with_keys(
        &v["rules"],
        &["id", "name", "resourceType", "enabled", "policies"],
    );
}

#[test]
#[ignore]
fn infra_health_rules_policies() {
    if harness::require_creds("infra_health_rules_policies").is_none() {
        return;
    }
    let all = harness::run_ok_json(&["infra", "health-rules", "policies", "-o", "json"]);
    harness::assert_array_of_objects_with_keys(&all["policies"], &["id", "name", "resourceType"]);

    // The filter returns only policies of that resource type.
    let Some(resource_type) = all["policies"][0]["resourceType"].as_str() else {
        eprintln!("[e2e] infra_health_rules_policies: no built-in policies, filter not checked");
        return;
    };
    let filtered = harness::run_ok_json(&[
        "infra",
        "health-rules",
        "policies",
        "--resource-type",
        resource_type,
        "-o",
        "json",
    ]);
    let filtered = harness::assert_array(&filtered["policies"]);
    assert!(!filtered.is_empty(), "the filter dropped every policy");
    assert!(
        filtered
            .iter()
            .all(|policy| policy["resourceType"] == resource_type),
        "the filter returned another resource type: {filtered:?}"
    );
}

/// `--category` and `--type`, as `cx infra resources types` lists them, give
/// the same policies as the resource type they stand for.
#[test]
#[ignore]
fn infra_health_rules_policies_by_category_and_type() {
    if harness::require_creds("infra_health_rules_policies_by_category_and_type").is_none() {
        return;
    }
    let all = harness::run_ok_json(&["infra", "health-rules", "policies", "-o", "json"]);
    let with_policies: HashSet<&str> = harness::assert_array(&all["policies"])
        .iter()
        .filter_map(|policy| policy["resourceType"].as_str())
        .collect();

    // A type of the team that has built-in policies.
    let types = harness::run_ok_json(&["infra", "resources", "types", "-o", "json"]);
    let Some(mapping) = harness::assert_array(&types).iter().find(|mapping| {
        mapping["resourceType"]
            .as_str()
            .is_some_and(|resource_type| with_policies.contains(resource_type))
            && mapping["type"]
                .as_str()
                .is_some_and(|name| !name.is_empty())
    }) else {
        eprintln!("[e2e] infra_health_rules_policies_by_category_and_type: no resource type of the team has policies");
        return;
    };
    let category = mapping["category"].as_str().expect("a type has a category");
    let type_name = mapping["type"].as_str().expect("checked above");
    let resource_type = mapping["resourceType"].as_str().expect("checked above");

    let by_names = harness::run_ok_json(&[
        "infra",
        "health-rules",
        "policies",
        "--category",
        category,
        "--type",
        type_name,
        "-o",
        "json",
    ]);
    let by_names = harness::assert_array(&by_names["policies"]);
    assert!(
        !by_names.is_empty(),
        "{category}/{type_name} lost its policies"
    );
    assert!(
        by_names
            .iter()
            .all(|policy| policy["resourceType"] == resource_type),
        "{category}/{type_name} returned another resource type: {by_names:?}"
    );

    // The same names filter the rules, and a type that does not exist is refused.
    let rules = harness::run_ok_json(&[
        "infra",
        "health-rules",
        "list",
        "--category",
        category,
        "--type",
        type_name,
        "-o",
        "json",
    ]);
    assert!(
        harness::assert_array(&rules["rules"])
            .iter()
            .all(|rule| rule["resourceType"] == resource_type),
        "{category}/{type_name} listed a rule of another resource type: {rules}"
    );
    let stderr = harness::run_fail(&[
        "infra",
        "health-rules",
        "list",
        "--category",
        category,
        "--type",
        "cx-e2e-no-such-type",
    ]);
    assert!(
        stderr.contains("is not a resource type"),
        "expected the unknown type to be named: {stderr}"
    );
}

/// `get` of an unknown id must fail, not print an empty rule.
#[test]
#[ignore]
fn infra_health_rules_get_unknown_id_fails() {
    if harness::require_creds("infra_health_rules_get_unknown_id_fails").is_none() {
        return;
    }
    let stderr = harness::run_fail(&["infra", "health-rules", "get", UNKNOWN_RULE_ID]);
    assert_not_found(&stderr);
}

/// `delete` of an unknown id must fail, not report a deletion.
#[test]
#[ignore]
fn infra_health_rules_delete_unknown_id_fails() {
    if harness::require_write_creds("infra_health_rules_delete_unknown_id_fails").is_none() {
        return;
    }
    let stderr = harness::run_fail(&["infra", "health-rules", "delete", UNKNOWN_RULE_ID, "--yes"]);
    assert_not_found(&stderr);
}

/// create -> get -> list -> update (from the edited `get` body) ->
/// enable/disable -> text/toon -> delete -> get fails.
#[test]
#[ignore]
fn infra_health_rules_lifecycle() {
    if harness::require_write_creds("infra_health_rules_lifecycle").is_none() {
        return;
    }
    let Some(policy) = first_built_in_policy() else {
        eprintln!("[e2e] skipping infra_health_rules_lifecycle: no built-in policies");
        return;
    };
    let policy_id = policy["id"].as_str().expect("a built-in policy has an id");
    let resource_type = policy["resourceType"]
        .as_str()
        .expect("a built-in policy has a resource type");
    let name = harness::unique_name("health-rule");
    // No resource has the run-unique name as this key's value.
    let scope_key = resource_type
        .split(':')
        .next()
        .expect("split yields at least one part");

    // create, disabled, scoped to no resource
    let file = harness::JsonFile::new(
        "health-rule",
        &json!({
            "name": name,
            "resourceType": resource_type,
            "ruleScope": {
                "filters": [{
                    "source": "SCOPE_FILTER_SOURCE_ATTRIBUTE",
                    "key": scope_key,
                    "value": name,
                    "operator": "SCOPE_FILTER_OPERATOR_EQUALS"
                }]
            },
            "enabled": false,
            "policies": [{ "builtinPolicyId": policy_id }],
            "labels": { "source": "cx-e2e" }
        }),
    );
    let created = harness::run_write_json(&[
        "infra",
        "health-rules",
        "create",
        "--from-file",
        file.path(),
        "-o",
        "json",
    ]);
    let id = harness::id_from_response(&created)
        .unwrap_or_else(|| panic!("health rule create returned no id: {created}"));
    let mut cleanup = harness::Cleanup::new(&["infra", "health-rules", "delete", &id]);
    assert_eq!(created["name"], name);
    assert_eq!(created["policies"][0]["builtinPolicyId"], policy_id);

    // get: what we sent, plus the fields the server sets
    let got = harness::run_ok_json(&["infra", "health-rules", "get", &id, "-o", "json"]);
    harness::assert_object_with_keys(&got, READ_ONLY_FIELDS);
    assert_eq!(got["id"], id);
    assert_eq!(got["name"], name);
    assert_eq!(got["resourceType"], resource_type);
    assert_eq!(got["enabled"], false);
    assert_eq!(got["labels"]["source"], "cx-e2e");
    assert_eq!(got["policies"][0]["builtinPolicyId"], policy_id);
    assert!(
        got["policies"][0]["policyId"].is_string(),
        "get should return the policy the rule runs: {got}"
    );

    // list contains ours
    assert!(
        list_contains_id(&id),
        "health-rules list should contain {name}"
    );

    // update: the `get` body, edited, goes back as it is. It still holds the
    // read-only fields; the CLI removes them. Only the masked fields change.
    let renamed = format!("{name}-upd");
    let mut edited = got.clone();
    edited["name"] = json!(renamed);
    edited["labels"] = json!({ "source": "cx-e2e", "step": "updated" });
    edited["enabled"] = json!(true); // not in the mask: must stay false
    let upd = harness::JsonFile::new("health-rule-upd", &edited);
    let updated = harness::run_write_json(&[
        "infra",
        "health-rules",
        "update",
        &id,
        "--update-mask",
        "name,labels",
        "--from-file",
        upd.path(),
        "-o",
        "json",
    ]);
    assert_eq!(updated["id"], id, "update must keep the id: {updated}");
    assert_eq!(updated["name"], renamed);
    let got = harness::run_ok_json(&["infra", "health-rules", "get", &id, "-o", "json"]);
    assert_eq!(got["name"], renamed, "update not visible on get: {got}");
    assert_eq!(got["labels"]["step"], "updated");
    assert_eq!(
        got["enabled"], false,
        "a field outside the mask must keep its value: {got}"
    );
    assert_eq!(got["policies"][0]["builtinPolicyId"], policy_id);

    // enable, then disable
    let enabled = harness::run_write_json(&["infra", "health-rules", "enable", &id, "-o", "json"]);
    assert_eq!(enabled["enabled"], true, "enable response: {enabled}");
    let disabled =
        harness::run_write_json(&["infra", "health-rules", "disable", &id, "-o", "json"]);
    assert_eq!(disabled["enabled"], false, "disable response: {disabled}");
    let got = harness::run_ok_json(&["infra", "health-rules", "get", &id, "-o", "json"]);
    assert_eq!(got["enabled"], false, "disable not visible on get: {got}");
    assert_eq!(got["name"], renamed, "disable must not change the name");

    // text + toon renderers on a known resource
    let text = harness::run_ok_nonempty(&["infra", "health-rules", "get", &id]);
    assert!(
        String::from_utf8_lossy(&text).contains(&renamed),
        "text get should show the rule name"
    );
    harness::run_ok_nonempty(&["infra", "health-rules", "get", &id, "-o", "toon"]);
    harness::run_ok_nonempty(&["infra", "health-rules", "list"]);
    harness::run_ok_nonempty(&["infra", "health-rules", "list", "-o", "toon"]);

    // delete, then get must fail; a second delete must fail too
    harness::run_write_ok(&["infra", "health-rules", "delete", &id]);
    cleanup.disarm();
    assert_not_found(&harness::run_fail(&["infra", "health-rules", "get", &id]));
    harness::run_fail(&["infra", "health-rules", "delete", &id, "--yes"]);
}
