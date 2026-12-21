//! Docs search ranking: the HEA-79 shared contract.
//!
//! A port of the docs team's scorer (`scripts/eval_docs_search.py` in
//! `coralogix/documentation`, method `combined`) plus the best section and the
//! hit line. MCP `search_docs` (cx-olly `apps/ws-ai-mcp`) implements the same
//! contract and must print byte-identical lines, so change both together.
//!
//! Ranking: TF-IDF over the page index (`docs-index.json`) and over the section
//! index (`search/search_index.json`), merged by reciprocal rank fusion. Equal
//! scores keep file order, so everything here is kept in `Vec`s in file order.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;
use serde_json::Value;

/// Pages taken from each ranking before merging.
const RRF_DEPTH: usize = 50;
/// The usual reciprocal-rank-fusion constant.
const RRF_K: f64 = 60.0;

/// Words that make a query an API question: then `api-reference/` pages keep
/// their rank. Without one they go last.
static API_QUESTION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(api|apis|endpoints?|curl|https?|bearer|payload|request body|grpc|openapi|[45]\d\d)\b",
    )
    .expect("valid regex")
});

/// One search result. JSON and TOON rows carry these fields, with null for none.
#[derive(Debug, Serialize)]
pub struct Hit {
    pub rank: usize,
    pub title: String,
    pub suffix: String,
    pub anchor: Option<String>,
    pub section: Option<String>,
    pub description: Option<String>,
}

impl Hit {
    /// `{rank}. {title} › {section} — {suffix}#{anchor} — {description}`, leaving
    /// out each part that is none.
    pub fn line(&self) -> String {
        let mut out = format!("{}. {}", self.rank, self.title);
        if let Some(section) = &self.section {
            out.push_str(&format!(" › {section}"));
        }
        out.push_str(&format!(" — {}", self.suffix));
        if let Some(anchor) = &self.anchor {
            out.push_str(&format!("#{anchor}"));
        }
        if let Some(description) = &self.description {
            out.push_str(&format!(" — {description}"));
        }
        out
    }
}

struct Page {
    suffix: String,
    title: Option<String>,
    description: Option<String>,
}

struct Section {
    page: String,
    location: String,
    title: Option<String>,
}

/// Both indexes, ready to search.
pub struct Index {
    /// One per distinct page suffix, at its first position; a later duplicate replaces it.
    pages: Vec<Page>,
    page_pos: HashMap<String, usize>,
    page_engine: TfIdf,
    sections: Vec<Section>,
    section_engine: TfIdf,
}

impl Index {
    /// `pages` is the page index's `pages` list (each with a string `url`), and
    /// `sections` the section index's `docs` list (each with a string `location`).
    pub fn build(pages: &[Value], sections: &[Value]) -> Self {
        let mut page_list: Vec<Page> = Vec::new();
        let mut page_docs: Vec<Vec<&str>> = Vec::new();
        let mut page_pos: HashMap<String, usize> = HashMap::new();
        for entry in pages {
            let page = Page {
                suffix: path_of(field(entry, "url")),
                title: string(entry, "title"),
                description: string(entry, "description"),
            };
            let title = field(entry, "title");
            let doc = vec![
                title,
                title,
                field(entry, "description"),
                field(entry, "feature"),
            ];
            match page_pos.get(&page.suffix) {
                Some(&i) => {
                    page_list[i] = page;
                    page_docs[i] = doc;
                }
                None => {
                    page_pos.insert(page.suffix.clone(), page_list.len());
                    page_list.push(page);
                    page_docs.push(doc);
                }
            }
        }

        let mut section_list = Vec::with_capacity(sections.len());
        let mut section_docs = Vec::with_capacity(sections.len());
        for entry in sections {
            let location = field(entry, "location");
            let title = field(entry, "title");
            section_list.push(Section {
                page: path_of(location.split('#').next().unwrap_or_default()),
                location: location.to_string(),
                title: string(entry, "title"),
            });
            section_docs.push(vec![title, title, field(entry, "text")]);
        }

        Self {
            page_engine: TfIdf::new(&page_docs),
            pages: page_list,
            page_pos,
            section_engine: TfIdf::new(&section_docs),
            sections: section_list,
        }
    }

    /// The best `limit` pages for `query`, each with its best section. Empty when
    /// no listed page shares a word with the query.
    pub fn search(&self, query: &str, limit: usize) -> Vec<Hit> {
        let section_ranking = self.section_engine.rank(query);
        let merged = fuse(&[
            top_pages(
                self.page_engine
                    .rank(query)
                    .iter()
                    .map(|&(i, _)| self.pages[i].suffix.as_str()),
            ),
            top_pages(
                section_ranking
                    .iter()
                    .map(|&(i, _)| self.sections[i].page.as_str()),
            ),
        ]);
        // Drop pages missing from the page index after the merge, not before the depth cut.
        let merged = merged
            .into_iter()
            .filter(|page| self.page_pos.contains_key(*page))
            .collect();

        api_last(merged, query)
            .into_iter()
            .take(limit)
            .enumerate()
            .map(|(i, suffix)| {
                let page = &self.pages[self.page_pos[suffix]];
                // The page's first entry in the full section ranking, not the depth-50 cut.
                let best = section_ranking
                    .iter()
                    .map(|&(j, _)| &self.sections[j])
                    .find(|section| section.page == suffix);
                let anchor = best
                    .and_then(|section| section.location.split_once('#'))
                    .and_then(|(_, anchor)| text(Some(anchor)));
                let section = anchor
                    .and(best)
                    .and_then(|section| text(section.title.as_deref()));
                Hit {
                    rank: i + 1,
                    title: text(page.title.as_deref()).unwrap_or(suffix).to_string(),
                    suffix: suffix.to_string(),
                    anchor: anchor.map(str::to_string),
                    section: section.map(str::to_string),
                    description: text(page.description.as_deref()).map(str::to_string),
                }
            })
            .collect()
    }
}

/// A field as ranked text: null, missing or not a string counts as empty.
fn field<'a>(entry: &'a Value, key: &str) -> &'a str {
    entry.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn string(entry: &Value, key: &str) -> Option<String> {
    entry.get(key).and_then(Value::as_str).map(str::to_string)
}

/// Python's `str.isspace`: Rust's whitespace plus U+001C..U+001F.
fn py_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// An empty or whitespace-only field counts as none; any other value is kept as written.
fn text(value: Option<&str>) -> Option<&str> {
    value.filter(|v| !v.trim_matches(py_space).is_empty())
}

/// `https://coralogix.com/docs/a/b/` or `/docs/a/b.md` -> `a/b` (the scorer's `path_of`).
pub fn path_of(url: &str) -> String {
    let mut path = url.trim_matches(py_space);
    // ^https?://[^/]+
    if let Some(rest) = path
        .strip_prefix("https://")
        .or_else(|| path.strip_prefix("http://"))
    {
        match rest.find('/') {
            Some(0) => {}
            Some(i) => path = &rest[i..],
            None if rest.is_empty() => {}
            None => path = "",
        }
    }
    let path = path
        .strip_suffix(".md")
        .unwrap_or(path)
        .trim_end_matches('/');
    let path = path.strip_suffix("/index").unwrap_or(path);
    // ^/?docs/?
    let path = match path.strip_prefix('/').unwrap_or(path).strip_prefix("docs") {
        Some(rest) => rest.strip_prefix('/').unwrap_or(rest),
        None => path,
    };
    path.trim_start_matches('/').to_string()
}

fn is_stopword(token: &str) -> bool {
    matches!(
        token,
        "a" | "an"
            | "and"
            | "are"
            | "as"
            | "at"
            | "be"
            | "by"
            | "can"
            | "do"
            | "does"
            | "for"
            | "from"
            | "how"
            | "i"
            | "in"
            | "is"
            | "it"
            | "my"
            | "of"
            | "on"
            | "or"
            | "our"
            | "the"
            | "to"
            | "what"
            | "when"
            | "where"
            | "which"
            | "why"
            | "with"
            | "you"
            | "your"
            | "we"
    )
}

/// Calls `f` with each `[a-z0-9]+` run of the lowercased text, skipping stopwords.
fn tokens(text: &str, mut f: impl FnMut(&str)) {
    let lower = text.to_lowercase();
    // Non-ASCII characters never contain ASCII bytes in UTF-8, so a byte scan is safe.
    for token in lower.split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit())) {
        if !token.is_empty() && !is_stopword(token) {
            f(token);
        }
    }
}

/// Python's built-in `sum` over floats, which is compensated (Neumaier) since
/// Python 3.12. MCP `search_docs` sums with it, so near-equal scores order the
/// same on both sides.
#[derive(Default)]
struct PySum {
    total: f64,
    compensation: f64,
}

impl PySum {
    fn add(&mut self, x: f64) {
        let t = self.total + x;
        self.compensation += if self.total.abs() >= x.abs() {
            (self.total - t) + x
        } else {
            (x - t) + self.total
        };
        self.total = t;
    }

    fn value(&self) -> f64 {
        if self.compensation != 0.0 && self.compensation.is_finite() {
            self.total + self.compensation
        } else {
            self.total
        }
    }
}

const NO_SLOT: u32 = u32::MAX;

/// The scorer's `TfIdf`: sublinear term frequency, smoothed idf, L2-normalized.
struct TfIdf {
    vocab: HashMap<String, u32>,
    idf: Vec<f64>,
    /// Per document, `(token id, weight)` sorted by token id.
    vectors: Vec<Vec<(u32, f64)>>,
}

impl TfIdf {
    /// Each document is a list of fields, tokenized in order.
    fn new(docs: &[Vec<&str>]) -> Self {
        let mut vocab: HashMap<String, u32> = HashMap::new();
        let mut df: Vec<u32> = Vec::new();
        // Token id -> its position in the current document's counts.
        let mut slot: Vec<u32> = Vec::new();
        let counted: Vec<Vec<(u32, u32)>> = docs
            .iter()
            .map(|fields| {
                // Counts in first-occurrence order, which sets the norm's summation order.
                let mut counts: Vec<(u32, u32)> = Vec::new();
                for field in fields {
                    tokens(field, |token| {
                        let id = match vocab.get(token) {
                            Some(&id) => id,
                            None => {
                                let id = vocab.len() as u32;
                                vocab.insert(token.to_string(), id);
                                df.push(0);
                                slot.push(NO_SLOT);
                                id
                            }
                        };
                        match slot[id as usize] {
                            NO_SLOT => {
                                slot[id as usize] = counts.len() as u32;
                                counts.push((id, 1));
                            }
                            i => counts[i as usize].1 += 1,
                        }
                    });
                }
                for &(id, _) in &counts {
                    slot[id as usize] = NO_SLOT;
                    df[id as usize] += 1;
                }
                counts
            })
            .collect();

        let n = docs.len() as f64;
        let idf: Vec<f64> = df
            .iter()
            .map(|&c| ((n + 1.0) / (f64::from(c) + 1.0)).ln() + 1.0)
            .collect();
        let vectors = counted
            .into_iter()
            .map(|counts| {
                let mut vector: Vec<(u32, f64)> = counts
                    .into_iter()
                    .map(|(id, c)| (id, (1.0 + f64::from(c).ln()) * idf[id as usize]))
                    .collect();
                let mut sum = PySum::default();
                for &(_, v) in &vector {
                    sum.add(v * v);
                }
                let norm = match sum.value().sqrt() {
                    0.0 => 1.0,
                    norm => norm,
                };
                for entry in &mut vector {
                    entry.1 /= norm;
                }
                vector.sort_unstable_by_key(|entry| entry.0);
                vector
            })
            .collect();
        Self {
            vocab,
            idf,
            vectors,
        }
    }

    /// `(document, score)` for every document scoring above 0, best first, ties in file order.
    fn rank(&self, query: &str) -> Vec<(usize, f64)> {
        let mut counts: Vec<(String, u32)> = Vec::new();
        tokens(query, |token| {
            match counts.iter_mut().find(|(t, _)| t == token) {
                Some(entry) => entry.1 += 1,
                None => counts.push((token.to_string(), 1)),
            }
        });
        let query: Vec<(Option<u32>, f64)> = counts
            .iter()
            .map(|(token, c)| {
                let id = self.vocab.get(token).copied();
                let idf = id.map_or(0.0, |id| self.idf[id as usize]);
                (id, (1.0 + f64::from(*c).ln()) * idf)
            })
            .collect();

        let mut scores: Vec<(usize, f64)> = self
            .vectors
            .iter()
            .enumerate()
            .filter_map(|(doc, vector)| {
                let mut sum = PySum::default();
                for &(id, weight) in &query {
                    let value = id
                        .and_then(|id| vector.binary_search_by_key(&id, |entry| entry.0).ok())
                        .map_or(0.0, |j| vector[j].1);
                    sum.add(weight * value);
                }
                let score = sum.value();
                (score > 0.0).then_some((doc, score))
            })
            .collect();
        scores.sort_by(|a, b| b.1.total_cmp(&a.1));
        scores
    }
}

/// The first `RRF_DEPTH` distinct pages of a ranking (the scorer's `search_ranked`).
fn top_pages<'a>(ranking: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut pages = Vec::new();
    for page in ranking {
        if !pages.contains(&page) {
            pages.push(page);
        }
        if pages.len() == RRF_DEPTH {
            break;
        }
    }
    pages
}

/// Reciprocal rank fusion: a page scores the sum of `1 / (k + rank)`, rank from 0.
fn fuse<'a>(rankings: &[Vec<&'a str>]) -> Vec<&'a str> {
    let mut scores: Vec<(&str, f64)> = Vec::new();
    for ranking in rankings {
        for (rank, &page) in ranking.iter().enumerate() {
            let add = 1.0 / (RRF_K + rank as f64);
            match scores.iter_mut().find(|(p, _)| *p == page) {
                Some(entry) => entry.1 += add,
                None => scores.push((page, add)),
            }
        }
    }
    scores.sort_by(|a, b| b.1.total_cmp(&a.1));
    scores.into_iter().map(|(page, _)| page).collect()
}

/// Moves `api-reference/` pages after the rest, unless the query names the API.
fn api_last<'a>(pages: Vec<&'a str>, query: &str) -> Vec<&'a str> {
    if API_QUESTION_RE.is_match(query) {
        return pages;
    }
    let (api, rest): (Vec<_>, Vec<_>) = pages
        .into_iter()
        .partition(|page| page.starts_with("api-reference/"));
    rest.into_iter().chain(api).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/docs/fixture.json"
    ));
    const FIXTURE_EXPECTED: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/docs/fixture-expected.txt"
    ));

    /// The shared fixture: ties for best section, empty titles, an unlisted page,
    /// `api_last`, and no match. MCP `search_docs` runs the same file.
    #[test]
    fn fixture_matches_shared_expected_output() {
        let data: Value = serde_json::from_str(FIXTURE).unwrap();
        let pages = data["page_index"]["pages"].as_array().unwrap();
        let sections = data["section_index"]["docs"].as_array().unwrap();
        let index = Index::build(pages, sections);
        let mut out = String::new();
        for query in data["queries"].as_array().unwrap() {
            let query = query.as_str().unwrap();
            let hits = index.search(query, 10);
            let body = if hits.is_empty() {
                "(no match)".to_string()
            } else {
                hits.iter().map(Hit::line).collect::<Vec<_>>().join("\n")
            };
            out.push_str(&format!("### {query}\n{body}\n"));
        }
        assert_eq!(out, FIXTURE_EXPECTED);
    }

    #[test]
    fn path_of_matches_the_scorer() {
        for (url, want) in [
            ("https://coralogix.com/docs/a/b/", "a/b"),
            ("/docs/a/b.md", "a/b"),
            ("https://coralogix.com/docs/", ""),
            ("https://coralogix.com/docs/a/index/", "a"),
            ("user-guides/alerts/", "user-guides/alerts"),
            ("docsite/x", "ite/x"),
            ("//docs", "docs"),
            ("https:///docs/a", "https:///docs/a"),
            ("a.md/", "a.md"),
            ("https://host", ""),
            ("http://h/docs", ""),
            ("  https://x.com/docs/a\u{1c}", "a"),
        ] {
            assert_eq!(path_of(url), want, "{url}");
        }
    }

    #[test]
    fn py_sum_is_compensated() {
        let mut sum = PySum::default();
        for _ in 0..10 {
            sum.add(0.1);
        }
        assert_eq!(sum.value(), 1.0);
    }
}
