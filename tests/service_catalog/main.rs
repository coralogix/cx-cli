#[path = "../common/mod.rs"]
mod common;

use serde_json::json;
use wiremock::matchers::{body_json, body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use coralogix_cli::commands::service_catalog::{
    normalize_insight_types, run_archive_insight_types, run_data, run_entities, run_entity_data,
    run_entity_insight_drilldown, run_entity_insights, run_entity_types, run_facets,
    run_insight_drilldown, run_insights, run_schema, DataControls, InsightSelectionInput,
    PopulationFilterArgs,
};
use coralogix_cli::config::OutputFormat;

const BASE: &str = "/v2/entities";

fn entity_types_body() -> serde_json::Value {
    json!({
        "entityTypes": [
            {
                "type": "ENTITY_TYPE_SERVICE",
                "id": "service",
                "displayName": "Service",
                "description": "APM services"
            }
        ]
    })
}

#[tokio::test]
async fn entity_types_returns_mappings_from_mock() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path(BASE))
        .respond_with(ResponseTemplate::new(200).set_body_json(entity_types_body()))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    run_entity_types(&targets, OutputFormat::Json)
        .await
        .expect("run_entity_types should succeed");
}

#[tokio::test]
async fn entity_types_merges_multiple_profiles() {
    let server_a = MockServer::start().await;
    let server_b = MockServer::start().await;

    for server in [&server_a, &server_b] {
        Mock::given(method("GET"))
            .and(path(BASE))
            .respond_with(ResponseTemplate::new(200).set_body_json(entity_types_body()))
            .expect(1)
            .mount(server)
            .await;
    }

    let targets = vec![
        common::test_target("profile-a", &server_a.uri()),
        common::test_target("profile-b", &server_b.uri()),
    ];

    run_entity_types(&targets, OutputFormat::Json)
        .await
        .expect("run_entity_types should merge both profiles");
}

#[tokio::test]
async fn entity_types_tolerates_one_failing_profile() {
    let server_ok = MockServer::start().await;
    let server_err = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path(BASE))
        .respond_with(ResponseTemplate::new(200).set_body_json(entity_types_body()))
        .expect(1)
        .mount(&server_ok)
        .await;

    Mock::given(method("GET"))
        .and(path(BASE))
        .respond_with(
            ResponseTemplate::new(500).set_body_json(json!({ "message": "backend exploded" })),
        )
        .expect(1)
        .mount(&server_err)
        .await;

    let targets = vec![
        common::test_target("profile-ok", &server_ok.uri()),
        common::test_target("profile-err", &server_err.uri()),
    ];

    run_entity_types(&targets, OutputFormat::Json)
        .await
        .expect("one failing profile should be non-fatal");
}

#[tokio::test]
async fn entity_types_errors_when_all_profiles_fail() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path(BASE))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({ "message": "boom" })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    let result = run_entity_types(&targets, OutputFormat::Json).await;
    assert!(result.is_err(), "all profiles failing should be an error");
}

#[tokio::test]
async fn all_output_formats_render_entity_types() {
    for format in [OutputFormat::Text, OutputFormat::Json, OutputFormat::Toon] {
        let server = MockServer::start().await;

        Mock::given(method("GET"))
            .and(path(BASE))
            .respond_with(ResponseTemplate::new(200).set_body_json(entity_types_body()))
            .expect(1)
            .mount(&server)
            .await;

        let targets = vec![common::test_target("test-profile", &server.uri())];

        run_entity_types(&targets, format)
            .await
            .unwrap_or_else(|e| panic!("run_entity_types should render {format:?}: {e:#}"));
    }
}

#[tokio::test]
async fn schema_hits_the_normalized_entity_type_path() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path(format!("{BASE}/ENTITY_TYPE_SERVICE/metadata")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "entityId": "service",
            "displayName": "Service",
            "columns": [{ "id": "latency_p99", "displayName": "P99 Latency" }],
            "groupByLimit": 3
        })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    run_schema(&targets, "service", OutputFormat::Json)
        .await
        .expect("run_schema should hit the normalized path");
}

#[tokio::test]
async fn schema_accepts_hyphenated_short_entity_type() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path(format!("{BASE}/ENTITY_TYPE_K8S_POD/metadata")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "entityId": "k8s_pod" })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    run_schema(&targets, "k8s-pod", OutputFormat::Json)
        .await
        .expect("run_schema should normalize k8s-pod");
}

#[tokio::test]
async fn schema_rejects_unknown_entity_type_before_any_request() {
    let server = MockServer::start().await;
    // No mocks mounted: an invalid entity type must fail client-side without HTTP.

    let targets = vec![common::test_target("test-profile", &server.uri())];

    let err = run_schema(&targets, "pod", OutputFormat::Json)
        .await
        .expect_err("unknown entity type should error");
    assert!(err.to_string().contains("unknown entity type 'pod'"));
    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}

#[tokio::test]
async fn entities_lists_known_entities() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path(format!("{BASE}/ENTITY_TYPE_SERVICE")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "entities": [
                {
                    "name": "checkout",
                    "system": "kubernetes",
                    "lastSeen": "2026-07-01T00:00:00Z",
                    "environments": [{ "name": "prod", "lastSeen": "2026-07-01T00:00:00Z" }]
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    run_entities(&targets, "service", OutputFormat::Json)
        .await
        .expect("run_entities should succeed");
}

#[tokio::test]
async fn entities_handles_empty_response() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path(format!("{BASE}/ENTITY_TYPE_SERVICE")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "entities": [] })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    run_entities(&targets, "service", OutputFormat::Text)
        .await
        .expect("empty entities response should succeed in text mode");
}

#[tokio::test]
async fn data_posts_the_expected_body_and_flattens_table_rows() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path(format!("{BASE}/ENTITY_TYPE_SERVICE/data")))
        .and(body_json(json!({
            "timeRange": { "start": 1000, "end": 2000 },
            "dataAggregationType": "DATA_AGGREGATION_TYPE_TABLE",
            "columns": [{ "columnId": "latency_p99" }],
            "groupBy": [],
            "filters": [{ "labelName": "environment", "labelValues": ["prod"] }],
            "pagination": { "pageSize": 5 },
            "sortBy": [{ "columnId": "latency_p99", "order": "SORT_ORDER_DESCENDING" }]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "table": {
                "rows": [
                    {
                        "identity": { "name": "checkout" },
                        "values": { "latency_p99": { "value": { "metric": 42.5 } } }
                    }
                ],
                "columns": [{ "id": "latency_p99" }]
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    run_data(
        &targets,
        "service",
        "1970-01-01T00:16:40Z",
        "1970-01-01T00:33:20Z",
        &["latency_p99".to_string()],
        &[],
        &["environment=prod".to_string()],
        &PopulationFilterArgs::default(),
        &[],
        None,
        "table",
        &DataControls {
            page_size: Some(5),
            sort_column: Some("latency_p99"),
            sort_order: Some("desc"),
            ..DataControls::default()
        },
        OutputFormat::Json,
    )
    .await
    .expect("run_data should send the expected body and flatten the response");
}

/// One page of a ranked table: `--page-index` and `--name-search` reach the body,
/// and every format renders the page with its `totalRowCount`.
#[tokio::test]
async fn data_posts_pagination_and_name_search_and_renders_the_page() {
    for format in [OutputFormat::Text, OutputFormat::Json, OutputFormat::Toon] {
        let server = MockServer::start().await;

        Mock::given(method("POST"))
            .and(path(format!("{BASE}/ENTITY_TYPE_OPERATION/data")))
            .and(body_json(json!({
                "timeRange": { "start": 1000, "end": 2000 },
                "dataAggregationType": "DATA_AGGREGATION_TYPE_TABLE",
                "columns": [{ "columnId": "latency_p99" }],
                "groupBy": [],
                "filters": [],
                "pagination": { "pageSize": 2, "pageIndex": 1 },
                "sortBy": [{ "columnId": "latency_p99", "order": "SORT_ORDER_ASCENDING" }],
                "entityNameContains": "check"
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "table": {
                    "rows": [
                        {
                            "identity": { "span_name": "GET /checkout" },
                            "values": { "latency_p99": { "value": { "metric": 42.5 } } }
                        }
                    ],
                    "columns": [{ "id": "latency_p99" }],
                    "totalRowCount": 3
                }
            })))
            .expect(1)
            .mount(&server)
            .await;

        let targets = vec![common::test_target("test-profile", &server.uri())];

        run_data(
            &targets,
            "operation",
            "1970-01-01T00:16:40Z",
            "1970-01-01T00:33:20Z",
            &["latency_p99".to_string()],
            &[],
            &[],
            &PopulationFilterArgs::default(),
            &[],
            None,
            "table",
            &DataControls {
                page_size: Some(2),
                page_index: Some(1),
                sort_column: Some("latency_p99"),
                sort_order: Some("asc"),
                name_search: Some("check"),
            },
            format,
        )
        .await
        .unwrap_or_else(|e| panic!("a page should render {format:?}: {e:#}"));
    }
}

/// A page past the last one comes back empty with the total still set.
#[tokio::test]
async fn data_renders_a_page_past_the_end() {
    for format in [OutputFormat::Text, OutputFormat::Json] {
        let server = MockServer::start().await;

        Mock::given(method("POST"))
            .and(path(format!("{BASE}/ENTITY_TYPE_SERVICE/data")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "table": { "columns": [{ "id": "latency_p99" }], "totalRowCount": 74 }
            })))
            .expect(1)
            .mount(&server)
            .await;

        let targets = vec![common::test_target("test-profile", &server.uri())];

        run_data(
            &targets,
            "service",
            "now-1h",
            "now",
            &["latency_p99".to_string()],
            &[],
            &[],
            &PopulationFilterArgs::default(),
            &[],
            None,
            "table",
            &DataControls {
                page_size: Some(50),
                page_index: Some(5),
                sort_column: Some("latency_p99"),
                ..DataControls::default()
            },
            format,
        )
        .await
        .unwrap_or_else(|e| panic!("an empty page should render {format:?}: {e:#}"));
    }
}

#[tokio::test]
async fn data_rejects_table_controls_with_timeseries_aggregation_before_any_request() {
    let server = MockServer::start().await;
    // No mocks mounted: the combination must fail client-side without HTTP.

    let targets = vec![common::test_target("test-profile", &server.uri())];

    let err = run_data(
        &targets,
        "service",
        "now-1h",
        "now",
        &["latency_p99".to_string()],
        &[],
        &[],
        &PopulationFilterArgs::default(),
        &[],
        None,
        "timeseries",
        &DataControls {
            page_size: Some(5),
            ..DataControls::default()
        },
        OutputFormat::Json,
    )
    .await
    .expect_err("a page size with timeseries aggregation should error");
    assert!(err
        .to_string()
        .contains("only apply to --aggregation table"));
    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}

#[tokio::test]
async fn data_rejects_name_search_the_api_would_reject_before_any_request() {
    let server = MockServer::start().await;
    let targets = vec![common::test_target("test-profile", &server.uri())];

    for (entity_type, name_search, expected) in [
        (
            "service",
            "checkout",
            "--name-search applies to operation and transaction only",
        ),
        ("operation", "c", "--name-search must be 2-256 characters"),
    ] {
        let err = run_data(
            &targets,
            entity_type,
            "now-1h",
            "now",
            &["latency_p99".to_string()],
            &[],
            &[],
            &PopulationFilterArgs::default(),
            &[],
            None,
            "table",
            &DataControls {
                name_search: Some(name_search),
                ..DataControls::default()
            },
            OutputFormat::Json,
        )
        .await
        .expect_err("the API rejects this name search");
        assert_eq!(err.to_string(), expected);
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}

#[tokio::test]
async fn data_rejects_empty_columns_before_any_request() {
    let server = MockServer::start().await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    let err = run_data(
        &targets,
        "service",
        "now-1h",
        "now",
        &[],
        &[],
        &[],
        &PopulationFilterArgs::default(),
        &[],
        None,
        "table",
        &DataControls::default(),
        OutputFormat::Json,
    )
    .await
    .expect_err("empty --column list should error");
    assert!(err.to_string().contains("--column is required"));
    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}

#[tokio::test]
async fn data_handles_timeseries_aggregation() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path(format!("{BASE}/ENTITY_TYPE_SERVICE/data")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "timeseries": {
                "series": [{ "columnId": "latency_p99", "datapoints": [] }],
                "columns": [{ "id": "latency_p99" }],
                "totalSeriesCount": 1
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    run_data(
        &targets,
        "service",
        "now-1h",
        "now",
        &["latency_p99".to_string()],
        &[],
        &[],
        &PopulationFilterArgs::default(),
        &[],
        None,
        "timeseries",
        &DataControls::default(),
        OutputFormat::Json,
    )
    .await
    .expect("run_data should handle timeseries responses");
}

#[tokio::test]
async fn data_errors_on_malformed_column_result() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path(format!("{BASE}/ENTITY_TYPE_SERVICE/data")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "table": {
                "rows": [
                    {
                        "identity": { "name": "checkout" },
                        "values": { "latency_p99": {} }
                    }
                ],
                "columns": []
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    let err = run_data(
        &targets,
        "service",
        "now-1h",
        "now",
        &["latency_p99".to_string()],
        &[],
        &[],
        &PopulationFilterArgs::default(),
        &[],
        None,
        "table",
        &DataControls::default(),
        OutputFormat::Json,
    )
    .await
    .expect_err("a malformed column result must surface as an error, not silent data loss");
    let chain = format!("{err:#}");
    assert!(chain.contains("expected exactly one of 'value' or 'error'"));
}

/// A malformed payload from one profile must not discard another profile's
/// good rows - formatting failures follow the same partial-failure semantics
/// as HTTP failures (report to stderr, render the survivors).
#[tokio::test]
async fn data_preserves_good_profile_when_another_profile_is_malformed() {
    let server_ok = MockServer::start().await;
    let server_malformed = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path(format!("{BASE}/ENTITY_TYPE_SERVICE/data")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "table": {
                "rows": [
                    {
                        "identity": { "name": "checkout" },
                        "values": { "latency_p99": { "value": { "metric": 42.5 } } }
                    }
                ],
                "columns": [{ "id": "latency_p99" }]
            }
        })))
        .expect(1)
        .mount(&server_ok)
        .await;

    Mock::given(method("POST"))
        .and(path(format!("{BASE}/ENTITY_TYPE_SERVICE/data")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "table": {
                "rows": [
                    {
                        "identity": { "name": "checkout" },
                        "values": { "latency_p99": {} }
                    }
                ],
                "columns": []
            }
        })))
        .expect(1)
        .mount(&server_malformed)
        .await;

    let targets = vec![
        common::test_target("profile-ok", &server_ok.uri()),
        common::test_target("profile-malformed", &server_malformed.uri()),
    ];

    run_data(
        &targets,
        "service",
        "now-1h",
        "now",
        &["latency_p99".to_string()],
        &[],
        &[],
        &PopulationFilterArgs::default(),
        &[],
        None,
        "table",
        &DataControls::default(),
        OutputFormat::Json,
    )
    .await
    .expect("one profile's malformed payload must not discard another profile's good rows");
}

#[tokio::test]
async fn entity_data_posts_to_the_entity_scoped_path() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path(format!(
            "{BASE}/ENTITY_TYPE_SERVICE/data/entity/checkout"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "table": {
                "rows": [
                    {
                        "identity": { "name": "checkout" },
                        "values": { "latency_p99": { "value": { "metric": 12.0 } } }
                    }
                ],
                "columns": []
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    run_entity_data(
        &targets,
        "service",
        "checkout",
        "now-1h",
        "now",
        &["latency_p99".to_string()],
        &[],
        &[],
        None,
        "table",
        OutputFormat::Json,
    )
    .await
    .expect("run_entity_data should succeed");
}

#[tokio::test]
async fn entity_data_percent_encodes_entity_id() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path(format!(
            "{BASE}/ENTITY_TYPE_SERVICE/data/entity/checkout%2Fapi"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "table": { "rows": [], "columns": [] }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    run_entity_data(
        &targets,
        "service",
        "checkout/api",
        "now-1h",
        "now",
        &["latency_p99".to_string()],
        &[],
        &[],
        None,
        "table",
        OutputFormat::Json,
    )
    .await
    .expect("run_entity_data should percent-encode the entity id");
}

#[tokio::test]
async fn entity_data_rejects_empty_entity_id_before_any_request() {
    let server = MockServer::start().await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    let err = run_entity_data(
        &targets,
        "service",
        "  ",
        "now-1h",
        "now",
        &["latency_p99".to_string()],
        &[],
        &[],
        None,
        "table",
        OutputFormat::Json,
    )
    .await
    .expect_err("blank entity id should error");
    assert!(err.to_string().contains("entity id must not be empty"));
    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}

#[tokio::test]
async fn api_error_body_surfaces_in_message() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path(BASE))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "message": "invalid request"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    let err = run_entity_types(&targets, OutputFormat::Json)
        .await
        .expect_err("400 from the only profile should error");
    let chain = format!("{err:#}");
    assert!(chain.contains("invalid request"));
    assert!(chain.contains("profile 'test-profile' failed"));
}

// ── Insights ──────────────────────────────────────────────────────────────────

const INSIGHTS: &str = "/v2/entities/insights";

const NO_SELECTION: InsightSelectionInput<'static> = InsightSelectionInput {
    types: &[],
    categories: &[],
    excluded_types: &[],
    excluded_categories: &[],
    archived: None,
};

fn entities_insights_body() -> serde_json::Value {
    json!({
        "perEntityType": [
            {
                "entityType": "ENTITY_TYPE_SERVICE",
                "insights": [
                    {
                        "type": "INSIGHT_TYPE_LATENCY_REGRESSION",
                        "category": "INSIGHT_CATEGORY_DEPLOYMENT",
                        "title": "2 services got slower after their last deployment",
                        "behaviorCoverage": {
                            "atLeastOne": { "insightCount": 2, "totalEntities": 10, "percentage": 20 }
                        },
                        "requestKind": { "kind": "REQUEST_KIND_SERVER" },
                        "breakdowns": [
                            {
                                "dimension": "INSIGHT_DIMENSION_ENVIRONMENT",
                                "topValues": [
                                    { "value": "prod", "insightCount": 2, "totalEntities": 8, "percentage": 25 }
                                ],
                                "affectedValueCount": 1
                            }
                        ]
                    }
                ],
                "uncheckedInsights": [
                    {
                        "type": "INSIGHT_TYPE_NO_SLO",
                        "category": "INSIGHT_CATEGORY_ENABLEMENT",
                        "reason": "INSIGHT_UNCHECKED_REASON_SOURCE_UNAVAILABLE"
                    }
                ],
                "behaviorComparisonCoverage": { "eligibleChanges": 12, "compared": 10 }
            }
        ],
        "companyInsights": [
            {
                "type": "INSIGHT_TYPE_ENTITIES_LIMIT_NEAR",
                "category": "INSIGHT_CATEGORY_LIMITS",
                "title": "Close to the entities limit",
                "capUsage": { "used": 9500, "cap": 10000, "percentage": 95 }
            }
        ]
    })
}

#[tokio::test]
async fn insights_posts_the_selection_and_renders_every_format() {
    for format in [OutputFormat::Text, OutputFormat::Json, OutputFormat::Toon] {
        let server = MockServer::start().await;

        Mock::given(method("POST"))
            .and(path(INSIGHTS))
            .and(body_json(json!({
                "entityTypes": ["ENTITY_TYPE_SERVICE"],
                "filters": [{ "labelName": "deployment_environment_name", "labelValues": ["prod"] }],
                "breakdowns": ["INSIGHT_DIMENSION_ENVIRONMENT"],
                "types": [],
                "categories": ["INSIGHT_CATEGORY_DEPLOYMENT"],
                "excludedTypes": ["INSIGHT_TYPE_TRAFFIC_DROP"],
                "excludedCategories": [],
                "topValuesPerBreakdown": 5,
                "breakdownSort": "INSIGHT_BREAKDOWN_SORT_COUNT"
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(entities_insights_body()))
            .expect(1)
            .mount(&server)
            .await;

        let targets = vec![common::test_target("test-profile", &server.uri())];
        let categories = vec!["deployment".to_string()];
        let excluded_types = vec!["traffic-drop".to_string()];

        run_insights(
            &targets,
            &["service".to_string()],
            &["deployment_environment_name=prod".to_string()],
            &PopulationFilterArgs::default(),
            &InsightSelectionInput {
                types: &[],
                categories: &categories,
                excluded_types: &excluded_types,
                excluded_categories: &[],
                archived: None,
            },
            &["environment".to_string()],
            Some(5),
            Some("count"),
            format,
        )
        .await
        .unwrap_or_else(|e| panic!("run_insights should render {format:?}: {e:#}"));
    }
}

#[tokio::test]
async fn insights_tolerates_one_failing_profile() {
    let server_ok = MockServer::start().await;
    let server_err = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path(INSIGHTS))
        .respond_with(ResponseTemplate::new(200).set_body_json(entities_insights_body()))
        .expect(1)
        .mount(&server_ok)
        .await;
    Mock::given(method("POST"))
        .and(path(INSIGHTS))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({ "message": "boom" })))
        .expect(1)
        .mount(&server_err)
        .await;

    let targets = vec![
        common::test_target("profile-ok", &server_ok.uri()),
        common::test_target("profile-err", &server_err.uri()),
    ];

    run_insights(
        &targets,
        &["service".to_string()],
        &[],
        &PopulationFilterArgs::default(),
        &NO_SELECTION,
        &[],
        None,
        None,
        OutputFormat::Text,
    )
    .await
    .expect("one failing profile should be non-fatal");
}

#[tokio::test]
async fn insights_rejects_unknown_category_before_any_request() {
    let server = MockServer::start().await;
    let targets = vec![common::test_target("test-profile", &server.uri())];
    let categories = vec!["capacity".to_string()];

    let err = run_insights(
        &targets,
        &["service".to_string()],
        &[],
        &PopulationFilterArgs::default(),
        &InsightSelectionInput {
            types: &[],
            categories: &categories,
            excluded_types: &[],
            excluded_categories: &[],
            archived: None,
        },
        &[],
        None,
        None,
        OutputFormat::Json,
    )
    .await
    .expect_err("an unknown category should error");
    assert!(err.to_string().contains("unknown --category 'capacity'"));
    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}

#[tokio::test]
async fn entity_insights_posts_the_entity_identity() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path(format!("{INSIGHTS}/entity")))
        .and(body_json(json!({
            "entity": { "entityType": "ENTITY_TYPE_DATABASE", "name": "orders", "system": "postgresql" },
            "environments": ["prod"],
            "types": [],
            "categories": [],
            "excludedTypes": [],
            "excludedCategories": []
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "insights": [
                {
                    "type": "INSIGHT_TYPE_NO_OWNER",
                    "category": "INSIGHT_CATEGORY_CONFIGURATION",
                    "title": "No owner",
                    "environments": ["prod"]
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    run_entity_insights(
        &targets,
        "database",
        "orders",
        Some("postgresql"),
        &["prod".to_string()],
        &NO_SELECTION,
        None,
        None,
        OutputFormat::Text,
    )
    .await
    .expect("run_entity_insights should succeed");
}

fn archived_selection(archived: Option<&str>) -> InsightSelectionInput<'_> {
    InsightSelectionInput {
        archived,
        ..NO_SELECTION
    }
}

/// The body each `--archived` value sends: `exclude` and no flag send no
/// filter, which already hides archived types.
fn archive_filter_body(base: serde_json::Value, archive_filter: Option<&str>) -> serde_json::Value {
    let mut body = base;
    if let Some(archive_filter) = archive_filter {
        body["archiveFilter"] = json!(archive_filter);
    }
    body
}

const ARCHIVED_FLAG_CASES: &[(Option<&str>, Option<&str>)] = &[
    (None, None),
    (Some("exclude"), None),
    (Some("only"), Some("INSIGHT_ARCHIVE_FILTER_ARCHIVED_ONLY")),
    (Some("include"), Some("INSIGHT_ARCHIVE_FILTER_ALL")),
];

#[tokio::test]
async fn insights_sends_the_archive_filter_for_each_archived_value() {
    for &(archived, archive_filter) in ARCHIVED_FLAG_CASES {
        let server = MockServer::start().await;
        let expected = archive_filter_body(
            json!({
                "entityTypes": ["ENTITY_TYPE_SERVICE"],
                "filters": [],
                "breakdowns": [],
                "types": [],
                "categories": [],
                "excludedTypes": [],
                "excludedCategories": []
            }),
            archive_filter,
        );
        Mock::given(method("POST"))
            .and(path(INSIGHTS))
            .and(body_json(expected))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "archivedTypes": ["INSIGHT_TYPE_NO_SLO"]
            })))
            .expect(1)
            .mount(&server)
            .await;

        let targets = vec![common::test_target("test-profile", &server.uri())];
        run_insights(
            &targets,
            &["service".to_string()],
            &[],
            &PopulationFilterArgs::default(),
            &archived_selection(archived),
            &[],
            None,
            None,
            OutputFormat::Text,
        )
        .await
        .unwrap_or_else(|e| panic!("--archived {archived:?} should succeed: {e:#}"));
    }
}

#[tokio::test]
async fn entity_insights_sends_the_archive_filter_for_each_archived_value() {
    for &(archived, archive_filter) in ARCHIVED_FLAG_CASES {
        let server = MockServer::start().await;
        let expected = archive_filter_body(
            json!({
                "entity": { "entityType": "ENTITY_TYPE_SERVICE", "name": "checkout" },
                "environments": [],
                "types": [],
                "categories": [],
                "excludedTypes": [],
                "excludedCategories": []
            }),
            archive_filter,
        );
        Mock::given(method("POST"))
            .and(path(format!("{INSIGHTS}/entity")))
            .and(body_json(expected))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "archiveUnavailable": true
            })))
            .expect(1)
            .mount(&server)
            .await;

        let targets = vec![common::test_target("test-profile", &server.uri())];
        run_entity_insights(
            &targets,
            "service",
            "checkout",
            None,
            &[],
            &archived_selection(archived),
            None,
            None,
            OutputFormat::Text,
        )
        .await
        .unwrap_or_else(|e| panic!("--archived {archived:?} should succeed: {e:#}"));
    }
}

#[tokio::test]
async fn insights_rejects_unknown_archived_value_before_any_request() {
    let server = MockServer::start().await;
    let targets = vec![common::test_target("test-profile", &server.uri())];

    let err = run_entity_insights(
        &targets,
        "service",
        "checkout",
        None,
        &[],
        &archived_selection(Some("all")),
        None,
        None,
        OutputFormat::Json,
    )
    .await
    .expect_err("an unknown --archived value should error");
    assert!(
        err.to_string().contains("unknown --archived 'all'"),
        "got: {err}"
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}

#[tokio::test]
async fn insight_drilldown_posts_scope_sort_and_pagination() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path(format!("{INSIGHTS}/drilldown")))
        .and(body_json(json!({
            "type": "INSIGHT_TYPE_LATENCY_REGRESSION",
            "entityType": "ENTITY_TYPE_SERVICE",
            "filters": [],
            "breakdowns": [],
            "requestKind": { "kind": "REQUEST_KIND_SERVER" },
            "environmentMatch": "ENVIRONMENT_MATCH_EVERY",
            "sort": "INSIGHT_DRILLDOWN_SORT_SEVERITY",
            "sortOrder": "SORT_ORDER_DESCENDING",
            "nameSearch": "check",
            "pagination": { "pageIndex": 1, "pageSize": 20 }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "insight": { "type": "INSIGHT_TYPE_LATENCY_REGRESSION", "title": "Slower after deploy" },
            "entities": [
                {
                    "entity": { "entityType": "ENTITY_TYPE_SERVICE", "name": "checkout" },
                    "affectedEnvironmentCount": 1,
                    "environmentCount": 2,
                    "percentage": 50,
                    "affectedEnvironments": ["prod"]
                }
            ],
            "totalEntities": 21
        })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    run_insight_drilldown(
        &targets,
        "latency-regression",
        "service",
        &[],
        &PopulationFilterArgs::default(),
        Some("request-kind=server"),
        Some("every"),
        &[],
        3,
        None,
        Some("severity"),
        Some("desc"),
        Some(1),
        20,
        Some("check"),
        OutputFormat::Text,
    )
    .await
    .expect("run_insight_drilldown should succeed");
}

/// A page past the last one comes back empty with the total still set.
#[tokio::test]
async fn insight_drilldown_renders_a_page_past_the_end() {
    for format in [OutputFormat::Text, OutputFormat::Json] {
        let server = MockServer::start().await;

        Mock::given(method("POST"))
            .and(path(format!("{INSIGHTS}/drilldown")))
            .and(body_json(json!({
                "type": "INSIGHT_TYPE_NO_OWNER",
                "entityType": "ENTITY_TYPE_SERVICE",
                "filters": [],
                "breakdowns": [],
                "pagination": { "pageIndex": 5, "pageSize": 50 }
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "insight": { "type": "INSIGHT_TYPE_NO_OWNER", "title": "74 services with no owner" },
                "totalEntities": 74
            })))
            .expect(1)
            .mount(&server)
            .await;

        let targets = vec![common::test_target("test-profile", &server.uri())];

        run_insight_drilldown(
            &targets,
            "no-owner",
            "service",
            &[],
            &PopulationFilterArgs::default(),
            None,
            None,
            &[],
            3,
            None,
            None,
            None,
            Some(5),
            50,
            None,
            format,
        )
        .await
        .unwrap_or_else(|e| panic!("an empty page should render {format:?}: {e:#}"));
    }
}

#[tokio::test]
async fn insight_drilldown_rejects_entity_only_scope_before_any_request() {
    let server = MockServer::start().await;
    let targets = vec![common::test_target("test-profile", &server.uri())];

    let err = run_insight_drilldown(
        &targets,
        "operation-regression",
        "service",
        &[],
        &PopulationFilterArgs::default(),
        Some("operation=GET /cart"),
        None,
        &[],
        3,
        None,
        None,
        None,
        None,
        100,
        None,
        OutputFormat::Json,
    )
    .await
    .expect_err("operation scope belongs to entity-insight-drilldown");
    assert!(err.to_string().contains("invalid --scope"));
    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}

fn team_a_filters() -> PopulationFilterArgs {
    PopulationFilterArgs {
        owners: vec!["team-a".to_string()],
        languages: vec!["go".to_string()],
        health_statuses: vec!["critical".to_string()],
    }
}

fn team_a_filters_json() -> serde_json::Value {
    json!({
        "service": {
            "languages": ["go"],
            "healthStatuses": ["EVALUATION_STATUS_CRITICAL"]
        },
        "metadata": { "owners": ["team-a"] }
    })
}

#[tokio::test]
async fn insights_sends_structured_filters() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path(INSIGHTS))
        .and(body_json(json!({
            "entityTypes": ["ENTITY_TYPE_SERVICE"],
            "filters": [],
            "structuredFilters": team_a_filters_json(),
            "breakdowns": [],
            "types": [],
            "categories": [],
            "excludedTypes": [],
            "excludedCategories": []
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(entities_insights_body()))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_insights(
        &targets,
        &["service".to_string()],
        &[],
        &team_a_filters(),
        &NO_SELECTION,
        &[],
        None,
        None,
        OutputFormat::Json,
    )
    .await
    .expect("run_insights should send the structured filters");
}

#[tokio::test]
async fn insights_rejects_service_filters_without_the_service_type_before_any_request() {
    let server = MockServer::start().await;
    let targets = vec![common::test_target("test-profile", &server.uri())];

    let err = run_insights(
        &targets,
        &["database".to_string()],
        &[],
        &team_a_filters(),
        &NO_SELECTION,
        &[],
        None,
        None,
        OutputFormat::Json,
    )
    .await
    .expect_err("languages and health statuses filter services only");
    assert!(
        err.to_string().contains("--language filters services only"),
        "got: {err}"
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}

#[tokio::test]
async fn insight_drilldown_sends_structured_filters_and_breakdowns() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path(format!("{INSIGHTS}/drilldown")))
        .and(body_json(json!({
            "type": "INSIGHT_TYPE_NO_SLO",
            "entityType": "ENTITY_TYPE_SERVICE",
            "filters": [],
            "structuredFilters": team_a_filters_json(),
            "breakdowns": ["INSIGHT_DIMENSION_ENVIRONMENT", "INSIGHT_DIMENSION_OWNER"],
            "breakdownSort": "INSIGHT_BREAKDOWN_SORT_COUNT",
            "pagination": { "pageSize": 100 }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "insight": { "type": "INSIGHT_TYPE_NO_SLO", "title": "1 service with no SLO defined" },
            "totalEntities": 0
        })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_insight_drilldown(
        &targets,
        "no-slo",
        "service",
        &[],
        &team_a_filters(),
        None,
        None,
        &["environment".to_string(), "owner".to_string()],
        3,
        Some("count"),
        None,
        None,
        None,
        100,
        None,
        OutputFormat::Json,
    )
    .await
    .expect("run_insight_drilldown should send the filters and breakdowns");
}

#[tokio::test]
async fn insight_drilldown_rejects_unknown_breakdown_before_any_request() {
    let server = MockServer::start().await;
    let targets = vec![common::test_target("test-profile", &server.uri())];

    let err = run_insight_drilldown(
        &targets,
        "no-slo",
        "service",
        &[],
        &PopulationFilterArgs::default(),
        None,
        None,
        &["team".to_string()],
        3,
        None,
        None,
        None,
        None,
        100,
        None,
        OutputFormat::Json,
    )
    .await
    .expect_err("team is not a breakdown dimension");
    assert!(
        err.to_string().contains("unknown --breakdown 'team'"),
        "got: {err}"
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}

#[tokio::test]
async fn data_sends_every_structured_filter() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path(format!("{BASE}/ENTITY_TYPE_SERVICE/data")))
        .and(body_json(json!({
            "timeRange": { "start": 1000, "end": 2000 },
            "dataAggregationType": "DATA_AGGREGATION_TYPE_TABLE",
            "columns": [{ "columnId": "p99" }],
            "groupBy": [],
            "filters": [],
            "structuredFilters": {
                "spanKindCategory": "SPAN_KIND_CATEGORY_INCOMING",
                "service": {
                    "languages": ["go"],
                    "healthStatuses": ["EVALUATION_STATUS_CRITICAL"],
                    "sources": ["SERVICE_SOURCE_SPANS"]
                },
                "metadata": { "owners": ["team-a"] }
            }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "table": { "rows": [], "columns": [{ "id": "p99" }] }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_data(
        &targets,
        "service",
        "1970-01-01T00:16:40Z",
        "1970-01-01T00:33:20Z",
        &["p99".to_string()],
        &[],
        &[],
        &team_a_filters(),
        &["spans".to_string()],
        Some("incoming"),
        "table",
        &DataControls::default(),
        OutputFormat::Json,
    )
    .await
    .expect("run_data should send the structured filters");
}

#[tokio::test]
async fn entity_data_sends_the_span_kind() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path(format!(
            "{BASE}/ENTITY_TYPE_SERVICE/data/entity/checkout"
        )))
        .and(body_json(json!({
            "timeRange": { "start": 1000, "end": 2000 },
            "dataAggregationType": "DATA_AGGREGATION_TYPE_TABLE",
            "columns": [{ "columnId": "totalRequests" }],
            "groupBy": [],
            "filters": [],
            "structuredFilters": { "spanKindCategory": "SPAN_KIND_CATEGORY_INTERNAL" }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "table": { "rows": [], "columns": [{ "id": "totalRequests" }] }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_entity_data(
        &targets,
        "service",
        "checkout",
        "1970-01-01T00:16:40Z",
        "1970-01-01T00:33:20Z",
        &["totalRequests".to_string()],
        &[],
        &[],
        Some("internal"),
        "table",
        OutputFormat::Json,
    )
    .await
    .expect("run_entity_data should send the span kind");
}

/// Runs the `cx` binary against `server` with a throwaway profile, so the
/// flags' wiring in `main.rs` and the printed output are covered too.
fn run_cx(server: &MockServer, args: &[&str]) -> std::process::Output {
    static RUN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let home = std::env::temp_dir().join(format!(
        "cx_service_catalog_cli_test_{}_{}",
        std::process::id(),
        RUN.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let profiles_dir = home.join(".cx").join("profiles");
    std::fs::create_dir_all(&profiles_dir).unwrap();
    std::fs::write(
        profiles_dir.join("default.toml"),
        format!(
            "auth = \"api_key\"\ncredential_storage = \"file\"\napi_key = \"test-key\"\nregion = \"{}\"\n",
            server.uri()
        ),
    )
    .unwrap();
    std::fs::write(
        home.join(".cx").join("config.toml"),
        "default_profile = \"default\"\n",
    )
    .unwrap();

    let output = assert_cmd::Command::cargo_bin("cx")
        .expect("cx binary should build")
        .env("CX_HOME", &home)
        .env("NO_COLOR", "1")
        .env_remove("CX_API_KEY")
        .env_remove("CX_REGION")
        .env_remove("CX_PROFILE")
        .args(args)
        .output()
        .expect("failed to run cx");
    let _ = std::fs::remove_dir_all(&home);
    output
}

/// Through the binary, so the flags' wiring in `main.rs` is covered too.
#[tokio::test]
async fn insight_drilldown_cli_prints_the_breakdowns_in_text() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path(format!("{INSIGHTS}/drilldown")))
        .and(body_json(json!({
            "type": "INSIGHT_TYPE_NO_LOGS",
            "entityType": "ENTITY_TYPE_SERVICE",
            "filters": [],
            "structuredFilters": { "metadata": { "owners": ["team-a"] } },
            "breakdowns": ["INSIGHT_DIMENSION_ENVIRONMENT"],
            "breakdownSort": "INSIGHT_BREAKDOWN_SORT_COUNT",
            "pagination": { "pageSize": 100 }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "insight": {
                "type": "INSIGHT_TYPE_NO_LOGS",
                "title": "3 services with no logs",
                "breakdowns": [{
                    "dimension": "INSIGHT_DIMENSION_ENVIRONMENT",
                    "topValues": [
                        { "value": "prod-eu", "insightCount": 2, "totalEntities": 13, "percentage": 15.4 },
                        { "value": "prod-us", "insightCount": 1, "totalEntities": 13, "percentage": 7.7 }
                    ],
                    "affectedValueCount": 2
                }]
            },
            "entities": [{
                "entity": { "entityType": "ENTITY_TYPE_SERVICE", "name": "checkout" },
                "affectedEnvironmentCount": 2,
                "environmentCount": 10,
                "percentage": 20,
                "affectedEnvironments": ["prod-eu", "prod-us"]
            }],
            "totalEntities": 1
        })))
        .expect(1)
        .mount(&server)
        .await;

    let output = run_cx(
        &server,
        &[
            "service-catalog",
            "insight-drilldown",
            "no-logs",
            "service",
            "--owner",
            "team-a",
            "--breakdown",
            "environment",
            "--breakdown-sort",
            "count",
            "--top-values",
            "1",
            "-o",
            "text",
        ],
    );
    assert!(output.status.success(), "{output:?}");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("checkout"), "stdout: {stdout}");
    assert!(
        stdout.contains(
            "Breakdowns:\n  service no-logs\n    environment (2 values): prod-eu 2/13 (15.4%)\n"
        ),
        "stdout: {stdout}"
    );
}

#[tokio::test]
async fn entity_insight_drilldown_posts_dimension_and_scope() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path(format!("{INSIGHTS}/drilldown/entity")))
        .and(body_json(json!({
            "type": "INSIGHT_TYPE_DEPENDENCY_REGRESSION",
            "entity": { "entityType": "ENTITY_TYPE_SERVICE", "name": "checkout" },
            "dimension": "INSIGHT_DIMENSION_ENVIRONMENT",
            "environments": [],
            "dependency": { "database": { "dbSystem": "postgresql", "dbNamespace": "orders" } }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "insight": { "type": "INSIGHT_TYPE_DEPENDENCY_REGRESSION", "title": "orders got slower" },
            "dimension": "INSIGHT_DIMENSION_ENVIRONMENT",
            "values": [
                { "value": "prod", "isAffected": true, "affectedEnvironments": ["prod"] },
                { "value": "staging" }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    run_entity_insight_drilldown(
        &targets,
        "dependency-regression",
        "service",
        "checkout",
        None,
        "environment",
        &[],
        Some("database=postgresql/orders"),
        OutputFormat::Text,
    )
    .await
    .expect("run_entity_insight_drilldown should succeed");
}

// ── Insight-type archive ──────────────────────────────────────────────────────

#[tokio::test]
async fn insight_types_archive_posts_the_types_and_renders_every_format() {
    for format in [OutputFormat::Text, OutputFormat::Json, OutputFormat::Toon] {
        let server = MockServer::start().await;

        Mock::given(method("POST"))
            .and(path(format!("{INSIGHTS}/types/archive")))
            .and(body_json(json!({
                "types": ["INSIGHT_TYPE_NO_SLO", "INSIGHT_TYPE_LATENCY_REGRESSION"]
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "archivedTypes": [
                    "INSIGHT_TYPE_NO_OWNER",
                    "INSIGHT_TYPE_NO_SLO",
                    "INSIGHT_TYPE_LATENCY_REGRESSION"
                ]
            })))
            .expect(1)
            .mount(&server)
            .await;

        let targets = vec![common::test_target("test-profile", &server.uri())];
        run_archive_insight_types(
            &targets,
            &normalize_insight_types(&[
                "no-slo".to_string(),
                "INSIGHT_TYPE_LATENCY_REGRESSION".to_string(),
            ])
            .unwrap(),
            true,
            format,
        )
        .await
        .unwrap_or_else(|e| panic!("archive should render {format:?}: {e:#}"));
    }
}

/// Proto JSON omits an empty list, so unarchiving the last type returns `{}`.
#[tokio::test]
async fn insight_types_unarchive_handles_the_empty_archived_set() {
    for format in [OutputFormat::Text, OutputFormat::Json] {
        let server = MockServer::start().await;

        Mock::given(method("POST"))
            .and(path(format!("{INSIGHTS}/types/unarchive")))
            .and(body_json(json!({ "types": ["INSIGHT_TYPE_NO_SLO"] })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(&server)
            .await;

        let targets = vec![common::test_target("test-profile", &server.uri())];
        run_archive_insight_types(
            &targets,
            &["INSIGHT_TYPE_NO_SLO".to_string()],
            false,
            format,
        )
        .await
        .unwrap_or_else(|e| panic!("unarchive should render {format:?}: {e:#}"));
    }
}

#[tokio::test]
async fn insight_types_archive_surfaces_a_permission_error() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path(format!("{INSIGHTS}/types/archive")))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "code": "PERMISSION_DENIED",
            "message": "missing permission service-catalog:Update"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    let err = run_archive_insight_types(
        &targets,
        &["INSIGHT_TYPE_NO_SLO".to_string()],
        true,
        OutputFormat::Text,
    )
    .await
    .expect_err("a 403 should error");
    let chain = format!("{err:#}");
    assert!(chain.contains("service-catalog:Update"), "got: {chain}");
    assert!(
        chain.contains("profile 'test-profile' failed"),
        "got: {chain}"
    );
}

#[test]
fn insight_types_rejects_an_unknown_type() {
    let err = normalize_insight_types(&["no-such-type".to_string()])
        .expect_err("an unknown type should error");
    assert!(
        err.to_string().contains("unknown --type 'no-such-type'"),
        "got: {err}"
    );
}

// ── Facets ────────────────────────────────────────────────────────────────────

const FACETS: &str = "/v2/entities/facets";

fn facets_response() -> serde_json::Value {
    json!({
        "perType": [
            {
                "entityType": "ENTITY_TYPE_SERVICE",
                "facets": [
                    {
                        "facetId": "FACET_ID_HEALTH",
                        "values": [
                            { "healthStatus": "EVALUATION_STATUS_CRITICAL", "entityCount": 2 },
                            { "healthStatus": "EVALUATION_STATUS_OK", "entityCount": 9 }
                        ]
                    },
                    {
                        "facetId": "FACET_ID_CLUSTER",
                        "values": [
                            { "text": "eu-1", "entityCount": 7 },
                            { "text": "us-1", "entityCount": 4 }
                        ],
                        "dimensionValuesPaging": { "hasMoreValues": true }
                    }
                ],
                "unavailableFacets": ["FACET_ID_TENANT"]
            },
            {
                "entityType": "ENTITY_TYPE_DATABASE",
                "facets": [{
                    "facetId": "FACET_ID_METADATA_OWNER",
                    "values": [{ "text": "team-a", "entityCount": 3 }],
                    "unattributedCount": 5
                }]
            }
        ],
        "environmentAcrossTypes": {
            "facetId": "FACET_ID_ENVIRONMENT",
            "values": [{ "text": "prod", "entityCount": 14 }]
        }
    })
}

#[tokio::test]
async fn facets_posts_the_expected_body() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path(FACETS))
        .and(body_json(json!({
            "entityTypes": ["ENTITY_TYPE_SERVICE"],
            "filters": [{ "labelName": "k8s_cluster_name", "labelValues": ["eu-1", "us-1"] }],
            "facets": ["FACET_ID_ENVIRONMENT", "FACET_ID_METADATA_OWNER"],
            "timeRange": { "start": 1000, "end": 2000 },
            "structuredFilters": team_a_filters_json()
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(facets_response()))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_facets(
        &targets,
        &["service".to_string()],
        &[
            "environment".to_string(),
            "FACET_ID_METADATA_OWNER".to_string(),
        ],
        &["k8s_cluster_name=eu-1,us-1".to_string()],
        &team_a_filters(),
        "1970-01-01T00:16:40Z",
        "1970-01-01T00:33:20Z",
        None,
        None,
        OutputFormat::Json,
    )
    .await
    .expect("run_facets should post the facets request");
}

#[tokio::test]
async fn facets_tolerates_one_failing_profile() {
    let server_ok = MockServer::start().await;
    let server_err = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path(FACETS))
        .respond_with(ResponseTemplate::new(200).set_body_json(facets_response()))
        .expect(1)
        .mount(&server_ok)
        .await;
    Mock::given(method("POST"))
        .and(path(FACETS))
        .respond_with(ResponseTemplate::new(500))
        .expect(1)
        .mount(&server_err)
        .await;

    let targets = vec![
        common::test_target("ok", &server_ok.uri()),
        common::test_target("err", &server_err.uri()),
    ];
    run_facets(
        &targets,
        &["service".to_string(), "database".to_string()],
        &[],
        &[],
        &PopulationFilterArgs::default(),
        "now-1h",
        "now",
        None,
        None,
        OutputFormat::Toon,
    )
    .await
    .expect("one good profile should be enough");
}

#[tokio::test]
async fn facets_rejects_bad_input_before_any_request() {
    let server = MockServer::start().await;
    let targets = vec![common::test_target("test-profile", &server.uri())];
    let facets = |entity_types: &[&str], facets: &[&str], search: Option<&'static str>| {
        let entity_types: Vec<String> = entity_types.iter().map(|t| t.to_string()).collect();
        let facets: Vec<String> = facets.iter().map(|f| f.to_string()).collect();
        let targets = &targets;
        async move {
            run_facets(
                targets,
                &entity_types,
                &facets,
                &[],
                &PopulationFilterArgs::default(),
                "now-1h",
                "now",
                search,
                None,
                OutputFormat::Json,
            )
            .await
            .expect_err("should be rejected client-side")
            .to_string()
        }
    };

    let err = facets(&["k8s-pod"], &[], None).await;
    assert!(
        err.contains("unknown entity type for facets 'k8s-pod'; supported: service, database"),
        "got: {err}"
    );
    let err = facets(&["service"], &["calling-service"], None).await;
    assert!(
        err.contains("unknown --facet 'calling-service'"),
        "got: {err}"
    );
    let err = facets(&["service"], &["environment"], Some("prod")).await;
    assert!(
        err.contains("--search and --top-values apply to the dimension facets"),
        "got: {err}"
    );
    let err = facets(&["database"], &["health"], None).await;
    assert_eq!(err, "--facet health applies to service only");
    let err = facets(&["service"], &["related-service"], None).await;
    assert_eq!(err, "--facet related-service applies to database only");
    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}

#[tokio::test]
async fn facets_cli_says_when_a_type_offers_none_of_the_named_facets() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(FACETS))
        .and(body_partial_json(json!({
            "entityTypes": ["ENTITY_TYPE_SERVICE", "ENTITY_TYPE_DATABASE"],
            "facets": ["FACET_ID_RELATED_SERVICE"]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "perType": [
                { "entityType": "ENTITY_TYPE_SERVICE" },
                {
                    "entityType": "ENTITY_TYPE_DATABASE",
                    "facets": [{
                        "facetId": "FACET_ID_RELATED_SERVICE",
                        "values": [{ "text": "checkout", "entityCount": 2 }]
                    }]
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let output = run_cx(
        &server,
        &[
            "service-catalog",
            "facets",
            "service",
            "database",
            "--facet",
            "related-service",
            "-o",
            "text",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "service\n\
         \x20 none of the named facets applies\n\
         database\n\
         \x20 related-service: checkout (2)\n"
    );
}

#[tokio::test]
async fn facets_cli_says_a_related_service_list_at_the_api_limit_may_have_more() {
    let server = MockServer::start().await;
    let values: Vec<serde_json::Value> = (0..50)
        .map(|i| json!({ "text": format!("s{i:02}"), "entityCount": 1 }))
        .collect();
    Mock::given(method("POST"))
        .and(path(FACETS))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "perType": [{
                "entityType": "ENTITY_TYPE_DATABASE",
                "facets": [{ "facetId": "FACET_ID_RELATED_SERVICE", "values": values }]
            }]
        })))
        .expect(2)
        .mount(&server)
        .await;
    let facets = |output: &str| {
        run_cx(
            &server,
            &[
                "service-catalog",
                "facets",
                "database",
                "--facet",
                "related-service",
                "-o",
                output,
            ],
        )
    };

    let text = facets("text");
    assert!(text.status.success(), "{text:?}");
    assert!(
        String::from_utf8_lossy(&text.stdout)
            .ends_with("s49 (1); maybe more values (the API lists at most 50)\n"),
        "{text:?}"
    );
    let json_output = facets("json");
    assert!(json_output.status.success(), "{json_output:?}");
    let printed: serde_json::Value =
        serde_json::from_slice(&json_output.stdout).expect("stdout should be JSON");
    // As the API sent it: 50 values and no flag, since the list may be whole.
    let facet = &printed["perType"][0]["facets"][0];
    assert!(facet.get("dimensionValuesPaging").is_none(), "{facet}");
    assert_eq!(facet["values"].as_array().unwrap().len(), 50);
}

#[tokio::test]
async fn facets_cli_prints_each_facet_in_text() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path(FACETS))
        .and(body_json(json!({
            "entityTypes": ["ENTITY_TYPE_SERVICE", "ENTITY_TYPE_DATABASE"],
            "filters": [],
            "facets": ["FACET_ID_HEALTH", "FACET_ID_CLUSTER", "FACET_ID_TENANT", "FACET_ID_METADATA_OWNER"],
            "timeRange": { "start": 1000, "end": 2000 },
            "valuesQueries": [
                { "facetId": "FACET_ID_CLUSTER", "search": "u", "limit": 2 },
                { "facetId": "FACET_ID_TENANT", "search": "u", "limit": 2 }
            ]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(facets_response()))
        .expect(1)
        .mount(&server)
        .await;

    let output = run_cx(
        &server,
        &[
            "service-catalog",
            "facets",
            "service",
            "database",
            "--facet",
            "health",
            "--facet",
            "cluster",
            "--facet",
            "tenant",
            "--facet",
            "owner",
            "--facet",
            "FACET_ID_CLUSTER",
            "--search",
            "u",
            "--top-values",
            "2",
            "--start",
            "1970-01-01T00:16:40Z",
            "--end",
            "1970-01-01T00:33:20Z",
            "-o",
            "text",
        ],
    );
    assert!(output.status.success(), "{output:?}");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        stdout,
        "service\n\
         \x20 health: critical (2), ok (9)\n\
         \x20 cluster: eu-1 (7), us-1 (4); more values (raise --top-values or narrow with --search)\n\
         \x20 unavailable: tenant\n\
         database\n\
         \x20 owner: team-a (3); 5 unattributed\n\
         across types environment: prod (14)\n"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    for line in [
        "service owner: could not be read (values unknown, not none)",
        "database cluster: not carried by this account's metrics; no database has a value and \
         --cluster cannot filter by it",
        "database tenant: not carried by this account's metrics",
    ] {
        assert!(stderr.contains(line), "{line} in {stderr}");
    }
    assert!(!stderr.contains("database health"), "{stderr}");
}

#[tokio::test]
async fn facets_cli_passes_the_response_through_in_json() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path(FACETS))
        .and(body_json(json!({
            "entityTypes": ["ENTITY_TYPE_SERVICE"],
            "filters": [],
            "facets": [
                "FACET_ID_ENVIRONMENT",
                "FACET_ID_HEALTH",
                "FACET_ID_LANGUAGE",
                "FACET_ID_METADATA_OWNER"
            ],
            "timeRange": { "start": 1000, "end": 2000 }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(facets_response()))
        .expect(1)
        .mount(&server)
        .await;

    let output = run_cx(
        &server,
        &[
            "service-catalog",
            "facets",
            "service",
            "--start",
            "1970-01-01T00:16:40Z",
            "--end",
            "1970-01-01T00:33:20Z",
            "-o",
            "json",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let printed: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("stdout should be JSON");
    assert_eq!(printed, facets_response());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("service owner: could not be read (values unknown, not none)"),
        "{stderr}"
    );
}

#[tokio::test]
async fn facets_cli_prints_an_empty_response() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path(FACETS))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "perType": [{ "entityType": "ENTITY_TYPE_SERVICE" }]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let output = run_cx(
        &server,
        &["service-catalog", "facets", "service", "-o", "text"],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "service\nNo facet values found.\n"
    );
}

// ── Environment and dimension flags ───────────────────────────────────────────

const ISO_START: &str = "1970-01-01T00:16:40Z";
const ISO_END: &str = "1970-01-01T00:33:20Z";

/// A facets response in which the metrics of both faceted types carry the
/// labels the API drops when they are not carried.
fn carried_dimensions_response() -> serde_json::Value {
    let facets = json!([
        { "facetId": "FACET_ID_ENVIRONMENT_TYPE" },
        { "facetId": "FACET_ID_NAMESPACE" },
        { "facetId": "FACET_ID_TENANT" }
    ]);
    json!({
        "perType": [
            { "entityType": "ENTITY_TYPE_SERVICE", "facets": facets },
            { "entityType": "ENTITY_TYPE_DATABASE", "facets": facets }
        ]
    })
}

/// Mounts one POST on `endpoint` expecting exactly `body`, and any other
/// facets request answered by [`carried_dimensions_response`], runs `args`
/// through the binary and checks it succeeded.
async fn assert_cli_posts(
    endpoint: &str,
    body: serde_json::Value,
    response: serde_json::Value,
    args: &[&str],
) {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(endpoint))
        .and(body_json(body))
        .respond_with(ResponseTemplate::new(200).set_body_json(response))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(FACETS))
        .respond_with(ResponseTemplate::new(200).set_body_json(carried_dimensions_response()))
        .with_priority(10)
        .mount(&server)
        .await;
    let output = run_cx(&server, args);
    assert!(output.status.success(), "{args:?}: {output:?}");
}

fn dimension_filters_json() -> serde_json::Value {
    json!([
        { "labelName": "service_name", "labelValues": ["checkout"] },
        { "labelName": "deployment_environment_name", "labelValues": ["prod", "staging"] },
        { "labelName": "service_namespace", "labelValues": ["payments"] },
        { "labelName": "k8s_cluster_name", "labelValues": ["eu-1", "eu-2"] }
    ])
}

const DIMENSION_ARGS: &[&str] = &[
    "--filter",
    "service_name=checkout",
    "--environment",
    "prod,staging",
    "--namespace",
    "payments",
    "--cluster",
    "eu-1",
    "--cluster",
    "eu-2",
];

#[tokio::test]
async fn data_cli_sends_the_dimension_flags_as_filters() {
    let mut args = vec![
        "service-catalog",
        "data",
        "service",
        "--start",
        ISO_START,
        "--end",
        ISO_END,
        "--column",
        "p99",
        "-o",
        "json",
    ];
    args.extend_from_slice(DIMENSION_ARGS);
    assert_cli_posts(
        &format!("{BASE}/ENTITY_TYPE_SERVICE/data"),
        json!({
            "timeRange": { "start": 1000, "end": 2000 },
            "dataAggregationType": "DATA_AGGREGATION_TYPE_TABLE",
            "columns": [{ "columnId": "p99" }],
            "groupBy": [],
            "filters": dimension_filters_json()
        }),
        json!({ "table": { "rows": [], "columns": [{ "id": "p99" }] } }),
        &args,
    )
    .await;
}

#[tokio::test]
async fn entity_data_cli_sends_the_dimension_flags_as_filters() {
    let mut args = vec![
        "service-catalog",
        "entity-data",
        "operation",
        "GET /cart",
        "--start",
        ISO_START,
        "--end",
        ISO_END,
        "--column",
        "p99",
        "--tenant",
        "acme",
        "--environment-type",
        "production",
    ];
    args.extend_from_slice(&["-o", "json"]);
    assert_cli_posts(
        &format!("{BASE}/ENTITY_TYPE_OPERATION/data/entity/GET%20%2Fcart"),
        json!({
            "timeRange": { "start": 1000, "end": 2000 },
            "dataAggregationType": "DATA_AGGREGATION_TYPE_TABLE",
            "columns": [{ "columnId": "p99" }],
            "groupBy": [],
            "filters": [
                { "labelName": "deployment_environment_type", "labelValues": ["production"] },
                { "labelName": "tenant_name", "labelValues": ["acme"] }
            ]
        }),
        json!({ "table": { "rows": [], "columns": [{ "id": "p99" }] } }),
        &args,
    )
    .await;
}

#[tokio::test]
async fn data_cli_fails_when_the_metrics_do_not_carry_a_filtered_dimension() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(FACETS))
        .and(body_json(json!({
            "entityTypes": ["ENTITY_TYPE_DATABASE"],
            "filters": [],
            "facets": ["FACET_ID_NAMESPACE", "FACET_ID_TENANT"],
            "timeRange": { "start": 1000, "end": 2000 },
            "valuesQueries": [
                { "facetId": "FACET_ID_NAMESPACE", "limit": 1 },
                { "facetId": "FACET_ID_TENANT", "limit": 1 }
            ]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "perType": [{
                "entityType": "ENTITY_TYPE_DATABASE",
                "facets": [{ "facetId": "FACET_ID_NAMESPACE" }]
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("{BASE}/ENTITY_TYPE_DATABASE_OPERATION/data")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "table": { "rows": [] } })))
        .expect(0)
        .mount(&server)
        .await;

    let output = run_cx(
        &server,
        &[
            "service-catalog",
            "data",
            "database-operation",
            "--start",
            ISO_START,
            "--end",
            ISO_END,
            "--column",
            "p99",
            "--namespace",
            "payments",
            "--filter",
            "tenant_name=acme",
            "-o",
            "json",
        ],
    );
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(
            "this account's database metrics do not carry tenant_name, so the API would \
             ignore --tenant (or --filter tenant_name=) and return every entity"
        ),
        "{stderr}"
    );
}

#[tokio::test]
async fn data_cli_warns_and_sends_the_request_when_a_filtered_dimension_cannot_be_checked() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(FACETS))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "perType": [{
                "entityType": "ENTITY_TYPE_SERVICE",
                "unavailableFacets": ["FACET_ID_TENANT"]
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("{BASE}/ENTITY_TYPE_SERVICE/data")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "table": { "rows": [] } })))
        .expect(1)
        .mount(&server)
        .await;

    let output = run_cx(
        &server,
        &[
            "service-catalog",
            "data",
            "service",
            "--start",
            ISO_START,
            "--end",
            ISO_END,
            "--column",
            "p99",
            "--tenant",
            "acme",
            "-o",
            "json",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(
            "could not check that this account's service metrics carry tenant_name; if they \
             do not, --tenant (or --filter tenant_name=) is ignored and every entity returned"
        ),
        "{stderr}"
    );
}

#[tokio::test]
async fn data_cli_checks_a_grouped_dimension_is_carried() {
    // (facets response for tenant, data requests expected, success, stderr)
    let cases = [
        (
            json!({ "perType": [{ "entityType": "ENTITY_TYPE_SERVICE" }] }),
            0,
            false,
            "this account's service metrics do not carry tenant_name, so the API would \
             ignore --group-by tenant_name and return the results ungrouped",
        ),
        (
            json!({ "perType": [{
                "entityType": "ENTITY_TYPE_SERVICE",
                "unavailableFacets": ["FACET_ID_TENANT"]
            }] }),
            1,
            true,
            "could not check that this account's service metrics carry tenant_name; if they \
             do not, --group-by tenant_name is ignored and the results returned ungrouped",
        ),
    ];
    for (facets_response, data_requests, succeeds, expected) in cases {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(FACETS))
            .and(body_partial_json(json!({ "facets": ["FACET_ID_TENANT"] })))
            .respond_with(ResponseTemplate::new(200).set_body_json(facets_response))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path(format!("{BASE}/ENTITY_TYPE_SERVICE/data")))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "table": { "rows": [] } })),
            )
            .expect(data_requests)
            .mount(&server)
            .await;

        let output = run_cx(
            &server,
            &[
                "service-catalog",
                "data",
                "service",
                "--start",
                ISO_START,
                "--end",
                ISO_END,
                "--column",
                "p99",
                "--group-by",
                "tenant_name",
                "-o",
                "json",
            ],
        );
        assert_eq!(output.status.success(), succeeds, "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(expected), "{stderr}");
    }
}

#[tokio::test]
async fn facets_cli_sends_the_dimension_flags_as_filters() {
    let mut args = vec![
        "service-catalog",
        "facets",
        "service",
        "--facet",
        "language",
        "--start",
        ISO_START,
        "--end",
        ISO_END,
        "-o",
        "json",
    ];
    args.extend_from_slice(DIMENSION_ARGS);
    assert_cli_posts(
        FACETS,
        json!({
            "entityTypes": ["ENTITY_TYPE_SERVICE"],
            "filters": dimension_filters_json(),
            "facets": ["FACET_ID_LANGUAGE"],
            "timeRange": { "start": 1000, "end": 2000 }
        }),
        facets_response(),
        &args,
    )
    .await;
}

#[tokio::test]
async fn insights_cli_sends_the_environment_flag_as_a_filter() {
    assert_cli_posts(
        INSIGHTS,
        json!({
            "entityTypes": ["ENTITY_TYPE_SERVICE"],
            "filters": [
                { "labelName": "service_name", "labelValues": ["checkout"] },
                { "labelName": "deployment_environment_name", "labelValues": ["prod", "staging"] }
            ],
            "breakdowns": [],
            "types": [],
            "categories": [],
            "excludedTypes": [],
            "excludedCategories": []
        }),
        entities_insights_body(),
        &[
            "service-catalog",
            "insights",
            "service",
            "--filter",
            "service_name=checkout",
            "--environment",
            "prod",
            "--environment",
            "staging",
            "-o",
            "json",
        ],
    )
    .await;
}

#[tokio::test]
async fn insight_drilldown_cli_sends_the_environment_flag_as_a_filter() {
    assert_cli_posts(
        &format!("{INSIGHTS}/drilldown"),
        json!({
            "type": "INSIGHT_TYPE_NO_SLO",
            "entityType": "ENTITY_TYPE_SERVICE",
            "filters": [{ "labelName": "deployment_environment_name", "labelValues": ["prod"] }],
            "breakdowns": [],
            "pagination": { "pageSize": 100 }
        }),
        json!({ "totalEntities": 0 }),
        &[
            "service-catalog",
            "insight-drilldown",
            "no-slo",
            "service",
            "--environment",
            "prod",
            "-o",
            "json",
        ],
    )
    .await;
}

/// Insights take no dimension flag, and a raw dimension filter, which they
/// would accept and ignore, is rejected before any request.
#[tokio::test]
async fn insights_reject_dimensions_before_any_request() {
    let server = MockServer::start().await;
    let output = run_cx(
        &server,
        &[
            "service-catalog",
            "insights",
            "service",
            "--cluster",
            "eu-1",
        ],
    );
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("unexpected argument '--cluster'"),
        "{output:?}"
    );
    let output = run_cx(
        &server,
        &[
            "service-catalog",
            "insight-drilldown",
            "no-slo",
            "service",
            "--filter",
            "k8s_cluster_name=eu-1",
        ],
    );
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("insights do not narrow by k8s_cluster_name"),
        "{output:?}"
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}

#[tokio::test]
async fn insights_reject_a_service_or_database_label_for_the_other_type_before_any_request() {
    let server = MockServer::start().await;
    for (args, expected) in [
        (
            &[
                "insights",
                "service",
                "database",
                "--filter",
                "service_name=checkout",
            ][..],
            "service_name narrows only services; request service alone",
        ),
        (
            &[
                "insight-drilldown",
                "no-owner",
                "database",
                "--filter",
                "service_name=checkout",
            ],
            "service_name narrows only services; request service instead",
        ),
        (
            &[
                "insights",
                "service",
                "database",
                "--filter",
                "db_system=postgresql",
            ],
            "db_system narrows only databases; request database alone",
        ),
    ] {
        let mut cli = vec!["service-catalog"];
        cli.extend_from_slice(args);
        let output = run_cx(&server, &cli);
        assert!(!output.status.success(), "{args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(expected),
            "{args:?}: {output:?}"
        );
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}

#[tokio::test]
async fn windowed_commands_reject_a_window_that_has_not_started_before_any_request() {
    let server = MockServer::start().await;
    let window = ["--start", "now", "--end", "2999-01-01T00:00:00Z"];
    for command in [
        &["data", "service", "--column", "p99"][..],
        &["entity-data", "service", "checkout", "--column", "p99"],
        &["facets", "service"],
    ] {
        let mut cli = vec!["service-catalog"];
        cli.extend_from_slice(command);
        cli.extend_from_slice(&window);
        let output = run_cx(&server, &cli);
        assert!(!output.status.success(), "{command:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(
                "--start (now) must be before now: a window that has not started has no data"
            ),
            "{command:?}: {output:?}"
        );
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}

#[tokio::test]
async fn dimension_group_by_on_a_type_without_dimensions_fails_before_any_request() {
    let server = MockServer::start().await;
    let window = ["--start", ISO_START, "--end", ISO_END];
    for (command, label) in [
        (
            &[
                "data",
                "k8s-pod",
                "--column",
                "cpu",
                "--group-by",
                "tenant_name",
            ][..],
            "tenant_name",
        ),
        (
            &[
                "entity-data",
                "jvm",
                "checkout",
                "--column",
                "heap",
                "--group-by",
                "deployment_environment_type",
            ],
            "deployment_environment_type",
        ),
    ] {
        let mut cli = vec!["service-catalog"];
        cli.extend_from_slice(command);
        cli.extend_from_slice(&window);
        let output = run_cx(&server, &cli);
        assert!(!output.status.success(), "{command:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(&format!(
                "--group-by {label} groups services, databases, operations, database \
                 operations and transactions only"
            )),
            "{command:?}: {stderr}"
        );
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}

#[tokio::test]
async fn data_rejects_dimension_labels_on_pods_and_a_label_set_twice_before_any_request() {
    let server = MockServer::start().await;
    let window = ["--start", ISO_START, "--end", ISO_END, "--column", "cpu"];
    for cluster in [["--cluster", "eu-1"], ["--filter", "k8s_cluster_name=eu-1"]] {
        let mut pods = vec!["service-catalog", "data", "k8s-pod"];
        pods.extend_from_slice(&cluster);
        pods.extend_from_slice(&window);
        let output = run_cx(&server, &pods);
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("--cluster (or --filter k8s_cluster_name=) filters services, databases"),
            "{output:?}"
        );
    }
    let mut twice = vec![
        "service-catalog",
        "data",
        "service",
        "--environment",
        "prod",
        "--filter",
        "deployment_environment_name=dev",
    ];
    twice.extend_from_slice(&window);
    let output = run_cx(&server, &twice);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("--environment and --filter deployment_environment_name= both filter"),
        "{output:?}"
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}
