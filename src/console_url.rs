//! Pure builders for "View in Coralogix" web console links.
//!
//! These functions take an already-resolved console base URL (scheme +
//! team subdomain + console domain) and an entity ID, and return the full
//! console URL for that entity.
//!
//! No I/O happens here - resolving the base URL (from an explicit
//! `console_url` override, or otherwise `GET /identity/whoami`) is handled
//! by `ExecutionTarget::console_base` in `crate::execution`. Keeping these
//! as pure string builders makes them trivial to unit test.
//!
//! The Coralogix web console used to route entirely off a `#/` hash
//! fragment; it now uses plain path routing, so none of the builders below
//! add a `#/` prefix and query parameters are plain `?query=...` suffixes.

use serde_json::Value;
use url::form_urlencoded;

/// Strip a single trailing `/` from `base`, if present, so callers can join
/// `{base}/{path}` without producing a double slash.
fn trim_base(base: &str) -> &str {
    base.trim_end_matches('/')
}

/// Extract an entity's `id` field from an untyped JSON response as a string,
/// accepting either a JSON string or a JSON number (some APIs return numeric
/// IDs, e.g. IAM roles/scopes/groups).
///
/// Used by callers that only have a raw `serde_json::Value` response (no
/// typed struct with an `id: Option<String>` field) to extract an ID for
/// building a console link.
pub fn id_from_json(val: &Value) -> Option<String> {
    let id = val.get("id")?;
    if let Some(s) = id.as_str() {
        return Some(s.to_string());
    }
    if let Some(n) = id.as_i64() {
        return Some(n.to_string());
    }
    if let Some(n) = id.as_u64() {
        return Some(n.to_string());
    }
    None
}

/// Build the console URL for a dashboard: `{base}/dashboards/{id}`.
pub fn dashboard_url(base: &str, id: &str) -> String {
    format!("{}/dashboards/{id}", trim_base(base))
}

/// Build the console URL for the dashboards page: `{base}/dashboards`.
///
/// Not a literal catalog view - the bare route redirects client-side to the
/// team's default/first dashboard (or `/dashboards/new` if none exist).
/// Still the right link to hand out with no dashboard id known.
pub fn dashboards_url(base: &str) -> String {
    format!("{}/dashboards", trim_base(base))
}

/// Build the console URL for an alert: `{base}/alerts/{id}`.
pub fn alert_url(base: &str, id: &str) -> String {
    format!("{}/alerts/{id}", trim_base(base))
}

/// Build the console URL for the alerts list page: `{base}/alerts`.
pub fn alerts_url(base: &str) -> String {
    format!("{}/alerts", trim_base(base))
}

/// Build the console URL for a suppression rule's editor:
/// `{base}/suppression-rules?edit={urlencoded id}&meta=edit`.
///
/// `id` must be the `uniqueIdentifier` (a version id gets a "rule not found" toast);
/// without `&meta=edit` the editor opens in create mode.
pub fn suppression_rule_url(base: &str, id: &str) -> String {
    let encoded: String = form_urlencoded::byte_serialize(id.as_bytes()).collect();
    format!(
        "{}/suppression-rules?edit={encoded}&meta=edit",
        trim_base(base)
    )
}

/// Build the console URL for the suppression-rules list page:
/// `{base}/suppression-rules`.
pub fn suppression_rules_url(base: &str) -> String {
    format!("{}/suppression-rules", trim_base(base))
}

/// Build the console URL for a case: `{base}/cases?id={urlencoded id}`.
///
/// No public doc names the exact query parameter, but this is confirmed
/// directly against the console frontend source
/// (`coralogix/cx-web-workspace`): `SELECTED_CASE_QUERY_PARAM = 'id'` in
/// `libs/cases/.../cases-query-params.constants.ts`, used by
/// `insights-incidents-link.service.ts` to build `/cases?id=<caseId>` links.
pub fn case_url(base: &str, id: &str) -> String {
    let encoded: String = form_urlencoded::byte_serialize(id.as_bytes()).collect();
    format!("{}/cases?id={encoded}", trim_base(base))
}

/// Build the console URL for a saved Explore view: `{base}/explore?viewId={id}`.
///
/// `cx views` manages the same "saved view" entity referenced by Explore's
/// documented `viewId` deep-link parameter (both are backed by the
/// `data-exploration/views` API namespace) - see "Deep links and URL
/// parameters", <https://coralogix.com/docs/user-guides/data_exploration/deep-links/>.
pub fn view_url(base: &str, id: &str) -> String {
    let encoded: String = form_urlencoded::byte_serialize(id.as_bytes()).collect();
    format!("{}/explore?viewId={encoded}", trim_base(base))
}

/// Build the console URL for the Explore page: `{base}/explore`.
///
/// Not a dedicated "browse saved views" screen - saved views are picked from
/// an in-page list, not a distinct URL - but this is the correct link for
/// the views domain with no view id known.
pub fn views_url(base: &str) -> String {
    format!("{}/explore", trim_base(base))
}

/// Build the console URL for an E2M (Events2Metrics) definition:
/// `{base}/tco/metrics/{id}`.
pub fn e2m_url(base: &str, id: &str) -> String {
    format!("{}/tco/metrics/{id}", trim_base(base))
}

/// Build the console URL for the E2M definitions list page:
/// `{base}/tco/metrics`.
pub fn e2m_definitions_url(base: &str) -> String {
    format!("{}/tco/metrics", trim_base(base))
}

/// Build the console URL for an SLO: `{base}/slo/{id}/overview`.
pub fn slo_url(base: &str, id: &str) -> String {
    format!("{}/slo/{id}/overview", trim_base(base))
}

/// Build the console URL for the SLOs list page: `{base}/slo`.
pub fn slos_url(base: &str) -> String {
    format!("{}/slo", trim_base(base))
}

/// Build the console URL for the notification connectors list page:
/// `{base}/notification-center/connectors`.
pub fn notification_connectors_url(base: &str) -> String {
    format!("{}/notification-center/connectors", trim_base(base))
}

/// Build the console URL for a notification connector:
/// `{base}/notification-center/connectors?id={urlencoded id}`.
pub fn notification_connector_url(base: &str, id: &str) -> String {
    let encoded: String = form_urlencoded::byte_serialize(id.as_bytes()).collect();
    format!(
        "{}/notification-center/connectors?id={encoded}",
        trim_base(base)
    )
}

/// Build the console URL for a notification router:
/// `{base}/notification-center/routers?id={urlencoded id}`.
pub fn notification_router_url(base: &str, id: &str) -> String {
    let encoded: String = form_urlencoded::byte_serialize(id.as_bytes()).collect();
    format!(
        "{}/notification-center/routers?id={encoded}",
        trim_base(base)
    )
}

/// Build the console URL for the notification routers list page:
/// `{base}/notification-center/routers`.
pub fn notification_routers_url(base: &str) -> String {
    format!("{}/notification-center/routers", trim_base(base))
}

/// Build the console URL for an IAM role:
/// `{base}/settings/roles?selectedRoleId={urlencoded id}`.
pub fn iam_role_url(base: &str, id: &str) -> String {
    let encoded: String = form_urlencoded::byte_serialize(id.as_bytes()).collect();
    format!(
        "{}/settings/roles?selectedRoleId={encoded}",
        trim_base(base)
    )
}

/// Build the console URL for an IAM scope:
/// `{base}/settings/scopes?selectedScopeId={urlencoded id}`.
pub fn iam_scope_url(base: &str, id: &str) -> String {
    let encoded: String = form_urlencoded::byte_serialize(id.as_bytes()).collect();
    format!(
        "{}/settings/scopes?selectedScopeId={encoded}",
        trim_base(base)
    )
}

/// Build the console URL for the IAM scopes list page:
/// `{base}/settings/scopes`.
pub fn iam_scopes_url(base: &str) -> String {
    format!("{}/settings/scopes", trim_base(base))
}

/// Build the console URL for an IAM group:
/// `{base}/settings/account/groups?selectedGroupId={urlencoded id}`.
pub fn iam_group_url(base: &str, id: &str) -> String {
    let encoded: String = form_urlencoded::byte_serialize(id.as_bytes()).collect();
    format!(
        "{}/settings/account/groups?selectedGroupId={encoded}",
        trim_base(base)
    )
}

/// Build the console URL for the IAM team groups list page:
/// `{base}/settings/account/groups`.
pub fn iam_groups_url(base: &str) -> String {
    format!("{}/settings/account/groups", trim_base(base))
}

/// Build the console URL for the Usage page: `{base}/settings/datausage`.
///
/// Static, per-team page - no per-entity ID. `cx usage` is read-only
/// reporting, but a real console page exists for it, so it still earns a
/// link (per reviewer feedback: "an entity was created" was never the rule).
pub fn usage_url(base: &str) -> String {
    format!("{}/settings/datausage", trim_base(base))
}

/// Build the console URL for the TCO policies page: `{base}/tco-policies`.
pub fn tco_url(base: &str) -> String {
    format!("{}/tco-policies", trim_base(base))
}

/// Build the console URL for the Enrichments page: `{base}/enrichments`.
pub fn enrichments_url(base: &str) -> String {
    format!("{}/enrichments", trim_base(base))
}

/// Build the console URL for the Integrations list page:
/// `{base}/extensions/integrations`.
pub fn integrations_url(base: &str) -> String {
    format!("{}/extensions/integrations", trim_base(base))
}

/// Build the console URL for the Outgoing Webhooks list page:
/// `{base}/extensions/all-outbound-webhooks`.
pub fn webhooks_url(base: &str) -> String {
    format!("{}/extensions/all-outbound-webhooks", trim_base(base))
}

/// Build the console URL for the IAM API keys settings page:
/// `{base}/settings/api-keys`.
pub fn iam_api_keys_url(base: &str) -> String {
    format!("{}/settings/api-keys", trim_base(base))
}

/// Build the console URL for the IAM users (team members) settings page:
/// `{base}/settings/team/members`.
pub fn iam_users_url(base: &str) -> String {
    format!("{}/settings/team/members", trim_base(base))
}

/// Build the console URL for the IAM IP access settings page:
/// `{base}/settings/login-access-policies`.
pub fn iam_ip_access_url(base: &str) -> String {
    format!("{}/settings/login-access-policies", trim_base(base))
}

/// Build the console URL for the AI Center application catalog page:
/// `{base}/ai-center/ai-apps/application-catalog`.
pub fn ai_center_applications_url(base: &str) -> String {
    format!("{}/ai-center/ai-apps/application-catalog", trim_base(base))
}

/// Build the console URL for a single AI Center application:
/// `{base}/ai-center/ai-apps/application-catalog/application-drilldown?application={app}&subsystem={sub}`.
///
/// The application is identified by the `application` and `subsystem` query
/// params (there is no path-param route for a single application in the
/// console) - see `CXAiApplicationQueryParams` in
/// `libs/ai-center/root/src/lib/utils.ts`.
pub fn ai_center_application_url(base: &str, application: &str, subsystem: &str) -> String {
    format!(
        "{}/ai-center/ai-apps/application-catalog/application-drilldown?{}",
        trim_base(base),
        ai_center_application_query(application, subsystem)
    )
}

/// Build the console URL for the AI Center evaluation (policy) catalog page:
/// `{base}/ai-center/ai-apps/policy-catalog`.
pub fn ai_center_evaluations_url(base: &str) -> String {
    format!("{}/ai-center/ai-apps/policy-catalog", trim_base(base))
}

/// Build the console URL for one application's configured evaluations:
/// `{base}/ai-center/ai-apps/application-catalog/policy-configuration?application={app}&subsystem={sub}`.
pub fn ai_center_application_evaluations_url(
    base: &str,
    application: &str,
    subsystem: &str,
) -> String {
    format!(
        "{}/ai-center/ai-apps/application-catalog/policy-configuration?{}",
        trim_base(base),
        ai_center_application_query(application, subsystem)
    )
}

fn ai_center_application_query(application: &str, subsystem: &str) -> String {
    let app: String = form_urlencoded::byte_serialize(application.as_bytes()).collect();
    let sub: String = form_urlencoded::byte_serialize(subsystem.as_bytes()).collect();
    format!("application={app}&subsystem={sub}")
}

/// Build the console URL for the Olly AI assistant page: `{base}/olly`.
pub fn olly_url(base: &str) -> String {
    format!("{}/olly", trim_base(base))
}

/// Build the console URL for a specific Olly chat: `{base}/olly/chat/{chat_id}`.
pub fn olly_chat_url(base: &str, chat_id: &str) -> String {
    format!("{}/olly/chat/{}", trim_base(base), chat_id)
}

/// Build the console URL for the Olly Model Restrictions page:
/// `{base}/olly/usage-management/model-restrictions`.
pub fn olly_model_restrictions_url(base: &str) -> String {
    format!(
        "{}/olly/usage-management/model-restrictions",
        trim_base(base)
    )
}

/// Build the console URL for an Explore query with a fixed time range:
/// `{base}/explore?query=..&queryType=..&datasets=..&from={ms}&to={ms}&page=logs`.
pub fn explore_query_url(
    base: &str,
    query: &str,
    language: &str,
    dataset: &str,
    from_ms: i64,
    to_ms: i64,
) -> String {
    let q: String = form_urlencoded::byte_serialize(query.as_bytes()).collect();
    let ds: String = form_urlencoded::byte_serialize(dataset.as_bytes()).collect();
    format!(
        "{}/explore?query={q}&queryType={language}&datasets={ds}&from={from_ms}&to={to_ms}&page=logs",
        trim_base(base)
    )
}

/// Build the console URL that opens one trace in the Explore tracing drilldown.
// Same as cx-web-workspace buildExploreTraceDrilldownUrl, libs/ai-center/root/src/lib/cxai-span-dialog/cxai-span-dialog.utils.ts:44
pub fn trace_url(base: &str, trace_id: &str, start_us: u64, end_us: u64) -> String {
    let drilldown = form_urlencoded::Serializer::new(String::new())
        .append_pair("tdd_referrerPageName", "Explore")
        .append_pair("tdd_start", &start_us.to_string())
        .append_pair("tdd_end", &end_us.to_string())
        .append_pair("tdd_traceId", trace_id)
        .append_pair("tdd_viewType", "gantt")
        .append_pair("tdd_selectedLogicalLayerServiceType", "0")
        .append_pair("tdd_graphView", "1")
        .append_pair("isTracingSidebarOpened", "true")
        .finish();
    format!(
        "{}/explore?dataset=spans&from={}&to={}&{drilldown}",
        trim_base(base),
        start_us / 1000,
        end_us / 1000
    )
}

/// Build the console URL for the Metrics Explorer with a PromQL query and range.
pub fn metrics_explorer_url(base: &str, promql: &str, from_ms: i64, to_ms: i64) -> String {
    let q: String = form_urlencoded::byte_serialize(promql.as_bytes()).collect();
    format!(
        "{}/explore/metrics?query={q}&from={from_ms}&to={to_ms}",
        trim_base(base)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trace_url_opens_the_explore_trace_drilldown() {
        assert_eq!(
            trace_url(
                "https://team.example.com/",
                "204e20e9",
                1_000_500,
                2_000_900
            ),
            "https://team.example.com/explore?dataset=spans&from=1000&to=2000\
             &tdd_referrerPageName=Explore&tdd_start=1000500&tdd_end=2000900&tdd_traceId=204e20e9\
             &tdd_viewType=gantt&tdd_selectedLogicalLayerServiceType=0&tdd_graphView=1\
             &isTracingSidebarOpened=true"
        );
    }

    #[test]
    fn explore_query_url_encodes_query() {
        let url = explore_query_url(
            "https://x.app.eu1.coralogix.com/",
            "source logs | filter $m.severity == ERROR",
            "dataprime",
            "default/logs",
            1,
            2,
        );
        assert!(url.starts_with("https://x.app.eu1.coralogix.com/explore?query=source+logs+%7C"));
        assert!(url.contains("queryType=dataprime&datasets=default%2Flogs&from=1&to=2"));
        assert!(!url.contains(' ') && !url.contains('|'));
    }

    #[test]
    fn metrics_explorer_url_carries_query_and_range() {
        assert_eq!(
            metrics_explorer_url("https://b", "rate(http_requests_total[5m])", 1, 2),
            "https://b/explore/metrics?query=rate%28http_requests_total%5B5m%5D%29&from=1&to=2"
        );
    }

    #[test]
    fn dashboard_url_joins_base_and_id() {
        assert_eq!(
            dashboard_url("https://c4c.app.eu2.coralogix.com", "dash-abc123"),
            "https://c4c.app.eu2.coralogix.com/dashboards/dash-abc123"
        );
    }

    #[test]
    fn dashboard_url_trims_trailing_slash_on_base() {
        assert_eq!(
            dashboard_url("https://c4c.app.eu2.coralogix.com/", "dash-abc123"),
            "https://c4c.app.eu2.coralogix.com/dashboards/dash-abc123"
        );
    }

    #[test]
    fn dashboards_url_is_static() {
        assert_eq!(
            dashboards_url("https://c4c.app.eu2.coralogix.com"),
            "https://c4c.app.eu2.coralogix.com/dashboards"
        );
    }

    #[test]
    fn dashboards_url_trims_trailing_slash_on_base() {
        assert_eq!(
            dashboards_url("https://c4c.app.eu2.coralogix.com/"),
            "https://c4c.app.eu2.coralogix.com/dashboards"
        );
    }

    #[test]
    fn alert_url_joins_base_and_id() {
        assert_eq!(
            alert_url("https://c4c.app.eu2.coralogix.com", "alert-xyz789"),
            "https://c4c.app.eu2.coralogix.com/alerts/alert-xyz789"
        );
    }

    #[test]
    fn alert_url_trims_trailing_slash_on_base() {
        assert_eq!(
            alert_url("https://c4c.app.eu2.coralogix.com/", "alert-xyz789"),
            "https://c4c.app.eu2.coralogix.com/alerts/alert-xyz789"
        );
    }

    #[test]
    fn case_url_uses_query_param_shape() {
        assert_eq!(
            case_url("https://c4c.app.eu2.coralogix.com", "case-777"),
            "https://c4c.app.eu2.coralogix.com/cases?id=case-777"
        );
    }

    #[test]
    fn case_url_percent_encodes_id() {
        // Case readable IDs / raw IDs could contain characters that need
        // encoding in a query string (e.g. spaces, '&', '#').
        assert_eq!(
            case_url("https://c4c.app.eu2.coralogix.com", "case #1 & 2"),
            "https://c4c.app.eu2.coralogix.com/cases?id=case+%231+%26+2"
        );
    }

    #[test]
    fn case_url_trims_trailing_slash_on_base() {
        assert_eq!(
            case_url("https://c4c.app.eu2.coralogix.com/", "case-777"),
            "https://c4c.app.eu2.coralogix.com/cases?id=case-777"
        );
    }

    #[test]
    fn view_url_joins_base_and_id() {
        assert_eq!(
            view_url("https://c4c.app.eu2.coralogix.com", "view-123"),
            "https://c4c.app.eu2.coralogix.com/explore?viewId=view-123"
        );
    }

    #[test]
    fn view_url_percent_encodes_id() {
        assert_eq!(
            view_url("https://c4c.app.eu2.coralogix.com", "view #1"),
            "https://c4c.app.eu2.coralogix.com/explore?viewId=view+%231"
        );
    }

    #[test]
    fn view_url_trims_trailing_slash_on_base() {
        assert_eq!(
            view_url("https://c4c.app.eu2.coralogix.com/", "view-123"),
            "https://c4c.app.eu2.coralogix.com/explore?viewId=view-123"
        );
    }

    #[test]
    fn views_url_is_static() {
        assert_eq!(
            views_url("https://c4c.app.eu2.coralogix.com"),
            "https://c4c.app.eu2.coralogix.com/explore"
        );
    }

    #[test]
    fn views_url_trims_trailing_slash_on_base() {
        assert_eq!(
            views_url("https://c4c.app.eu2.coralogix.com/"),
            "https://c4c.app.eu2.coralogix.com/explore"
        );
    }

    #[test]
    fn no_double_slash_when_base_has_trailing_slash() {
        let url = dashboard_url("https://c4c.app.eu2.coralogix.com/", "abc");
        assert!(!url.contains("//dashboards"));
    }

    #[test]
    fn e2m_url_joins_base_and_id() {
        assert_eq!(
            e2m_url("https://c4c.app.eu2.coralogix.com", "e2m-123"),
            "https://c4c.app.eu2.coralogix.com/tco/metrics/e2m-123"
        );
    }

    #[test]
    fn e2m_url_trims_trailing_slash_on_base() {
        assert_eq!(
            e2m_url("https://c4c.app.eu2.coralogix.com/", "e2m-123"),
            "https://c4c.app.eu2.coralogix.com/tco/metrics/e2m-123"
        );
    }

    #[test]
    fn e2m_definitions_url_is_static() {
        assert_eq!(
            e2m_definitions_url("https://c4c.app.eu2.coralogix.com"),
            "https://c4c.app.eu2.coralogix.com/tco/metrics"
        );
    }

    #[test]
    fn e2m_definitions_url_trims_trailing_slash_on_base() {
        assert_eq!(
            e2m_definitions_url("https://c4c.app.eu2.coralogix.com/"),
            "https://c4c.app.eu2.coralogix.com/tco/metrics"
        );
    }

    #[test]
    fn slo_url_joins_base_and_id() {
        assert_eq!(
            slo_url("https://c4c.app.eu2.coralogix.com", "slo-abc"),
            "https://c4c.app.eu2.coralogix.com/slo/slo-abc/overview"
        );
    }

    #[test]
    fn slo_url_trims_trailing_slash_on_base() {
        assert_eq!(
            slo_url("https://c4c.app.eu2.coralogix.com/", "slo-abc"),
            "https://c4c.app.eu2.coralogix.com/slo/slo-abc/overview"
        );
    }

    #[test]
    fn slos_url_is_static() {
        assert_eq!(
            slos_url("https://c4c.app.eu2.coralogix.com"),
            "https://c4c.app.eu2.coralogix.com/slo"
        );
    }

    #[test]
    fn slos_url_trims_trailing_slash_on_base() {
        assert_eq!(
            slos_url("https://c4c.app.eu2.coralogix.com/"),
            "https://c4c.app.eu2.coralogix.com/slo"
        );
    }

    #[test]
    fn notification_connectors_url_is_static() {
        assert_eq!(
            notification_connectors_url("https://c4c.app.eu2.coralogix.com"),
            "https://c4c.app.eu2.coralogix.com/notification-center/connectors"
        );
    }

    #[test]
    fn notification_connectors_url_trims_trailing_slash_on_base() {
        assert_eq!(
            notification_connectors_url("https://c4c.app.eu2.coralogix.com/"),
            "https://c4c.app.eu2.coralogix.com/notification-center/connectors"
        );
    }

    #[test]
    fn notification_connector_url_uses_query_param_shape() {
        assert_eq!(
            notification_connector_url("https://c4c.app.eu2.coralogix.com", "conn-1"),
            "https://c4c.app.eu2.coralogix.com/notification-center/connectors?id=conn-1"
        );
    }

    #[test]
    fn notification_connector_url_trims_trailing_slash_on_base() {
        assert_eq!(
            notification_connector_url("https://c4c.app.eu2.coralogix.com/", "conn-1"),
            "https://c4c.app.eu2.coralogix.com/notification-center/connectors?id=conn-1"
        );
    }

    #[test]
    fn notification_router_url_uses_query_param_shape() {
        assert_eq!(
            notification_router_url("https://c4c.app.eu2.coralogix.com", "router-1"),
            "https://c4c.app.eu2.coralogix.com/notification-center/routers?id=router-1"
        );
    }

    #[test]
    fn notification_router_url_trims_trailing_slash_on_base() {
        assert_eq!(
            notification_router_url("https://c4c.app.eu2.coralogix.com/", "router-1"),
            "https://c4c.app.eu2.coralogix.com/notification-center/routers?id=router-1"
        );
    }

    #[test]
    fn notification_routers_url_is_static() {
        assert_eq!(
            notification_routers_url("https://c4c.app.eu2.coralogix.com"),
            "https://c4c.app.eu2.coralogix.com/notification-center/routers"
        );
    }

    #[test]
    fn notification_routers_url_trims_trailing_slash_on_base() {
        assert_eq!(
            notification_routers_url("https://c4c.app.eu2.coralogix.com/"),
            "https://c4c.app.eu2.coralogix.com/notification-center/routers"
        );
    }

    #[test]
    fn iam_role_url_uses_query_param_shape() {
        assert_eq!(
            iam_role_url("https://c4c.app.eu2.coralogix.com", "42"),
            "https://c4c.app.eu2.coralogix.com/settings/roles?selectedRoleId=42"
        );
    }

    #[test]
    fn iam_role_url_trims_trailing_slash_on_base() {
        assert_eq!(
            iam_role_url("https://c4c.app.eu2.coralogix.com/", "42"),
            "https://c4c.app.eu2.coralogix.com/settings/roles?selectedRoleId=42"
        );
    }

    #[test]
    fn iam_scope_url_uses_query_param_shape() {
        assert_eq!(
            iam_scope_url("https://c4c.app.eu2.coralogix.com", "scope-1"),
            "https://c4c.app.eu2.coralogix.com/settings/scopes?selectedScopeId=scope-1"
        );
    }

    #[test]
    fn iam_scope_url_trims_trailing_slash_on_base() {
        assert_eq!(
            iam_scope_url("https://c4c.app.eu2.coralogix.com/", "scope-1"),
            "https://c4c.app.eu2.coralogix.com/settings/scopes?selectedScopeId=scope-1"
        );
    }

    #[test]
    fn iam_scopes_url_is_static() {
        assert_eq!(
            iam_scopes_url("https://c4c.app.eu2.coralogix.com"),
            "https://c4c.app.eu2.coralogix.com/settings/scopes"
        );
    }

    #[test]
    fn iam_scopes_url_trims_trailing_slash_on_base() {
        assert_eq!(
            iam_scopes_url("https://c4c.app.eu2.coralogix.com/"),
            "https://c4c.app.eu2.coralogix.com/settings/scopes"
        );
    }

    #[test]
    fn iam_group_url_uses_query_param_shape() {
        assert_eq!(
            iam_group_url("https://c4c.app.eu2.coralogix.com", "7"),
            "https://c4c.app.eu2.coralogix.com/settings/account/groups?selectedGroupId=7"
        );
    }

    #[test]
    fn iam_group_url_trims_trailing_slash_on_base() {
        assert_eq!(
            iam_group_url("https://c4c.app.eu2.coralogix.com/", "7"),
            "https://c4c.app.eu2.coralogix.com/settings/account/groups?selectedGroupId=7"
        );
    }

    #[test]
    fn iam_groups_url_is_static() {
        assert_eq!(
            iam_groups_url("https://c4c.app.eu2.coralogix.com"),
            "https://c4c.app.eu2.coralogix.com/settings/account/groups"
        );
    }

    #[test]
    fn iam_groups_url_trims_trailing_slash_on_base() {
        assert_eq!(
            iam_groups_url("https://c4c.app.eu2.coralogix.com/"),
            "https://c4c.app.eu2.coralogix.com/settings/account/groups"
        );
    }

    #[test]
    fn id_from_json_reads_string_id() {
        let val = serde_json::json!({"id": "abc-123"});
        assert_eq!(id_from_json(&val), Some("abc-123".to_string()));
    }

    #[test]
    fn id_from_json_reads_numeric_id() {
        let val = serde_json::json!({"id": 42});
        assert_eq!(id_from_json(&val), Some("42".to_string()));
    }

    #[test]
    fn id_from_json_returns_none_when_missing() {
        let val = serde_json::json!({"name": "no id here"});
        assert_eq!(id_from_json(&val), None);
    }

    #[test]
    fn usage_url_is_static() {
        assert_eq!(
            usage_url("https://c4c.app.eu2.coralogix.com"),
            "https://c4c.app.eu2.coralogix.com/settings/datausage"
        );
    }

    #[test]
    fn usage_url_trims_trailing_slash_on_base() {
        assert_eq!(
            usage_url("https://c4c.app.eu2.coralogix.com/"),
            "https://c4c.app.eu2.coralogix.com/settings/datausage"
        );
    }

    #[test]
    fn tco_url_is_static() {
        assert_eq!(
            tco_url("https://c4c.app.eu2.coralogix.com"),
            "https://c4c.app.eu2.coralogix.com/tco-policies"
        );
    }

    #[test]
    fn enrichments_url_is_static() {
        assert_eq!(
            enrichments_url("https://c4c.app.eu2.coralogix.com"),
            "https://c4c.app.eu2.coralogix.com/enrichments"
        );
    }

    #[test]
    fn integrations_url_is_static() {
        assert_eq!(
            integrations_url("https://c4c.app.eu2.coralogix.com"),
            "https://c4c.app.eu2.coralogix.com/extensions/integrations"
        );
    }

    #[test]
    fn webhooks_url_is_static() {
        assert_eq!(
            webhooks_url("https://c4c.app.eu2.coralogix.com"),
            "https://c4c.app.eu2.coralogix.com/extensions/all-outbound-webhooks"
        );
    }

    #[test]
    fn iam_api_keys_url_is_static() {
        assert_eq!(
            iam_api_keys_url("https://c4c.app.eu2.coralogix.com"),
            "https://c4c.app.eu2.coralogix.com/settings/api-keys"
        );
    }

    #[test]
    fn iam_users_url_is_static() {
        assert_eq!(
            iam_users_url("https://c4c.app.eu2.coralogix.com"),
            "https://c4c.app.eu2.coralogix.com/settings/team/members"
        );
    }

    #[test]
    fn iam_ip_access_url_is_static() {
        assert_eq!(
            iam_ip_access_url("https://c4c.app.eu2.coralogix.com"),
            "https://c4c.app.eu2.coralogix.com/settings/login-access-policies"
        );
    }

    #[test]
    fn ai_center_applications_url_is_static() {
        assert_eq!(
            ai_center_applications_url("https://c4c.app.eu2.coralogix.com"),
            "https://c4c.app.eu2.coralogix.com/ai-center/ai-apps/application-catalog"
        );
    }

    #[test]
    fn ai_center_application_url_uses_query_params() {
        assert_eq!(
            ai_center_application_url("https://c4c.app.eu2.coralogix.com", "checkout", "payments"),
            "https://c4c.app.eu2.coralogix.com/ai-center/ai-apps/application-catalog/application-drilldown?application=checkout&subsystem=payments"
        );
    }

    #[test]
    fn ai_center_application_url_percent_encodes_params() {
        assert_eq!(
            ai_center_application_url("https://c4c.app.eu2.coralogix.com", "my app", "sub & sys"),
            "https://c4c.app.eu2.coralogix.com/ai-center/ai-apps/application-catalog/application-drilldown?application=my+app&subsystem=sub+%26+sys"
        );
    }

    #[test]
    fn ai_center_application_url_trims_trailing_slash_on_base() {
        assert_eq!(
            ai_center_application_url("https://c4c.app.eu2.coralogix.com/", "checkout", "payments"),
            "https://c4c.app.eu2.coralogix.com/ai-center/ai-apps/application-catalog/application-drilldown?application=checkout&subsystem=payments"
        );
    }

    #[test]
    fn ai_center_evaluations_url_is_static() {
        assert_eq!(
            ai_center_evaluations_url("https://c4c.app.eu2.coralogix.com"),
            "https://c4c.app.eu2.coralogix.com/ai-center/ai-apps/policy-catalog"
        );
    }

    #[test]
    fn ai_center_application_evaluations_url_uses_query_params() {
        assert_eq!(
            ai_center_application_evaluations_url(
                "https://c4c.app.eu2.coralogix.com/",
                "my app",
                "sub & sys"
            ),
            "https://c4c.app.eu2.coralogix.com/ai-center/ai-apps/application-catalog/policy-configuration?application=my+app&subsystem=sub+%26+sys"
        );
    }

    #[test]
    fn olly_url_is_static() {
        assert_eq!(
            olly_url("https://c4c.app.eu2.coralogix.com"),
            "https://c4c.app.eu2.coralogix.com/olly"
        );
    }

    #[test]
    fn olly_chat_url_includes_chat_id() {
        assert_eq!(
            olly_chat_url(
                "https://c4c.app.eu2.coralogix.com",
                "1a58088c-aff2-46aa-b5b5-f6e109d7bc3f"
            ),
            "https://c4c.app.eu2.coralogix.com/olly/chat/1a58088c-aff2-46aa-b5b5-f6e109d7bc3f"
        );
    }

    #[test]
    fn olly_model_restrictions_url_points_at_the_page() {
        assert_eq!(
            olly_model_restrictions_url("https://c4c.app.eu2.coralogix.com/"),
            "https://c4c.app.eu2.coralogix.com/olly/usage-management/model-restrictions"
        );
    }

    #[test]
    fn static_urls_trim_trailing_slash_on_base() {
        assert_eq!(
            tco_url("https://c4c.app.eu2.coralogix.com/"),
            "https://c4c.app.eu2.coralogix.com/tco-policies"
        );
        assert_eq!(
            olly_url("https://c4c.app.eu2.coralogix.com/"),
            "https://c4c.app.eu2.coralogix.com/olly"
        );
    }
}
