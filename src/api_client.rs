use std::time::Duration;

use reqwest::{header, Client, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::error::{CxError, Result};
use crate::safety::AGENT_ENV_VARS;

fn cli_user_agent(agent_env_var: Option<&str>) -> String {
    match agent_env_var {
        Some(agent_env_var) => format!("cx-cli/{}", agent_env_var.to_ascii_lowercase()),
        None => "cx-cli/direct".to_string(),
    }
}

/// Thin wrapper around reqwest::Client pre-configured with Coralogix auth.
#[derive(Clone)]
pub struct CxClient {
    inner: Client,
    endpoint: String,
}

impl CxClient {
    pub fn new(endpoint: impl Into<String>, api_key: &str) -> Result<Self> {
        Self::with_timeout(endpoint, api_key, None)
    }

    /// Builds a client with an optional deadline for each HTTP request.
    pub fn with_timeout(
        endpoint: impl Into<String>,
        api_key: &str,
        timeout: Option<Duration>,
    ) -> Result<Self> {
        let mut headers = header::HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            header::HeaderValue::from_str(&format!("Bearer {api_key}"))
                .map_err(|_| CxError::Auth("Invalid API key format".into()))?,
        );
        headers.insert(
            header::CONTENT_TYPE,
            header::HeaderValue::from_static("application/json"),
        );
        headers.insert(
            header::HeaderName::from_static("x-cx-sdk-version"),
            header::HeaderValue::from_static(concat!("cx-cli-", env!("CARGO_PKG_VERSION"))),
        );

        let agent_env_var = AGENT_ENV_VARS
            .iter()
            .find(|var| std::env::var(var).is_ok())
            .copied();
        let mut builder = Client::builder()
            .default_headers(headers)
            .user_agent(cli_user_agent(agent_env_var));
        if let Some(timeout) = timeout {
            builder = builder.timeout(timeout);
        }
        let inner = builder.build()?;

        Ok(Self {
            inner,
            endpoint: normalize_endpoint(&endpoint.into()),
        })
    }

    /// The normalized base endpoint this client sends requests to (no trailing
    /// slash). Used for diagnostics — e.g. naming the endpoint in the
    /// health-check error when a region/URL looks wrong.
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// POST JSON body, return the raw response text.
    /// Used for NDJSON / streaming endpoints (e.g. DataPrime query).
    pub async fn post_raw(&self, path: &str, body: &Value) -> Result<String> {
        let url = format!("{}{path}", self.endpoint);
        let resp = self.inner.post(&url).json(body).send().await?;
        self.checked_text(resp).await
    }

    /// GET with optional query params, deserialize response into T.
    pub async fn get<T: DeserializeOwned>(&self, path: &str, params: &[(&str, &str)]) -> Result<T> {
        let url = format!("{}{path}", self.endpoint);
        let resp = self.inner.get(&url).query(params).send().await?;
        let text = self.checked_text(resp).await?;
        Ok(serde_json::from_str(&text)?)
    }

    /// GET with optional query params, return the raw response text.
    pub async fn get_raw(
        &self,
        path: &str,
        params: &[(&str, &str)],
        headers: &[(&str, &str)],
    ) -> Result<String> {
        let url = format!("{}{path}", self.endpoint);
        let mut req = self.inner.get(&url).query(params);
        for (key, value) in headers {
            req = req.header(*key, *value);
        }
        let resp = req.send().await?;
        self.checked_text(resp).await
    }

    /// POST JSON body, deserialize response into T.
    pub async fn post<T: DeserializeOwned>(&self, path: &str, body: &Value) -> Result<T> {
        self.post_with_headers(path, None, body, &[]).await
    }

    /// POST JSON body with optional query params and extra headers, deserialize
    /// response into T.
    pub async fn post_with_headers<T: DeserializeOwned>(
        &self,
        path: &str,
        params: Option<&[(&str, &str)]>,
        body: &Value,
        headers: &[(&str, &str)],
    ) -> Result<T> {
        let url = format!("{}{path}", self.endpoint);
        let mut req = self.inner.post(&url).json(body);
        if let Some(params) = params {
            req = req.query(params);
        }
        for (key, value) in headers {
            req = req.header(*key, *value);
        }
        let resp = req.send().await?;
        let text = self.checked_text(resp).await?;
        Ok(serde_json::from_str(&text)?)
    }

    /// PUT JSON body, deserialize response into T.
    pub async fn put<T: DeserializeOwned>(&self, path: &str, body: &Value) -> Result<T> {
        let url = format!("{}{path}", self.endpoint);
        let resp = self.inner.put(&url).json(body).send().await?;
        let text = self.checked_text(resp).await?;
        Ok(serde_json::from_str(&text)?)
    }

    /// POST JSON body, deserialize response into T.
    /// Falls back to deserializing `{}` when the response body is empty.
    pub async fn post_or_empty<T: DeserializeOwned>(&self, path: &str, body: &Value) -> Result<T> {
        let url = format!("{}{path}", self.endpoint);
        let resp = self.inner.post(&url).json(body).send().await?;
        let text = self.checked_text(resp).await?;
        let json = if text.trim().is_empty() { "{}" } else { &text };
        Ok(serde_json::from_str(json)?)
    }

    /// PUT JSON body, deserialize response into T.
    /// Falls back to deserializing `{}` when the response body is empty.
    pub async fn put_or_empty<T: DeserializeOwned>(&self, path: &str, body: &Value) -> Result<T> {
        let url = format!("{}{path}", self.endpoint);
        let resp = self.inner.put(&url).json(body).send().await?;
        let text = self.checked_text(resp).await?;
        let json = if text.trim().is_empty() { "{}" } else { &text };
        Ok(serde_json::from_str(json)?)
    }

    /// DELETE a resource, deserialize response into T.
    /// Falls back to deserializing `{}` when the response body is empty.
    pub async fn delete<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let url = format!("{}{path}", self.endpoint);
        let resp = self.inner.delete(&url).send().await?;
        let text = self.checked_text(resp).await?;
        let json = if text.trim().is_empty() { "{}" } else { &text };
        Ok(serde_json::from_str(json)?)
    }

    /// DELETE with a JSON body, deserialize response into T.
    /// Falls back to deserializing `{}` when the response body is empty.
    pub async fn delete_with_body<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &Value,
    ) -> Result<T> {
        let url = format!("{}{path}", self.endpoint);
        let resp = self.inner.delete(&url).json(body).send().await?;
        let text = self.checked_text(resp).await?;
        let json = if text.trim().is_empty() { "{}" } else { &text };
        Ok(serde_json::from_str(json)?)
    }

    /// PATCH JSON body, deserialize response into T.
    /// Falls back to deserializing `{}` when the response body is empty.
    pub async fn patch<T: DeserializeOwned>(&self, path: &str, body: &Value) -> Result<T> {
        let url = format!("{}{path}", self.endpoint);
        let resp = self.inner.patch(&url).json(body).send().await?;
        let text = self.checked_text(resp).await?;
        let json = if text.trim().is_empty() { "{}" } else { &text };
        Ok(serde_json::from_str(json)?)
    }

    /// PATCH JSON body with query parameters, deserialize the response into T.
    pub async fn patch_with_query<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, &str)],
        body: &Value,
    ) -> Result<T> {
        let url = format!("{}{path}", self.endpoint);
        let resp = self
            .inner
            .patch(&url)
            .query(params)
            .json(body)
            .send()
            .await?;
        let text = self.checked_text(resp).await?;
        Ok(serde_json::from_str(&text)?)
    }

    /// POST with query params but no body, deserialize response into T.
    /// Falls back to deserializing `{}` when the response body is empty
    /// (common for state-change endpoints that return 200/204 with no content).
    pub async fn post_empty<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, &str)],
    ) -> Result<T> {
        let url = format!("{}{path}", self.endpoint);
        let resp = self.inner.post(&url).query(params).send().await?;
        let text = self.checked_text(resp).await?;
        let json = if text.trim().is_empty() { "{}" } else { &text };
        Ok(serde_json::from_str(json)?)
    }

    /// Validate the HTTP status of a response and read the body as text.
    async fn checked_text(&self, resp: reqwest::Response) -> Result<String> {
        if resp.status().is_success() {
            return Ok(resp.text().await?);
        }
        Err(Self::status_error(resp).await)
    }

    /// POST one protobuf message to a gRPC-web route (`/<package.Service>/<Method>`) and
    /// return the response message. For services the gateway serves only over gRPC.
    pub async fn post_grpc_web(&self, path: &str, message: &[u8]) -> Result<Vec<u8>> {
        let url = format!("{}{path}", self.endpoint);
        let resp = self
            .inner
            .post(&url)
            .header(header::CONTENT_TYPE, "application/grpc-web+proto")
            .header(header::ACCEPT, "application/grpc-web+proto")
            .header("x-grpc-web", "1")
            .body(grpc_web_frame(message))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(Self::status_error(resp).await);
        }
        let header_status = grpc_status_from_headers(resp.headers());
        let body = resp.bytes().await?;
        parse_grpc_web_response(header_status, &body)
    }

    /// Map a non-2xx HTTP response to a [`CxError`].
    async fn status_error(resp: reqwest::Response) -> CxError {
        let status = resp.status();
        let code = status.as_u16();
        let retry_after = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .map(String::from);
        let body = resp.text().await.unwrap_or_default();
        let detail = extract_error_detail(&body);

        match status {
            StatusCode::UNAUTHORIZED => CxError::Auth(match detail {
                Some(d) => format!("{d}. Run `cx profiles add` to update credentials."),
                None => "Invalid or expired API key. Run `cx profiles add` to update credentials."
                    .into(),
            }),
            StatusCode::FORBIDDEN => CxError::Permission(match detail {
                Some(d) => d,
                None => {
                    "You do not have permission for this operation. Check your API key's scopes."
                        .into()
                }
            }),
            StatusCode::TOO_MANY_REQUESTS => CxError::Api {
                status: code,
                message: match (detail, retry_after) {
                    (Some(d), Some(secs)) => format!("{d}. Retry after {secs} seconds."),
                    (Some(d), None) => d,
                    (None, Some(secs)) => {
                        format!("Rate limited by the API. Retry after {secs} seconds.")
                    }
                    (None, None) => "Rate limited by the API. Wait and retry.".into(),
                },
            },
            _ => CxError::Api {
                status: code,
                message: detail.unwrap_or(body),
            },
        }
    }
}

/// Wrap one message in a gRPC-web data frame: flag byte 0, 4-byte big-endian length, message.
fn grpc_web_frame(message: &[u8]) -> Vec<u8> {
    let mut framed = Vec::with_capacity(5 + message.len());
    framed.push(0);
    framed.extend_from_slice(&(message.len() as u32).to_be_bytes());
    framed.extend_from_slice(message);
    framed
}

/// `grpc-status` / `grpc-message` sent as HTTP headers (a trailers-only response).
fn grpc_status_from_headers(headers: &header::HeaderMap) -> Option<(u32, String)> {
    let code = headers
        .get("grpc-status")?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()?;
    let message = headers
        .get("grpc-message")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    Some((code, message))
}

/// Split a gRPC-web response body into its message and status, and turn a non-OK status
/// into an error. A status in the trailer frame wins over one in the HTTP headers.
fn parse_grpc_web_response(header_status: Option<(u32, String)>, body: &[u8]) -> Result<Vec<u8>> {
    let mut message: Option<Vec<u8>> = None;
    let mut status = header_status;
    let mut rest = body;
    while !rest.is_empty() {
        if rest.len() < 5 {
            return Err(grpc_web_malformed("truncated frame header"));
        }
        let flags = rest[0];
        let len = u32::from_be_bytes([rest[1], rest[2], rest[3], rest[4]]) as usize;
        let payload = rest
            .get(5..5 + len)
            .ok_or_else(|| grpc_web_malformed("truncated frame"))?;
        rest = &rest[5 + len..];
        if flags & 0x80 != 0 {
            let trailers = String::from_utf8_lossy(payload);
            let mut code = None;
            let mut text = String::new();
            for line in trailers.lines() {
                let Some((key, value)) = line.split_once(':') else {
                    continue;
                };
                match key.trim().to_ascii_lowercase().as_str() {
                    "grpc-status" => code = value.trim().parse().ok(),
                    "grpc-message" => text = value.trim().to_string(),
                    _ => {}
                }
            }
            if let Some(code) = code {
                status = Some((code, text));
            }
        } else if flags & 0x01 != 0 {
            return Err(grpc_web_malformed("compressed frames are not supported"));
        } else {
            message = Some(payload.to_vec());
        }
    }
    match status {
        Some((0, _)) => Ok(message.unwrap_or_default()),
        Some((code, text)) => Err(grpc_status_error(code, &text)),
        None => message.ok_or_else(|| grpc_web_malformed("no message and no grpc-status")),
    }
}

fn grpc_web_malformed(what: &str) -> CxError {
    CxError::Api {
        status: 502,
        message: format!("Malformed gRPC-web response: {what}"),
    }
}

/// Map a non-OK gRPC status to the error the HTTP equivalent would produce.
fn grpc_status_error(code: u32, raw_message: &str) -> CxError {
    let message = percent_encoding::percent_decode_str(raw_message)
        .decode_utf8_lossy()
        .into_owned();
    let http_status = match code {
        16 => return CxError::Auth(message),
        7 => return CxError::Permission(message),
        3 | 9 | 11 => 400,
        5 => 404,
        6 | 10 => 409,
        8 => 429,
        12 => 501,
        14 => 503,
        4 => 504,
        _ => 500,
    };
    CxError::Api {
        status: http_status,
        message: format!("{message} (gRPC status {code})"),
    }
}

/// Normalize a base endpoint so URL joining always produces a single `/`.
///
/// All request paths in this crate begin with a leading `/`, and URLs are
/// built with `format!("{endpoint}{path}")`. A trailing slash on the endpoint
/// (common for custom/overridden endpoints) would otherwise yield a `//` in the
/// path, which some Coralogix proxies reject (e.g. the metrics endpoint returns
/// 404 for `//metrics/api/v1/...`). Trimming trailing slashes here fixes this
/// for every command at a single chokepoint.
fn normalize_endpoint(endpoint: &str) -> String {
    endpoint.trim_end_matches('/').to_string()
}

/// Extract a human-readable error detail from a response body.
///
/// Tries common JSON error shapes in order:
/// 1. `{"message": "..."}`
/// 2. `{"error": "..."}` (string)
/// 3. `{"error": {"message": "..."}}`
/// 4. `{"detail": "..."}`
///
/// Returns `None` when the body is not JSON, none of the fields are present,
/// or every candidate is an empty string.
pub(crate) fn extract_error_detail(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    let non_empty = |val: &Value| val.as_str().filter(|s| !s.is_empty()).map(String::from);
    non_empty(&v["message"])
        .or_else(|| non_empty(&v["error"]))
        .or_else(|| non_empty(&v["error"]["message"]))
        .or_else(|| non_empty(&v["detail"]))
}

#[cfg(test)]
mod tests {
    use super::{
        cli_user_agent, extract_error_detail, grpc_web_frame, normalize_endpoint,
        parse_grpc_web_response,
    };
    use crate::error::CxError;

    fn trailer_frame(text: &str) -> Vec<u8> {
        let mut frame = vec![0x80];
        frame.extend_from_slice(&(text.len() as u32).to_be_bytes());
        frame.extend_from_slice(text.as_bytes());
        frame
    }

    #[test]
    fn grpc_web_frame_prefixes_flag_and_length() {
        assert_eq!(
            grpc_web_frame(&[0x08, 0x03]),
            vec![0, 0, 0, 0, 2, 0x08, 0x03]
        );
        assert_eq!(grpc_web_frame(&[]), vec![0, 0, 0, 0, 0]);
    }

    #[test]
    fn grpc_web_response_returns_message_on_ok_trailer() {
        let mut body = grpc_web_frame(&[0x0a, 0x01, 0x41]);
        body.extend(trailer_frame("grpc-status:0\r\ngrpc-message:\r\n"));
        assert_eq!(
            parse_grpc_web_response(None, &body).unwrap(),
            vec![0x0a, 0x01, 0x41]
        );
    }

    #[test]
    fn grpc_web_trailers_only_error_from_headers() {
        let err = parse_grpc_web_response(Some((3, "bad%20dashboard".into())), &[]).unwrap_err();
        match err {
            CxError::Api { status, message } => {
                assert_eq!(status, 400);
                assert_eq!(message, "bad dashboard (gRPC status 3)");
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn grpc_web_trailer_frame_error_maps_permission() {
        let body = trailer_frame("grpc-status: 7\r\ngrpc-message: denied\r\n");
        let err = parse_grpc_web_response(Some((0, String::new())), &body).unwrap_err();
        assert!(matches!(err, CxError::Permission(m) if m == "denied"));
    }

    #[test]
    fn grpc_web_rejects_truncated_and_compressed_frames() {
        assert!(parse_grpc_web_response(None, &[0, 0, 0, 0, 9, 1]).is_err());
        assert!(parse_grpc_web_response(None, &[1, 0, 0, 0, 0]).is_err());
        assert!(parse_grpc_web_response(None, &[]).is_err());
    }

    #[test]
    fn user_agent_uses_detected_agent_environment_variable() {
        assert_eq!(cli_user_agent(Some("CURSOR_AGENT")), "cx-cli/cursor_agent");
        assert_eq!(cli_user_agent(Some("CLAUDE_CODE")), "cx-cli/claude_code");
        assert_eq!(cli_user_agent(None), "cx-cli/direct");
    }

    #[test]
    fn trims_single_trailing_slash() {
        assert_eq!(
            normalize_endpoint("https://api.eu1.coralogix.com/"),
            "https://api.eu1.coralogix.com"
        );
    }

    #[test]
    fn trims_multiple_trailing_slashes() {
        assert_eq!(
            normalize_endpoint("https://api.eu1.coralogix.com///"),
            "https://api.eu1.coralogix.com"
        );
    }

    #[test]
    fn leaves_endpoint_without_trailing_slash_unchanged() {
        assert_eq!(
            normalize_endpoint("https://api.eu1.coralogix.com"),
            "https://api.eu1.coralogix.com"
        );
    }

    #[test]
    fn prefers_top_level_message() {
        let body = r#"{"message":"primary","error":"secondary","detail":"tertiary"}"#;
        assert_eq!(extract_error_detail(body).as_deref(), Some("primary"));
    }

    #[test]
    fn falls_back_to_error_string() {
        let body = r#"{"error":"Token expired"}"#;
        assert_eq!(extract_error_detail(body).as_deref(), Some("Token expired"));
    }

    #[test]
    fn falls_back_to_nested_error_message() {
        let body = r#"{"error":{"message":"User lacks role"}}"#;
        assert_eq!(
            extract_error_detail(body).as_deref(),
            Some("User lacks role")
        );
    }

    #[test]
    fn falls_back_to_detail() {
        let body = r#"{"detail":"resource not found"}"#;
        assert_eq!(
            extract_error_detail(body).as_deref(),
            Some("resource not found")
        );
    }

    #[test]
    fn empty_strings_are_skipped() {
        let body = r#"{"message":"","error":"actual"}"#;
        assert_eq!(extract_error_detail(body).as_deref(), Some("actual"));
    }

    #[test]
    fn returns_none_for_non_json() {
        assert_eq!(extract_error_detail("plain text"), None);
        assert_eq!(extract_error_detail(""), None);
    }

    #[test]
    fn returns_none_when_no_recognized_fields() {
        let body = r#"{"code":42,"trace_id":"abc"}"#;
        assert_eq!(extract_error_detail(body), None);
    }

    #[test]
    fn returns_none_when_error_object_has_no_message() {
        let body = r#"{"error":{"code":"E_BAD"}}"#;
        assert_eq!(extract_error_detail(body), None);
    }
}
