//! Which AI Center Code Agents integrations a team has: the product/integration-type
//! pairs marked through `GET /ai/code-agents/v3`, plus PromQL detection probes for
//! every pair still unmarked (marks are only written when someone opens the Code
//! Agents screens, or for span-based integrations as their spans arrive).

use std::collections::{BTreeMap, BTreeSet};

use colored::Colorize;
use futures::future::join_all;
use serde_json::{json, Value};

use super::api::{AiCenterApi, CodeAgentEntry};
use crate::api_client::CxClient;

/// `(product, integration_type)`, as the AI v3 enum names.
pub type Pair = (String, String);

/// Products the Code Agents dashboards cover; everything else is dropped.
pub const COVERED_PRODUCTS: &[&str] = &[
    "CLAUDE_CODE",
    "CLAUDE_AI",
    "CLAUDE_COMPLIANCE",
    "CODEX",
    "CODEX_COMPLIANCE",
    "CURSOR",
    "GITHUB_COPILOT",
    "API_PLATFORM",
    "API_PLATFORM_COMPLIANCE",
];

/// A PromQL query whose non-empty result proves every pair in `pairs`.
pub struct DetectionProbe {
    pub query: &'static str,
    pub pairs: &'static [(&'static str, &'static str)],
}

const fn probe(
    query: &'static str,
    pairs: &'static [(&'static str, &'static str)],
) -> DetectionProbe {
    DetectionProbe { query, pairs }
}

// Keep in sync with the web app's Code Agents detection queries for
// `COVERED_PRODUCTS`. Its probes for uncovered products (CHATGPT, OPENCLAW) are
// left out on purpose.
pub const CODE_AGENT_DETECTION_PROBES: &[DetectionProbe] = &[
    probe(
        "count(increase(claude_code_cost_usage_USD_total[10d]) > 0)",
        &[("CLAUDE_CODE", "NATIVE_OTLP")],
    ),
    probe(
        "count(max_over_time(claude_code_session_repo_info[10d]))",
        &[("CLAUDE_CODE", "CORALOGIX_HOOK")],
    ),
    probe(
        r#"count(max_over_time(anthropic_analytics_tokens{product=~"claude_code|cowork"}[10d]))"#,
        &[("CLAUDE_CODE", "VENDOR_ANALYTICS_API")],
    ),
    // Proves an Anthropic Admin key exists, not that Claude Code is in use.
    probe(
        "count(max_over_time(anthropic_admin_api_key_usage[10d]))",
        &[("CLAUDE_CODE", "VENDOR_ADMIN_API")],
    ),
    // The Anthropic Compliance API does not separate claude.ai from Claude Code.
    probe(
        "count(max_over_time(anthropic_compliance_org_users_total[10d]))",
        &[
            ("CLAUDE_CODE", "VENDOR_COMPLIANCE_API"),
            ("CLAUDE_AI", "VENDOR_COMPLIANCE_API"),
        ],
    ),
    probe(
        r#"count(max_over_time(anthropic_analytics_tokens{product="chat"}[10d]))"#,
        &[("CLAUDE_AI", "VENDOR_ANALYTICS_API")],
    ),
    // GITHUB_COPILOT:NATIVE_OTLP and CURSOR:CORALOGIX_HOOK have no probe: the
    // span tagger marks them as their spans arrive (`github-copilot` /
    // `cursor-agent` service names), so they are always among the marks.
    probe(
        "count(max_over_time(github_copilot_org_daily_active_users[10d]))",
        &[("GITHUB_COPILOT", "VENDOR_GITHUB_APP")],
    ),
    probe(
        "count(max_over_time(cursor_member_info[10d]))",
        &[("CURSOR", "VENDOR_TEAM_API")],
    ),
    probe(
        "count(max_over_time(cursor_org_members[10d]))",
        &[("CURSOR", "VENDOR_ORG_API")],
    ),
    probe(
        "count(max_over_time(codex_turn_e2e_duration_ms_count[10d]) > 0)",
        &[("CODEX", "NATIVE_OTLP")],
    ),
    probe(
        "count(max_over_time(openai_analytics_codex_credits[10d]))",
        &[("CODEX", "VENDOR_ANALYTICS_API")],
    ),
    probe(
        r#"count(increase(openai_compliance_events{event_type=~"CODEX_LOG|CODEX_SECURITY_LOG"}[10d]) > 0)"#,
        &[("CODEX", "VENDOR_COMPLIANCE_API")],
    ),
    // Usage and compliance are separate products: an organization can have its
    // keys and governance records ingested before it spends anything.
    probe(
        "sum(last_over_time(openai_administration_cost_usd[7d])) > 0",
        &[("API_PLATFORM", "VENDOR_ADMIN_API")],
    ),
    probe(
        concat!(
            "(count(last_over_time(openai_administration_project_api_key_info[7d])) > 0)",
            " or (count(last_over_time(openai_administration_admin_key_info[7d])) > 0)"
        ),
        &[("API_PLATFORM_COMPLIANCE", "VENDOR_ADMIN_API")],
    ),
];

const MARKS_UNREADABLE_WARNING: &str = "Could not read the integrations marked in AI Center; \
the result relies on detection probes over the last 10 days only.";

fn owned(pair: &(&str, &str)) -> Pair {
    (pair.0.to_string(), pair.1.to_string())
}

/// Flatten the marked entries into covered pairs.
pub fn marked_pairs(entries: &[CodeAgentEntry]) -> BTreeSet<Pair> {
    entries
        .iter()
        .filter(|e| COVERED_PRODUCTS.contains(&e.product.as_str()))
        .flat_map(|e| {
            e.integration_types
                .iter()
                .map(|t| (e.product.clone(), t.clone()))
        })
        .collect()
}

/// Probes with at least one pair not already marked.
pub fn probes_to_run(integrated: &BTreeSet<Pair>) -> Vec<&'static DetectionProbe> {
    CODE_AGENT_DETECTION_PROBES
        .iter()
        .filter(|p| {
            p.pairs
                .iter()
                .any(|pair| !integrated.contains(&owned(pair)))
        })
        .collect()
}

/// Merge marks with probe outcomes (`None` = probe failed: unknown, not a miss)
/// into `{integrations, unverified, warnings?}`.
pub fn build_result(
    marked: Option<BTreeSet<Pair>>,
    outcomes: &[(&DetectionProbe, Option<bool>)],
) -> Value {
    let mut warnings: Vec<&str> = Vec::new();
    let mut integrated = marked.unwrap_or_else(|| {
        warnings.push(MARKS_UNREADABLE_WARNING);
        BTreeSet::new()
    });

    let mut unverified: BTreeSet<Pair> = BTreeSet::new();
    for (probe, hit) in outcomes {
        match hit {
            Some(true) => integrated.extend(probe.pairs.iter().map(owned)),
            None => unverified.extend(probe.pairs.iter().map(owned)),
            Some(false) => {}
        }
    }
    unverified.retain(|pair| !integrated.contains(pair));

    let mut by_product: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (product, integration_type) in integrated {
        by_product
            .entry(product)
            .or_default()
            .push(integration_type);
    }

    let mut result = json!({
        "integrations": by_product
            .into_iter()
            .map(|(product, types)| json!({ "product": product, "integration_types": types }))
            .collect::<Vec<_>>(),
        "unverified": unverified
            .into_iter()
            .map(|(product, t)| json!({ "product": product, "integration_type": t }))
            .collect::<Vec<_>>(),
    });
    if !warnings.is_empty() {
        result["warnings"] = json!(warnings);
    }
    result
}

fn has_data(resp: &Value) -> bool {
    matches!(
        resp.pointer("/data/resultType").and_then(Value::as_str),
        Some("vector" | "matrix")
    ) && resp
        .pointer("/data/result")
        .and_then(Value::as_array)
        .is_some_and(|r| !r.is_empty())
}

/// Read the marks, run the needed probes concurrently and merge them for one team.
/// Errors only when the marks read and every probe failed (e.g. a bad API key).
pub async fn list_integrations(client: &CxClient, profile: &str) -> anyhow::Result<Value> {
    let api = AiCenterApi::new(client);
    let marks = api.get_code_agents().await;
    let marked = marks.as_ref().ok().map(|entries| marked_pairs(entries));

    let probes = probes_to_run(marked.as_ref().unwrap_or(&BTreeSet::new()));
    let results = join_all(probes.iter().map(|p| api.promql_instant(p.query))).await;

    let mut failures: Vec<String> = Vec::new();
    let outcomes: Vec<(&DetectionProbe, Option<bool>)> = probes
        .iter()
        .zip(results)
        .map(|(probe, res)| match res {
            Ok(resp) => (*probe, Some(has_data(&resp))),
            Err(e) => {
                failures.push(format!(
                    "[{profile}] detection probe failed: {}: {e}",
                    probe.query
                ));
                (*probe, None)
            }
        })
        .collect();

    if let Err(e) = marks {
        if outcomes.iter().all(|(_, hit)| hit.is_none()) {
            return Err(e.into());
        }
        failures.push(format!(
            "[{profile}] could not read marked integrations: {e}"
        ));
    }
    for f in failures {
        eprintln!("{}", f.yellow());
    }
    Ok(build_result(marked, &outcomes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(product: &str, types: &[&str]) -> CodeAgentEntry {
        CodeAgentEntry {
            product: product.to_string(),
            integration_types: types.iter().map(|t| t.to_string()).collect(),
        }
    }

    fn pair(p: &str, t: &str) -> Pair {
        (p.to_string(), t.to_string())
    }

    #[test]
    fn probes_match_reference_and_only_cover_known_products() {
        assert_eq!(CODE_AGENT_DETECTION_PROBES.len(), 14);
        for p in CODE_AGENT_DETECTION_PROBES {
            for (product, _) in p.pairs {
                assert!(COVERED_PRODUCTS.contains(product), "{product}");
            }
        }
        assert!(CODE_AGENT_DETECTION_PROBES[13]
            .query
            .contains("[7d])) > 0) or (count("));
    }

    #[test]
    fn marked_pairs_drop_uncovered_products() {
        let marked = marked_pairs(&[
            entry("CURSOR", &["CORALOGIX_HOOK", "VENDOR_TEAM_API"]),
            entry("OPENCLAW", &["NATIVE_OTLP"]),
        ]);
        assert_eq!(
            marked,
            BTreeSet::from([
                pair("CURSOR", "CORALOGIX_HOOK"),
                pair("CURSOR", "VENDOR_TEAM_API")
            ])
        );
    }

    #[test]
    fn probes_skip_fully_marked_pairs_only() {
        let all = probes_to_run(&BTreeSet::new());
        assert_eq!(all.len(), 14);

        let marked = BTreeSet::from([
            pair("CURSOR", "VENDOR_TEAM_API"),
            pair("CLAUDE_CODE", "VENDOR_COMPLIANCE_API"),
        ]);
        let run = probes_to_run(&marked);
        assert_eq!(run.len(), 13);
        assert!(!run.iter().any(|p| p.query.contains("cursor_member_info")));
        assert!(run
            .iter()
            .any(|p| p.query.contains("anthropic_compliance_org_users_total")));
    }

    #[test]
    fn build_result_merges_marks_hits_and_failures() {
        let p = &CODE_AGENT_DETECTION_PROBES;
        let marked = BTreeSet::from([
            pair("CURSOR", "CORALOGIX_HOOK"),
            pair("CLAUDE_CODE", "VENDOR_COMPLIANCE_API"),
        ]);
        let outcomes = vec![
            (&p[0], Some(true)),
            (&p[4], None),
            (&p[7], Some(false)),
            (&p[10], None),
        ];
        let v = build_result(Some(marked), &outcomes);
        assert_eq!(
            v,
            json!({
                "integrations": [
                    { "product": "CLAUDE_CODE",
                      "integration_types": ["NATIVE_OTLP", "VENDOR_COMPLIANCE_API"] },
                    { "product": "CURSOR", "integration_types": ["CORALOGIX_HOOK"] }
                ],
                "unverified": [
                    { "product": "CLAUDE_AI", "integration_type": "VENDOR_COMPLIANCE_API" },
                    { "product": "CODEX", "integration_type": "VENDOR_ANALYTICS_API" }
                ]
            })
        );
    }

    #[test]
    fn build_result_warns_when_marks_unreadable() {
        let v = build_result(None, &[(&CODE_AGENT_DETECTION_PROBES[7], Some(true))]);
        assert_eq!(v["integrations"][0]["product"], "CURSOR");
        assert_eq!(v["warnings"][0], MARKS_UNREADABLE_WARNING);
    }

    #[test]
    fn has_data_requires_non_empty_vector_or_matrix() {
        let vector = |r: Value| json!({ "status": "success", "data": { "resultType": "vector", "result": r } });
        assert!(has_data(&vector(
            json!([{ "metric": {}, "value": [1, "3"] }])
        )));
        assert!(!has_data(&vector(json!([]))));
        assert!(!has_data(
            &json!({ "data": { "resultType": "scalar", "result": [1, "0"] } })
        ));
    }
}
