//! Search and fetch official Coralogix product documentation.
//!
//! Search ranks the two files the docs portal publishes, the page index and the
//! section index (see `rank`). Both are cached on disk for an hour.

mod rank;

use std::path::Path;
use std::time::{Duration, SystemTime};

use anyhow::{bail, Context, Result};
use serde::Serialize;
use serde_json::Value;
use url::Url;

use crate::commands::completions::write_atomically;
use crate::config::OutputFormat;
use crate::render;

const DOCS_BASE_URL: &str = "https://coralogix.com/docs";
/// Docs resources that are not pages and are fetched as-is (no `.md` suffix).
const NON_PAGE_EXTENSIONS: &[&str] = &[".txt", ".json"];
// The docs CDN rejects reqwest's default user agent. Keep the cx identity as
// a product token while using a curl-compatible leading token.
const DOCS_USER_AGENT: &str = concat!("curl/8.0 cx-cli/", env!("CARGO_PKG_VERSION"));
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(30);
/// Cached index files are used without a download while both are younger than this.
const FRESH_FOR: Duration = Duration::from_secs(3600);

/// A docs index file: where the site serves it, its name in the cache folder,
/// and the list and per-entry string key the search reads.
struct IndexFile {
    path: &'static str,
    file: &'static str,
    list: &'static str,
    key: &'static str,
}

const PAGE_INDEX: IndexFile = IndexFile {
    path: "docs-index.json",
    file: "docs-index.json",
    list: "pages",
    key: "url",
};
const SECTION_INDEX: IndexFile = IndexFile {
    path: "search/search_index.json",
    file: "search_index.json",
    list: "docs",
    key: "location",
};

#[derive(Debug, Serialize)]
struct FetchDocResult {
    suffix: String,
    body: String,
}

/// Normalize a docs page URL (strip `.md`, trailing `/index`, trailing slash).
pub fn page_url(url: &str) -> String {
    let mut url = url.trim().trim_end_matches('/').to_string();
    if url.ends_with(".md") {
        url.truncate(url.len() - 3);
    }
    if url.ends_with("/index") {
        url.truncate(url.len() - 6);
    }
    if url.is_empty() {
        DOCS_BASE_URL.to_string()
    } else {
        url
    }
}

/// Path under `/docs/`, preserving the suffix supplied by the docs index.
pub fn docs_suffix(url: &str) -> String {
    let path = Url::parse(url.trim())
        .ok()
        .map(|u| u.path().trim_end_matches('/').to_string())
        .unwrap_or_default();
    let prefix = "/docs";
    let path = path.strip_prefix(prefix).unwrap_or(&path);
    path.trim_start_matches('/').to_string()
}

/// Validate and normalize a docs path suffix from `cx docs search`, or a full
/// docs link such as one inside a fetched page.
///
/// Strips a leading `/` or `docs/`, a trailing `/`, and any `#fragment` or
/// `?query` (agents often paste heading links).
pub fn normalize_suffix(value: &str) -> Result<String> {
    let value = value
        .strip_prefix(DOCS_BASE_URL)
        .and_then(|path| path.strip_prefix('/'))
        .unwrap_or(value);
    if value.starts_with("http://") || value.starts_with("https://") {
        bail!(
            "expected a path suffix from `cx docs search` (e.g. user-guides/foo) \
             or a {DOCS_BASE_URL}/ link"
        );
    }
    let mut suffix = value.trim();
    if let Some(idx) = suffix.find(['#', '?']) {
        suffix = &suffix[..idx];
    }
    let suffix = suffix.trim_start_matches('/');
    let suffix = suffix.strip_prefix("docs/").unwrap_or(suffix);
    Ok(suffix.trim_end_matches('/').to_string())
}

/// Page URL for a normalized docs suffix; the empty suffix is the docs root.
pub fn page_url_from_suffix(suffix: &str) -> Result<String> {
    let suffix = normalize_suffix(suffix)?;
    if suffix.is_empty() {
        Ok(DOCS_BASE_URL.to_string())
    } else {
        Ok(format!("{DOCS_BASE_URL}/{suffix}"))
    }
}

/// Markdown URL for a docs resource. The portal serves pages as `<page>.md`
/// (`index.md` for the docs root); a plain page path returns HTML, and
/// `<page>/index.md` is not served. Non-page files such as `llms-full.txt`
/// and `docs-index.json` are fetched as-is.
pub fn md_url(url: &str) -> String {
    let url = url.trim().trim_end_matches('/');
    if NON_PAGE_EXTENSIONS.iter().any(|ext| url.ends_with(ext)) {
        return url.to_string();
    }
    let page = page_url(url);
    if page == DOCS_BASE_URL {
        format!("{page}/index.md")
    } else {
        format!("{page}.md")
    }
}

fn docs_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(DOCS_USER_AGENT)
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(TOTAL_TIMEOUT)
        .build()
        .context("failed to build documentation HTTP client")
}

async fn get(client: &reqwest::Client, url: &str) -> Result<reqwest::Response> {
    let response = client
        .get(url)
        .send()
        .await
        .with_context(|| format!("failed to request {url}"))?;
    let status = response.status();
    if !status.is_success() {
        bail!("HTTP {status} for {url}");
    }
    Ok(response)
}

/// An index file parses when it is a JSON object whose `list` is a non-empty
/// array of entries that each have a string `key`. Returns that array.
fn parse(bytes: &[u8], list: &str, key: &str) -> Option<Vec<Value>> {
    let Value::Object(mut doc) = serde_json::from_slice(bytes).ok()? else {
        return None;
    };
    let Value::Array(entries) = doc.remove(list)? else {
        return None;
    };
    let valid = !entries.is_empty()
        && entries
            .iter()
            .all(|entry| entry.get(key).is_some_and(Value::is_string));
    valid.then_some(entries)
}

/// A cached file's entries and age, or `None` when it is missing or unusable.
/// The age is `None` when the file is dated in the future.
///
/// The cache holds the site's files as downloaded, so it has no version of its
/// own: `parse` checks for exactly what this version of cx reads. A file that
/// fails (truncated, corrupt, another layout) is deleted.
fn read_cached(dir: &Path, index: &IndexFile) -> Option<(Vec<Value>, Option<Duration>)> {
    let path = dir.join(index.file);
    let bytes = std::fs::read(&path).ok()?;
    let Some(entries) = parse(&bytes, index.list, index.key) else {
        let _ = std::fs::remove_file(&path);
        return None;
    };
    let modified = std::fs::metadata(&path).ok()?.modified().ok()?;
    Some((entries, SystemTime::now().duration_since(modified).ok()))
}

async fn download(
    client: &reqwest::Client,
    base: &str,
    index: &IndexFile,
) -> Result<(Vec<u8>, Vec<Value>)> {
    let url = format!("{base}/{}", index.path);
    let bytes = get(client, &url)
        .await?
        .bytes()
        .await
        .with_context(|| format!("failed to read body from {url}"))?;
    let entries = parse(&bytes, index.list, index.key).with_context(|| {
        format!(
            "{url} has no `{}` list of entries with a `{}`",
            index.list, index.key
        )
    })?;
    Ok((bytes.into(), entries))
}

fn age_text(age: Duration) -> String {
    match age.as_secs() / 60 {
        minutes @ 0..120 => format!("{minutes} min"),
        minutes @ 120..2880 => format!("{} h", minutes / 60),
        minutes => format!("{} days", minutes / 1440),
    }
}

/// The page index's `pages` and the section index's `docs`, from `dir` while
/// both cached files are fresh, else downloaded from `base` (and cached when both
/// parse). When the download fails, an old cache is used and the third value is
/// the warning to print.
async fn load_indexes(
    dir: Option<&Path>,
    base: &str,
) -> Result<(Vec<Value>, Vec<Value>, Option<String>)> {
    let cached = dir.and_then(|dir| {
        Some((
            read_cached(dir, &PAGE_INDEX)?,
            read_cached(dir, &SECTION_INDEX)?,
        ))
    });
    match cached {
        Some(((pages, Some(a)), (sections, Some(b)))) if a < FRESH_FOR && b < FRESH_FOR => {
            return Ok((pages, sections, None));
        }
        _ => {}
    }

    let client = docs_client()?;
    let (pages, sections) = tokio::join!(
        download(&client, base, &PAGE_INDEX),
        download(&client, base, &SECTION_INDEX)
    );
    let err = match pages.and_then(|pages| Ok((pages, sections?))) {
        Ok(((page_bytes, pages), (section_bytes, sections))) => {
            if let Some(dir) = dir {
                // Best effort: when the folder is not writable, the next run downloads again.
                let _ = write_atomically(&dir.join(PAGE_INDEX.file), &page_bytes);
                let _ = write_atomically(&dir.join(SECTION_INDEX.file), &section_bytes);
            }
            return Ok((pages, sections, None));
        }
        Err(err) => err,
    };

    let Some(((pages, a), (sections, b))) = cached else {
        return Err(err);
    };
    let age = match a.zip(b) {
        Some((a, b)) => format!("from {} ago", age_text(a.max(b))),
        None => "dated in the future".to_string(),
    };
    let warning =
        format!("warning: could not refresh the docs index ({err:#}); using the cached copy {age}");
    Ok((pages, sections, Some(warning)))
}

pub async fn run_search(query: &str, limit: u32, output: OutputFormat) -> Result<()> {
    let query = query.trim();
    if query.is_empty() {
        bail!("query is required");
    }
    let limit = limit.clamp(1, 20) as usize;

    let dir = crate::config::config_dir()
        .ok()
        .map(|dir| dir.join("cache").join("docs"));
    let (pages, sections, warning) = load_indexes(dir.as_deref(), DOCS_BASE_URL).await?;
    if let Some(warning) = warning {
        eprintln!("{warning}");
    }
    let hits = rank::Index::build(&pages, &sections).search(query, limit);
    if hits.is_empty() {
        bail!("no docs matched {query:?}: matching uses whole words and ignores common words; try other words");
    }

    match output {
        OutputFormat::Text => {
            for hit in &hits {
                println!("{}", hit.line());
            }
        }
        OutputFormat::Json => render::render_json(&rows(&hits)?)?,
        OutputFormat::Toon => render::render_toon(&rows(&hits)?)?,
    }
    Ok(())
}

fn rows(hits: &[rank::Hit]) -> Result<Vec<Value>> {
    Ok(hits
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<_, _>>()?)
}

pub async fn run_fetch(suffix: &str, output: OutputFormat) -> Result<()> {
    let md = md_url(&page_url_from_suffix(suffix)?);
    let body = get(&docs_client()?, &md)
        .await?
        .text()
        .await
        .with_context(|| format!("failed to read body from {md}"))?;
    let result = FetchDocResult {
        suffix: docs_suffix(&md),
        body: body.trim().to_string(),
    };

    match output {
        OutputFormat::Text => {
            println!("Path: {}\n", result.suffix);
            println!("{}", result.body);
        }
        OutputFormat::Json => {
            render::render_json_auto(&[serde_json::to_value(&result)?])?;
        }
        OutputFormat::Toon => {
            render::render_toon(&[serde_json::to_value(&result)?])?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docs_suffix_strips_docs_prefix() {
        assert_eq!(
            docs_suffix("https://coralogix.com/docs/foo/bar/"),
            "foo/bar"
        );
    }

    #[test]
    fn normalize_suffix_strips_leading_slash_and_docs_prefix() {
        assert_eq!(
            normalize_suffix("/docs/user-guides/foo").unwrap(),
            "user-guides/foo"
        );
    }

    #[test]
    fn normalize_suffix_accepts_docs_links_only() {
        assert_eq!(
            normalize_suffix("https://coralogix.com/docs/user-guides/logs.md#x").unwrap(),
            "user-guides/logs.md"
        );
        for url in [
            "https://example.com/docs/user-guides/logs",
            "https://coralogix.com/blog/logs",
            "https://coralogix.com.example.com/docs/logs",
            "https://coralogix.com/docs/https://example.com/logs",
        ] {
            assert!(normalize_suffix(url).is_err(), "{url}");
        }
    }

    #[test]
    fn normalize_suffix_strips_fragment_query_and_trailing_slash() {
        assert_eq!(
            normalize_suffix("user-guides/alerting/introduction-to-alerts#overview").unwrap(),
            "user-guides/alerting/introduction-to-alerts"
        );
        assert_eq!(
            normalize_suffix("user-guides/foo/?x=1").unwrap(),
            "user-guides/foo"
        );
        assert_eq!(
            normalize_suffix("user-guides/foo/").unwrap(),
            "user-guides/foo"
        );
        assert_eq!(normalize_suffix("/").unwrap(), "");
    }

    #[test]
    fn page_url_from_suffix_maps_empty_to_docs_root() {
        assert_eq!(page_url_from_suffix("").unwrap(), DOCS_BASE_URL);
        assert_eq!(page_url_from_suffix("/").unwrap(), DOCS_BASE_URL);
        assert_eq!(
            page_url_from_suffix("docs/user-guides/foo/").unwrap(),
            "https://coralogix.com/docs/user-guides/foo"
        );
    }

    #[test]
    fn page_url_strips_md_and_index() {
        assert_eq!(
            page_url("https://coralogix.com/docs/foo/index.md"),
            "https://coralogix.com/docs/foo"
        );
    }

    #[test]
    fn md_url_appends_md_to_plain_page_path() {
        // Example from `cx docs fetch --help`.
        let page = page_url_from_suffix("user-guides/data_exploration/spans/").unwrap();
        assert_eq!(
            md_url(&page),
            "https://coralogix.com/docs/user-guides/data_exploration/spans.md"
        );
        assert_eq!(
            md_url("https://coralogix.com/docs/user-guides/alerting/introduction-to-alerts"),
            "https://coralogix.com/docs/user-guides/alerting/introduction-to-alerts.md"
        );
    }

    #[test]
    fn md_url_keeps_suffixes_from_search() {
        // Older `cx docs search` versions printed suffixes ending in `.md`.
        let page = page_url_from_suffix("user-guides/aaa/access-control/permissions.md").unwrap();
        assert_eq!(
            md_url(&page),
            "https://coralogix.com/docs/user-guides/aaa/access-control/permissions.md"
        );
    }

    #[test]
    fn md_url_maps_docs_root_to_index() {
        assert_eq!(
            md_url(&page_url_from_suffix("").unwrap()),
            "https://coralogix.com/docs/index.md"
        );
        // Older `cx docs search` versions listed the root as `index.md`.
        assert_eq!(
            md_url(&page_url_from_suffix("index.md").unwrap()),
            "https://coralogix.com/docs/index.md"
        );
    }

    #[test]
    fn md_url_strips_page_index() {
        // The portal serves `<page>.md`, not `<page>/index.md`.
        for suffix in ["user-guides/foo/index", "user-guides/foo/index.md"] {
            assert_eq!(
                md_url(&page_url_from_suffix(suffix).unwrap()),
                "https://coralogix.com/docs/user-guides/foo.md"
            );
        }
    }

    #[test]
    fn md_url_strips_fragment_from_pasted_heading_link() {
        assert_eq!(
            md_url(
                &page_url_from_suffix("user-guides/alerting/introduction-to-alerts#overview")
                    .unwrap()
            ),
            "https://coralogix.com/docs/user-guides/alerting/introduction-to-alerts.md"
        );
    }

    #[test]
    fn md_url_keeps_non_page_resources() {
        for file in [
            "llms-full.txt",
            "docs-index.json",
            "search/search_index.json",
        ] {
            assert_eq!(
                md_url(&page_url_from_suffix(file).unwrap()),
                format!("https://coralogix.com/docs/{file}")
            );
        }
    }

    #[test]
    fn md_url_keeps_dotted_page_names() {
        // Page names can contain dots; only known non-page extensions pass through.
        assert_eq!(
            md_url("https://coralogix.com/docs/user-guides/https/support-for-incident.io"),
            "https://coralogix.com/docs/user-guides/https/support-for-incident.io.md"
        );
    }

    // ── Cache ────────────────────────────────────────────────────────────────

    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const PAGES_V1: &str = r#"{"pages": [{"url": "https://coralogix.com/docs/a/", "title": "A"}]}"#;
    const SECTIONS_V1: &str = r#"{"docs": [{"location": "a/", "title": "A", "text": "alpha"}]}"#;
    const PAGES_V2: &str = r#"{"pages": [{"url": "https://coralogix.com/docs/b/", "title": "B"}]}"#;
    const SECTIONS_V2: &str = r#"{"docs": [{"location": "b/", "title": "B", "text": "beta"}]}"#;

    /// A fresh cache folder holding `pages` and `sections`, last written `age` ago.
    fn cache_dir(pages: &str, sections: &str, age: Duration) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("cx-docs-cache-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        for (file, body) in [(PAGE_INDEX.file, pages), (SECTION_INDEX.file, sections)] {
            let path = dir.join(file);
            std::fs::write(&path, body).unwrap();
            std::fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(SystemTime::now() - age)
                .unwrap();
        }
        dir
    }

    fn cached_files(dir: &Path) -> (String, String) {
        let read = |file| std::fs::read_to_string(dir.join(file)).unwrap();
        (read(PAGE_INDEX.file), read(SECTION_INDEX.file))
    }

    async fn serve(pages: ResponseTemplate, sections: ResponseTemplate, calls: u64) -> MockServer {
        rustls::crypto::ring::default_provider()
            .install_default()
            .ok();
        let server = MockServer::start().await;
        for (route, response) in [
            ("/docs-index.json", pages),
            ("/search/search_index.json", sections),
        ] {
            Mock::given(method("GET"))
                .and(path(route))
                .respond_with(response)
                .expect(calls)
                .mount(&server)
                .await;
        }
        server
    }

    fn ok(body: &str) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_string(body)
    }

    fn first_url(pages: &[Value]) -> &str {
        pages[0]["url"].as_str().unwrap()
    }

    const MINUTE: Duration = Duration::from_secs(60);

    #[tokio::test]
    async fn fresh_cache_makes_no_request() {
        let dir = cache_dir(PAGES_V1, SECTIONS_V1, MINUTE);
        let server = serve(ok(PAGES_V2), ok(SECTIONS_V2), 0).await;
        let (pages, _, warning) = load_indexes(Some(&dir), &server.uri()).await.unwrap();
        assert_eq!(first_url(&pages), "https://coralogix.com/docs/a/");
        assert!(warning.is_none());
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn expired_cache_is_downloaded_again() {
        let dir = cache_dir(PAGES_V1, SECTIONS_V1, 61 * MINUTE);
        let server = serve(ok(PAGES_V2), ok(SECTIONS_V2), 1).await;
        let (pages, sections, warning) = load_indexes(Some(&dir), &server.uri()).await.unwrap();
        assert_eq!(first_url(&pages), "https://coralogix.com/docs/b/");
        assert_eq!(sections[0]["location"], "b/");
        assert!(warning.is_none());
        assert_eq!(cached_files(&dir), (PAGES_V2.into(), SECTIONS_V2.into()));
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn failed_download_falls_back_to_the_cache() {
        let dir = cache_dir(PAGES_V1, SECTIONS_V1, 180 * MINUTE);
        let server = serve(ResponseTemplate::new(503), ok(SECTIONS_V2), 1).await;
        let (pages, _, warning) = load_indexes(Some(&dir), &server.uri()).await.unwrap();
        assert_eq!(first_url(&pages), "https://coralogix.com/docs/a/");
        let warning = warning.unwrap();
        assert!(warning.contains("HTTP 503"), "{warning}");
        assert!(
            warning.ends_with("using the cached copy from 3 h ago"),
            "{warning}"
        );
        assert_eq!(cached_files(&dir), (PAGES_V1.into(), SECTIONS_V1.into()));
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn corrupt_cache_is_downloaded_again() {
        let dir = cache_dir("{not json", SECTIONS_V1, MINUTE);
        let server = serve(ok(PAGES_V2), ok(SECTIONS_V2), 1).await;
        let (pages, _, warning) = load_indexes(Some(&dir), &server.uri()).await.unwrap();
        assert_eq!(first_url(&pages), "https://coralogix.com/docs/b/");
        assert!(warning.is_none());
        assert_eq!(cached_files(&dir), (PAGES_V2.into(), SECTIONS_V2.into()));
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn corrupt_cache_file_is_deleted_when_the_download_fails() {
        let dir = cache_dir("{not json", SECTIONS_V1, MINUTE);
        let server = serve(ResponseTemplate::new(503), ok(SECTIONS_V2), 1).await;
        assert!(load_indexes(Some(&dir), &server.uri()).await.is_err());
        assert!(!dir.join(PAGE_INDEX.file).exists());
        assert!(dir.join(SECTION_INDEX.file).exists());
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn one_unparseable_download_replaces_neither_file() {
        let dir = cache_dir(PAGES_V1, SECTIONS_V1, 61 * MINUTE);
        let server = serve(ok(PAGES_V2), ok(r#"{"docs": []}"#), 1).await;
        let (pages, _, warning) = load_indexes(Some(&dir), &server.uri()).await.unwrap();
        assert_eq!(first_url(&pages), "https://coralogix.com/docs/a/");
        assert!(warning.is_some());
        assert_eq!(cached_files(&dir), (PAGES_V1.into(), SECTIONS_V1.into()));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn parse_checks_the_key_the_search_reads() {
        let parse_pages = |body: &str| parse(body.as_bytes(), "pages", "url").is_some();
        assert!(parse_pages(PAGES_V1));
        assert!(!parse_pages(r#"{"pages": []}"#));
        assert!(!parse_pages(r#"{"pages": [{"url": 1}]}"#));
        assert!(!parse_pages(r#"[{"pages": [{"url": "x"}]}]"#));
        assert!(!parse_pages(r#"{"pages": [{"url": "x"}, ["x"]]}"#));
    }
}
