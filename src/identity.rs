use std::time::Duration;

use anyhow::anyhow;
use serde::Deserialize;

use crate::api_client::CxClient;
use crate::error::CxError;

const WHOAMI_BASE: &str = "/identity/whoami";

/// Response from `GET /identity/whoami`. Identifies the team (and caller)
/// that the current API key belongs to. Payload uses snake_case field names.
#[derive(Debug, Deserialize)]
pub struct Whoami {
    pub team_id: Option<i64>,
    pub team_name: Option<String>,
    pub user_name: Option<String>,
    /// The team's web console base URL, e.g.
    /// `"https://my-team.app.eu2.coralogix.com"`. Used to build "View in
    /// Coralogix" console links (see `ExecutionTarget::console_base`).
    #[serde(default)]
    pub team_url: Option<String>,
}

/// Run the end-of-setup authenticated health check: a single cheap
/// `GET /identity/whoami` call that proves the resolved credentials and
/// region/endpoint actually work together, returning the caller's identity.
///
/// `/identity/whoami` is the ideal probe: it is readable by every API key
/// regardless of scopes (so it never false-fails on a valid key that merely
/// lacks a scope), works for both API-key and OAuth auth, and returns the
/// team/user identity for a definitive "authenticated as ..." success signal.
///
/// On failure the underlying [`CxError`] is mapped to guidance that names the
/// likely fix — invalid credentials vs. a wrong region/endpoint — so `cx init`
/// reports a precise, actionable message. Shared so a future `cx doctor` can
/// reuse the same probe with machine-readable output.
pub async fn verify_identity(client: &CxClient) -> anyhow::Result<Whoami> {
    client
        .get::<Whoami>(WHOAMI_BASE, &[])
        .await
        .map_err(|err| classify_health_error(client, err))
}

/// Turn a raw [`CxError`] from the health-check ping into an actionable message.
///
/// The two failure modes worth distinguishing at setup time are bad
/// credentials (401) and an unreachable endpoint (wrong region / URL, DNS,
/// TLS, timeout). Everything else (rate limits, transient 5xx) is surfaced
/// verbatim — its own `Display` is already specific enough.
fn classify_health_error(client: &CxClient, err: CxError) -> anyhow::Error {
    let guidance = match &err {
        CxError::Auth(msg) => Some(format!("authentication failed — {msg}")),
        CxError::Timeout => Some(format!(
            "could not reach {} — request timed out",
            client.endpoint()
        )),
        CxError::Http(error) if error.is_connect() || error.is_timeout() || error.is_request() => {
            Some(format!(
                "could not reach {} — the region or URL may be incorrect ({error})",
                client.endpoint()
            ))
        }
        _ => None,
    };
    let error = anyhow::Error::new(err);
    match guidance {
        Some(guidance) => error.context(guidance),
        None => error,
    }
}

/// Resolve the team ID for the current API key via `GET /identity/whoami`.
///
/// Preferred over the SAML config endpoint because `/identity/whoami` is
/// readable by every API key regardless of scopes, and works on teams that
/// have not configured SAML.
pub async fn resolve_team_id(client: &CxClient) -> anyhow::Result<String> {
    let whoami: Whoami = client
        .get(WHOAMI_BASE, &[])
        .await
        .map_err(|e| anyhow!("failed to resolve team ID via /identity/whoami: {e:#}"))?;
    whoami
        .team_id
        .map(|id| id.to_string())
        .ok_or_else(|| anyhow!("/identity/whoami returned no team_id"))
}

/// Best-effort `GET /identity/whoami`. `None` on any failure.
pub async fn lookup_whoami(client: &CxClient) -> Option<Whoami> {
    client.get(WHOAMI_BASE, &[]).await.ok()
}

/// Deadline for [`lookup_whoami_bounded`]. Short, because the caller only
/// records the team and must not hold up the command it runs before.
const BOUNDED_WHOAMI_TIMEOUT: Duration = Duration::from_secs(3);

/// Best-effort `GET /identity/whoami` with its own short deadline, for
/// lookups that run outside an execution target (so `--http-timeout` does
/// not apply). `None` on any failure, including a timeout.
pub async fn lookup_whoami_bounded(endpoint: &str, token: &str) -> Option<Whoami> {
    let client = CxClient::with_timeout(endpoint, token, Some(BOUNDED_WHOAMI_TIMEOUT)).ok()?;
    lookup_whoami(&client).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn install_rustls_provider() {
        rustls::crypto::ring::default_provider()
            .install_default()
            .ok();
    }

    #[test]
    fn deserialize_whoami() {
        let json = serde_json::json!({ "team_id": 53623, "team_name": "c4c", "user_name": "alice@example.com" });
        let w: Whoami = serde_json::from_value(json).unwrap();
        assert_eq!(w.team_id, Some(53623));
        assert_eq!(w.team_name.as_deref(), Some("c4c"));
    }

    #[test]
    fn deserialize_whoami_minimal() {
        let json = serde_json::json!({ "team_id": 12345 });
        let w: Whoami = serde_json::from_value(json).unwrap();
        assert_eq!(w.team_id, Some(12345));
        assert!(w.team_name.is_none());
    }

    #[test]
    fn deserialize_whoami_with_team_url() {
        let json = serde_json::json!({
            "team_id": 12345,
            "team_name": "C4C",
            "team_url": "https://c4c.app.eu2.coralogix.com"
        });
        let w: Whoami = serde_json::from_value(json).unwrap();
        assert_eq!(
            w.team_url.as_deref(),
            Some("https://c4c.app.eu2.coralogix.com")
        );
    }

    #[tokio::test]
    async fn lookup_whoami_returns_whoami_on_success() {
        install_rustls_provider();
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/identity/whoami"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "team_id": 1,
                "team_name": "C4C",
                "team_url": "https://c4c.app.eu2.coralogix.com"
            })))
            .mount(&server)
            .await;

        let client = CxClient::new(server.uri(), "test-key").unwrap();
        let whoami = lookup_whoami(&client).await.expect("whoami should succeed");
        assert_eq!(whoami.team_id, Some(1));
        assert_eq!(
            whoami.team_url.as_deref(),
            Some("https://c4c.app.eu2.coralogix.com")
        );
    }

    #[tokio::test]
    async fn verify_identity_returns_whoami_on_success() {
        install_rustls_provider();
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/identity/whoami"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "team_id": 53623,
                "team_name": "c4c",
                "user_name": "alice@example.com"
            })))
            .mount(&server)
            .await;

        let client = CxClient::new(server.uri(), "test-key").unwrap();
        let whoami = verify_identity(&client)
            .await
            .expect("whoami should succeed");
        assert_eq!(whoami.team_id, Some(53623));
        assert_eq!(whoami.user_name.as_deref(), Some("alice@example.com"));
    }

    /// A 401 is classified as an authentication failure with actionable text.
    #[tokio::test]
    async fn verify_identity_classifies_auth_failure() {
        install_rustls_provider();
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/identity/whoami"))
            .respond_with(
                ResponseTemplate::new(401)
                    .set_body_json(serde_json::json!({ "message": "invalid token" })),
            )
            .mount(&server)
            .await;

        let client = CxClient::new(server.uri(), "bad-key").unwrap();
        let err = verify_identity(&client)
            .await
            .expect_err("401 should be an error");
        assert!(matches!(
            err.downcast_ref::<CxError>(),
            Some(CxError::Auth(_))
        ));
        let msg = format!("{err:#}");
        assert!(
            msg.contains("authentication failed"),
            "expected auth classification, got: {msg}"
        );
    }

    #[tokio::test]
    async fn verify_identity_preserves_permission_error() {
        install_rustls_provider();
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/identity/whoami"))
            .respond_with(ResponseTemplate::new(403))
            .mount(&server)
            .await;
        let client = CxClient::new(server.uri(), "bad-key").unwrap();
        let err = verify_identity(&client).await.unwrap_err();
        assert!(matches!(
            err.downcast_ref::<CxError>(),
            Some(CxError::Permission(_))
        ));
        assert!(err.to_string().contains("Permission denied"));
    }

    /// An unreachable endpoint (connection refused) is classified as a
    /// region/URL problem and names the endpoint we tried.
    #[tokio::test]
    async fn verify_identity_classifies_unreachable_endpoint() {
        install_rustls_provider();
        // Port 1 is reserved and refuses connections — a fast, deterministic
        // stand-in for a wrong region/URL.
        let client = CxClient::new("http://127.0.0.1:1", "test-key").unwrap();
        let err = verify_identity(&client)
            .await
            .expect_err("connection refused should be an error");
        let msg = format!("{err:#}");
        assert!(
            msg.contains("could not reach") && msg.contains("127.0.0.1:1"),
            "expected region/URL classification naming the endpoint, got: {msg}"
        );
    }

    #[tokio::test]
    async fn lookup_whoami_none_when_whoami_fails() {
        install_rustls_provider();
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/identity/whoami"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;

        let client = CxClient::new(server.uri(), "test-key").unwrap();
        assert!(lookup_whoami(&client).await.is_none());
    }
}
