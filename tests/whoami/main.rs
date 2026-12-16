#[path = "../common/mod.rs"]
mod common;

use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use coralogix_cli::commands::whoami::run;
use coralogix_cli::config::OutputFormat;

#[tokio::test]
async fn whoami_fans_out_across_profiles() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/identity/whoami"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "team_id": 53623,
            "team_name": "c4c",
            "user_name": "alice@example.com",
        })))
        .expect(2)
        .mount(&server)
        .await;

    let targets = vec![
        common::test_target("prod", &server.uri()),
        common::test_target("staging", &server.uri()),
    ];
    run(&targets, OutputFormat::Text)
        .await
        .expect("whoami succeeds");
}

#[tokio::test]
async fn whoami_fails_on_bad_credentials() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/identity/whoami"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;

    let targets = vec![common::test_target("prod", &server.uri())];
    assert!(run(&targets, OutputFormat::Json).await.is_err());
}
