//! Docs search ranking: the HEA-79 shared contract.
//!
//! A port of the docs team's scorer (`scripts/eval_docs_search.py` in
//! `coralogix/documentation`, method `combined`) plus the sections shown per hit
//! (BM25, top two) and the hit line. MCP `search_docs` (cx-olly `apps/ws-ai-mcp`) implements the same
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
/// BM25 parameters for ordering a hit's sections.
const BM25_K1: f64 = 1.2;
const BM25_B: f64 = 0.75;
/// Sections taken per hit, before a page introduction among them is dropped.
const SHOWN_SECTIONS: usize = 2;

/// Words that make a query an API question: then `api-reference/` pages keep
/// their rank. Without one they go last.
static API_QUESTION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(api|apis|endpoints?|curl|https?|bearer|payload|request body|grpc|openapi|[45]\d\d)\b",
    )
    .expect("valid regex")
});

/// The phrase "API key(s)" names a product feature, not an API question: it is
/// blanked out before `api_last` looks for an API word (ranking still uses it).
/// `\x1C-\x1F` makes the whitespace class match Python's `\s`.
static API_KEY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bapi[\s\x1C-\x1F-]+keys?\b").expect("valid regex"));

/// One search result. JSON and TOON rows carry these fields, with null for none.
#[derive(Debug, Serialize)]
pub struct Hit {
    pub rank: usize,
    pub title: String,
    pub suffix: String,
    /// Where to start reading the page: 0 to 2 sections.
    pub sections: Vec<HitSection>,
    pub description: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct HitSection {
    pub title: Option<String>,
    pub anchor: String,
}

impl Hit {
    /// `{rank}. {title} › {S1} (#{a1}) · {S2} (#{a2}) — {suffix} — {description}`,
    /// leaving out the sections and the description when there are none.
    pub fn line(&self) -> String {
        let mut out = format!("{}. {}", self.rank, self.title);
        for (i, section) in self.sections.iter().enumerate() {
            out.push_str(if i == 0 { " › " } else { " · " });
            if let Some(title) = &section.title {
                out.push_str(title);
                out.push(' ');
            }
            out.push_str(&format!("(#{})", section.anchor));
        }
        out.push_str(&format!(" — {}", self.suffix));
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

/// A section entry, borrowed from the section index: BM25 tokenizes the text
/// again at query time, for the few sections a printed hit needs.
struct Section<'a> {
    page: String,
    location: &'a str,
    title: &'a str,
    text: &'a str,
}

/// Both indexes, ready to search.
pub struct Index<'a> {
    /// One per distinct page suffix, at its first position; a later duplicate replaces it.
    pages: Vec<Page>,
    page_pos: HashMap<String, usize>,
    page_engine: TfIdf,
    sections: Vec<Section<'a>>,
    section_engine: TfIdf,
    /// Tokens per section entry, over every entry (BM25's average length).
    average: f64,
}

impl<'a> Index<'a> {
    /// `pages` is the page index's `pages` list (each with a string `url`), and
    /// `sections` the section index's `docs` list (each with a string `location`).
    pub fn build(pages: &[Value], sections: &'a [Value]) -> Self {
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

        let section_list: Vec<Section> = sections
            .iter()
            .map(|entry| {
                let location = field(entry, "location");
                Section {
                    page: path_of(location.split('#').next().unwrap_or_default()),
                    location,
                    title: field(entry, "title"),
                    text: field(entry, "text"),
                }
            })
            .collect();
        let section_docs: Vec<Vec<&str>> = section_list
            .iter()
            .map(|section| vec![section.title, section.title, section.text])
            .collect();
        let section_engine = TfIdf::new(&section_docs);

        Self {
            page_engine: TfIdf::new(&page_docs),
            pages: page_list,
            page_pos,
            average: section_engine.tokens as f64 / section_list.len().max(1) as f64,
            section_engine,
            sections: section_list,
        }
    }

    /// The best `limit` pages for `query`, each with up to two sections. Empty when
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

        // The query's distinct words in first-seen order, with their section idf.
        // A word the section index lacks counts 0 in every section, so it is left out.
        let mut terms: Vec<(String, f64)> = Vec::new();
        tokens(query, |token| {
            if terms.iter().any(|(t, _)| t == token) {
                return;
            }
            if let Some(&id) = self.section_engine.vocab.get(token) {
                terms.push((token.to_string(), self.section_engine.idf[id as usize]));
            }
        });

        api_last(merged, query)
            .into_iter()
            .take(limit)
            .enumerate()
            .map(|(i, suffix)| {
                let page = &self.pages[self.page_pos[suffix]];
                // The page's entries in the full section ranking (not the depth-50 cut),
                // reordered by BM25 with ties in ranking order; an introduction in the
                // top two is dropped, not replaced.
                let mut candidates: Vec<(&Section, f64)> = section_ranking
                    .iter()
                    .map(|&(j, _)| &self.sections[j])
                    .filter(|section| section.page == suffix)
                    .map(|section| (section, self.bm25(section, &terms)))
                    .collect();
                candidates.sort_by(|a, b| b.1.total_cmp(&a.1));
                let sections = candidates
                    .iter()
                    .take(SHOWN_SECTIONS)
                    .filter_map(|(section, _)| {
                        let anchor = text(section.location.split_once('#').map(|(_, a)| a))?;
                        Some(HitSection {
                            title: text(Some(section.title)).map(str::to_string),
                            anchor: anchor.to_string(),
                        })
                    })
                    .collect();
                Hit {
                    rank: i + 1,
                    title: text(page.title.as_deref()).unwrap_or(suffix).to_string(),
                    suffix: suffix.to_string(),
                    sections,
                    description: text(page.description.as_deref()).map(str::to_string),
                }
            })
            .collect()
    }

    /// BM25 of one section over the query terms, summed in term order.
    fn bm25(&self, section: &Section, terms: &[(String, f64)]) -> f64 {
        let mut counts = vec![0u32; terms.len()];
        let mut length = 0u32;
        for field in [section.title, section.title, section.text] {
            tokens(field, |token| {
                length += 1;
                if let Some(k) = terms.iter().position(|(t, _)| t == token) {
                    counts[k] += 1;
                }
            });
        }
        let length = f64::from(length);
        let mut sum = PySum::default();
        for (&(_, idf), &count) in terms.iter().zip(&counts) {
            if count > 0 {
                let count = f64::from(count);
                sum.add(
                    idf * count * (BM25_K1 + 1.0)
                        / (count + BM25_K1 * (1.0 - BM25_B + BM25_B * length / self.average)),
                );
            }
        }
        sum.value()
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
    /// Tokens over every document.
    tokens: usize,
}

impl TfIdf {
    /// Each document is a list of fields, tokenized in order.
    fn new(docs: &[Vec<&str>]) -> Self {
        let mut vocab: HashMap<String, u32> = HashMap::new();
        let mut df: Vec<u32> = Vec::new();
        // Token id -> its position in the current document's counts.
        let mut slot: Vec<u32> = Vec::new();
        let mut total = 0;
        let counted: Vec<Vec<(u32, u32)>> = docs
            .iter()
            .map(|fields| {
                // Counts in first-occurrence order, which sets the norm's summation order.
                let mut counts: Vec<(u32, u32)> = Vec::new();
                for field in fields {
                    tokens(field, |token| {
                        total += 1;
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
            tokens: total,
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
    if API_QUESTION_RE.is_match(&API_KEY_RE.replace_all(query, " ")) {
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

    /// The shared fixture: BM25 ties and reordering, dropped introductions, empty
    /// titles, a repeated query word, an unlisted page, `api_last` (and "API key",
    /// which does not count as an API word), and no match. MCP `search_docs` runs
    /// the same file.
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
        // Git may check the expected file out with CRLF (Windows).
        assert_eq!(out, FIXTURE_EXPECTED.replace("\r\n", "\n"));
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
