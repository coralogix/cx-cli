//! Hosted Grafana dashboards, read through Grafana's HTTP API behind the
//! Coralogix Grafana proxy (`<api>/grafana/api`). Read-only.

use std::collections::HashMap;

use futures::stream::{self, StreamExt};
use serde::Serialize;
use serde_json::{json, Value};

use crate::api_client::CxClient;
use crate::error::{CxError, Result};

/// Grafana's HTTP API, served by the Grafana proxy on the API host.
const GRAFANA_API_PATH: &str = "/grafana/api";

/// Library panels resolved per dashboard; the rest get a `libraryPanelError`.
pub const MAX_LIBRARY_PANELS: usize = 50;
/// Each call makes the proxy check permissions, so don't burst.
const LIBRARY_PANEL_CONCURRENCY: usize = 5;

/// Extra single-word Grafana searches per query (Grafana only matches a title substring).
const MAX_SEARCH_WORDS: usize = 5;

/// The phrase itself, then each significant word not already covered.
pub fn search_terms(query: &str) -> Vec<String> {
    let phrase = query.trim();
    let phrase_lower = phrase.to_lowercase();
    let mut terms = vec![phrase.to_string()];
    let mut words: Vec<String> = Vec::new();
    for word in phrase_lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() > 1)
    {
        if word == phrase_lower {
            continue;
        }
        if !words.iter().any(|w| w == word) {
            words.push(word.to_string());
        }
    }
    terms.extend(words.into_iter().take(MAX_SEARCH_WORDS));
    terms
}

/// One Grafana search hit, as returned by `cx dashboards search`.
#[derive(Debug, Clone, Serialize)]
pub struct GrafanaSearchHit {
    pub dashboard_id: String,
    pub dashboard_name: Option<String>,
    pub dashboard_folder: Option<String>,
    pub url: Option<String>,
}

pub struct GrafanaApi<'a> {
    client: &'a CxClient,
}

impl<'a> GrafanaApi<'a> {
    pub fn new(client: &'a CxClient) -> Self {
        Self { client }
    }

    /// GET a Grafana API path and parse it as JSON.
    async fn get_json(&self, path: &str, params: &[(&str, &str)]) -> Result<Value> {
        let text = self
            .client
            .get_raw(&format!("{GRAFANA_API_PATH}{path}"), params, &[])
            .await?;
        parse_grafana_json(&text)
    }

    /// Search dashboards whose title contains `query` (case-insensitive).
    pub async fn search(&self, query: &str, limit: u32) -> Result<Vec<Value>> {
        let limit = limit.to_string();
        let v = self
            .get_json(
                "/search",
                &[("query", query), ("type", "dash-db"), ("limit", &limit)],
            )
            .await?;
        match v {
            Value::Array(hits) => Ok(hits),
            other => Err(CxError::Api {
                status: 200,
                message: format!("Grafana search returned {other}, not a list"),
            }),
        }
    }

    /// Search per word as well as the whole phrase, merged by uid.
    ///
    /// A title with the whole phrase ranks first, then by how many words it has.
    pub async fn search_ranked(&self, query: &str, limit: u32) -> Result<Vec<GrafanaSearchHit>> {
        let terms = search_terms(query);
        let pages = futures::future::join_all(terms.iter().map(|t| self.search(t, limit))).await;
        rank_search_pages(pages, limit)
    }

    /// Get a dashboard (`{dashboard, meta}`) by uid, with library panels filled in.
    pub async fn get(&self, uid: &str) -> Result<Value> {
        let mut resp = self
            .get_json(&format!("/dashboards/uid/{uid}"), &[])
            .await?;
        if let Some(dashboard) = resp.get_mut("dashboard") {
            self.inline_library_panels(dashboard).await;
        }
        Ok(resp)
    }

    /// The panel model of a library panel.
    async fn library_panel(&self, uid: &str) -> Result<Value> {
        let resp = self
            .get_json(&format!("/library-elements/{uid}"), &[])
            .await?;
        resp.pointer("/result/model")
            .cloned()
            .ok_or_else(|| CxError::Api {
                status: 200,
                message: "library element has no result.model".into(),
            })
    }

    /// Replace each library panel reference with the library's current model.
    ///
    /// The dashboard's saved copy of a library panel usually has no queries,
    /// and Grafana renders the library's model anyway.
    async fn inline_library_panels(&self, dashboard: &mut Value) {
        let uids = library_panel_uids(dashboard);
        let to_fetch = &uids[..uids.len().min(MAX_LIBRARY_PANELS)];
        let mut models: HashMap<String, std::result::Result<Value, String>> =
            stream::iter(to_fetch.iter().cloned())
                .map(|uid| async move {
                    let model = self
                        .library_panel(&uid)
                        .await
                        .map_err(|e| format!("Could not fetch this library panel ({e})"));
                    (uid, model)
                })
                .buffer_unordered(LIBRARY_PANEL_CONCURRENCY)
                .collect()
                .await;
        for uid in uids.iter().skip(MAX_LIBRARY_PANELS) {
            models.insert(
                uid.clone(),
                Err(format!(
                    "Not resolved: the dashboard has more than {MAX_LIBRARY_PANELS} \
                     library panels, so this panel's queries were not fetched"
                )),
            );
        }
        apply_library_models(dashboard, &models);
    }
}

/// Parse a Grafana API body. The proxy answers rejected credentials with a
/// redirect to its HTML login page, so an HTML body is an auth failure.
pub fn parse_grafana_json(text: &str) -> Result<Value> {
    serde_json::from_str(text).map_err(|e| {
        if text.trim_start().starts_with('<') {
            CxError::Auth(
                "Grafana did not return JSON (it likely redirected to its login page): \
                 hosted Grafana did not accept this profile's credentials"
                    .into(),
            )
        } else {
            CxError::Json(e)
        }
    })
}

/// Merge search pages (whole phrase first, then per word) by uid, best first.
/// Only a failed whole-phrase search is an error; failed word searches are skipped.
pub fn rank_search_pages(
    pages: Vec<Result<Vec<Value>>>,
    limit: u32,
) -> Result<Vec<GrafanaSearchHit>> {
    let phrase_weight = pages.len();
    let mut order: Vec<String> = Vec::new();
    let mut hits: HashMap<String, (Value, usize)> = HashMap::new();
    for (index, page) in pages.into_iter().enumerate() {
        let page = match page {
            Ok(page) => page,
            Err(e) if index == 0 => return Err(e),
            Err(_) => continue,
        };
        for hit in page {
            let Some(uid) = hit.get("uid").and_then(Value::as_str).map(String::from) else {
                continue;
            };
            let weight = if index == 0 { phrase_weight } else { 1 };
            match hits.get_mut(&uid) {
                Some((_, score)) => *score += weight,
                None => {
                    order.push(uid.clone());
                    hits.insert(uid, (hit, weight));
                }
            }
        }
    }
    // Stable sort keeps Grafana's own order among equal scores.
    order.sort_by_key(|uid| std::cmp::Reverse(hits[uid].1));
    order.truncate(limit as usize);
    Ok(order
        .into_iter()
        .map(|uid| {
            let (hit, _) = &hits[&uid];
            let s = |k: &str| hit.get(k).and_then(Value::as_str).map(String::from);
            GrafanaSearchHit {
                dashboard_name: s("title"),
                dashboard_folder: s("folderTitle"),
                url: s("url"),
                dashboard_id: uid,
            }
        })
        .collect())
}

/// Every panel in a dashboard: top-level, nested in rows, and the legacy `rows` schema.
fn for_each_panel(dashboard: &mut Value, f: &mut impl FnMut(&mut Value)) {
    fn walk(panels: &mut Value, f: &mut impl FnMut(&mut Value)) {
        if let Some(arr) = panels.as_array_mut() {
            for panel in arr {
                f(panel);
                if let Some(nested) = panel.get_mut("panels") {
                    walk(nested, f);
                }
            }
        }
    }
    if let Some(panels) = dashboard.get_mut("panels") {
        walk(panels, f);
    }
    if let Some(rows) = dashboard.get_mut("rows").and_then(Value::as_array_mut) {
        for row in rows {
            if let Some(panels) = row.get_mut("panels") {
                walk(panels, f);
            }
        }
    }
}

/// Distinct library panel uids a dashboard references, in order.
pub fn library_panel_uids(dashboard: &Value) -> Vec<String> {
    let mut dashboard = dashboard.clone();
    let mut uids: Vec<String> = Vec::new();
    for_each_panel(&mut dashboard, &mut |panel| {
        if let Some(uid) = panel.pointer("/libraryPanel/uid").and_then(Value::as_str) {
            if !uids.iter().any(|u| u == uid) {
                uids.push(uid.to_string());
            }
        }
    });
    uids
}

/// Merge each library panel's model into its references; the panel keeps
/// its `id`, `gridPos` and `libraryPanel`. A failed fetch becomes `libraryPanelError`.
pub fn apply_library_models(
    dashboard: &mut Value,
    models: &HashMap<String, std::result::Result<Value, String>>,
) {
    for_each_panel(dashboard, &mut |panel| {
        let Some(uid) = panel.pointer("/libraryPanel/uid").and_then(Value::as_str) else {
            return;
        };
        let Some(model) = models.get(uid) else {
            return;
        };
        let Some(obj) = panel.as_object_mut() else {
            return;
        };
        match model {
            Err(msg) => {
                obj.insert("libraryPanelError".into(), json!(msg));
            }
            Ok(Value::Object(model)) => {
                for (k, v) in model {
                    if !matches!(k.as_str(), "id" | "gridPos" | "libraryPanel") {
                        obj.insert(k.clone(), v.clone());
                    }
                }
            }
            Ok(_) => {
                obj.insert(
                    "libraryPanelError".into(),
                    json!("Library panel model is not an object"),
                );
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_terms_dedupe_and_cap_words() {
        assert_eq!(
            search_terms("Kafka consumer lag for kafka a b c d"),
            vec![
                "Kafka consumer lag for kafka a b c d",
                "kafka",
                "consumer",
                "lag",
                "for"
            ]
        );
        assert_eq!(search_terms("kafka"), vec!["kafka"]);
    }

    #[test]
    fn html_body_is_auth_error_other_parse_failures_are_json_errors() {
        assert!(matches!(
            parse_grafana_json("  <html>login</html>"),
            Err(CxError::Auth(_))
        ));
        assert!(matches!(
            parse_grafana_json("{\"dashboard\": "),
            Err(CxError::Json(_))
        ));
        assert_eq!(parse_grafana_json("[1]").unwrap(), json!([1]));
    }

    fn page(uids: &[&str]) -> Result<Vec<Value>> {
        Ok(uids.iter().map(|u| json!({"uid": u})).collect())
    }

    fn boom() -> Result<Vec<Value>> {
        Err(CxError::Api {
            status: 500,
            message: "boom".into(),
        })
    }

    #[test]
    fn rank_skips_failed_word_searches() {
        let hits = rank_search_pages(vec![page(&["a"]), boom(), page(&["b", "a"])], 10).unwrap();
        let ids: Vec<_> = hits.iter().map(|h| h.dashboard_id.as_str()).collect();
        assert_eq!(ids, vec!["a", "b"]);
    }

    #[test]
    fn rank_fails_when_phrase_search_fails() {
        assert!(rank_search_pages(vec![boom(), page(&["a"])], 10).is_err());
    }

    #[test]
    fn library_panels_inlined_in_rows_and_legacy_rows() {
        let mut dash = json!({
            "panels": [
                {"id": 1, "type": "row", "panels": [
                    {"id": 2, "gridPos": {"x": 0}, "libraryPanel": {"uid": "lp1", "name": "n"}}
                ]},
                {"id": 3, "libraryPanel": {"uid": "lp2"}}
            ],
            "rows": [{"panels": [{"id": 4, "libraryPanel": {"uid": "lp1"}}]}]
        });
        assert_eq!(library_panel_uids(&dash), vec!["lp1", "lp2"]);
        let models = HashMap::from([
            (
                "lp1".to_string(),
                Ok(json!({"id": 99, "gridPos": {"x": 9}, "title": "CPU",
                          "targets": [{"expr": "up"}]})),
            ),
            ("lp2".to_string(), Err("boom".to_string())),
        ]);
        apply_library_models(&mut dash, &models);
        let p2 = &dash["panels"][0]["panels"][0];
        assert_eq!(p2["id"], 2);
        assert_eq!(p2["gridPos"]["x"], 0);
        assert_eq!(p2["title"], "CPU");
        assert_eq!(p2["targets"][0]["expr"], "up");
        assert_eq!(p2["libraryPanel"]["uid"], "lp1");
        assert_eq!(dash["panels"][1]["libraryPanelError"], "boom");
        assert_eq!(dash["rows"][0]["panels"][0]["targets"][0]["expr"], "up");
    }
}
