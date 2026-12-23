//! A small PromQL token scan. It is not a parser: the backend accepts
//! MetricsQL, which a strict PromQL parser may reject.

use std::io::IsTerminal;

use anyhow::{bail, Result};

use crate::safety::confirm_destructive;

/// The most joins (`or`, or an extra `union` argument) a query can have
/// before cx refuses to send it.
const MAX_JOINS: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token<'a> {
    /// A name, keyword, number or duration.
    Word(&'a str),
    /// Any other character. A whole string literal is `"`, a comment is `#`.
    Punct(char),
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | ':' | '.')
}

/// Length of the string literal that starts `s`, quotes included.
fn string_len(s: &str, quote: char) -> usize {
    let mut chars = s.char_indices().skip(1);
    while let Some((i, c)) = chars.next() {
        if c == quote {
            return i + 1;
        }
        // Backtick strings have no escapes.
        if c == '\\' && quote != '`' {
            chars.next();
        }
    }
    s.len()
}

/// Length of the word that starts `s`. MetricsQL escapes odd characters in
/// names with a backslash, as in `foo\-bar`.
fn word_len(s: &str) -> usize {
    let mut chars = s.char_indices();
    while let Some((i, c)) = chars.next() {
        if c == '\\' {
            chars.next();
        } else if !is_word(c) {
            return i;
        }
    }
    s.len()
}

fn tokens(expr: &str) -> impl Iterator<Item = Token<'_>> {
    let mut rest = expr;
    std::iter::from_fn(move || {
        rest = rest.trim_start();
        let c = rest.chars().next()?;
        let (token, len) = match c {
            '"' | '\'' | '`' => (Token::Punct('"'), string_len(rest, c)),
            '#' => (Token::Punct('#'), rest.find('\n').unwrap_or(rest.len())),
            c if is_word(c) || c == '\\' => {
                let len = word_len(rest);
                (Token::Word(&rest[..len]), len)
            }
            c => (Token::Punct(c), c.len_utf8()),
        };
        rest = &rest[len..];
        Some(token)
    })
}

fn is_any(word: &str, keywords: &[&str]) -> bool {
    keywords.iter().any(|k| word.eq_ignore_ascii_case(k))
}

/// How many extra branches `expr` joins into one query. The backend runs all
/// of them at the same time. Counts the `or` operators, and the commas between
/// the arguments of `union(a, b)` and of its short form `(a, b)`. An `or`
/// between the filters in `{...}` is one read, so it does not count.
fn count_joins(expr: &str) -> usize {
    let mut joins = 0;
    let mut in_braces = false;
    // For every open parenthesis, the token before it and whether it lists
    // union arguments.
    let mut parens = Vec::new();
    let mut prev = None;
    // Whether the last closed parenthesis ended `on (...)` or a similar modifier.
    let mut after_matching = false;
    for token in tokens(expr) {
        match token {
            Token::Punct('#') => continue,
            Token::Punct('{') => in_braces = true,
            Token::Punct('}') => in_braces = false,
            _ if in_braces => {}
            Token::Word(w) if w.eq_ignore_ascii_case("or") => joins += 1,
            Token::Punct('(') => {
                let is_union = match prev {
                    Some(Token::Word(w)) => is_any(
                        w,
                        &[
                            "union", "or", "and", "unless", "default", "if", "ifnot", "bool",
                        ],
                    ),
                    // `a * on (job) (b, c)` lists union arguments, but
                    // `sum by (job) (x)` the arguments of an aggregation.
                    Some(Token::Punct(')')) => after_matching,
                    _ => true,
                };
                parens.push((prev, is_union));
            }
            Token::Punct(')') => {
                after_matching = matches!(
                    parens.pop(),
                    Some((Some(Token::Word(w)), _))
                        if is_any(w, &["on", "ignoring", "group_left", "group_right"])
                );
            }
            Token::Punct(',') if matches!(parens.last(), Some((_, true))) => joins += 1,
            _ => {}
        }
        prev = Some(token);
    }
    joins
}

/// Stops a query that joins many sub-queries before it is sent. A person in a
/// terminal is asked; an agent or a script gets an error that names the safe
/// way, because nobody would see a warning.
pub fn confirm_many_joins(expr: &str, yes: bool, agent_mode: bool) -> Result<()> {
    let joins = count_joins(expr);
    if joins <= MAX_JOINS {
        return Ok(());
    }
    let problem = format!(
        "This query joins {} sub-queries into one. They all run at the same time on shared \
         metrics storage and can make other queries fail.",
        joins + 1
    );
    if !yes && (agent_mode || !std::io::stdin().is_terminal()) {
        // An agent could take a mention of --yes as permission to use it.
        let skip = if agent_mode {
            ""
        } else {
            "\nPass --yes to send it anyway."
        };
        bail!(
            "{problem} The query was not sent.\n\
             Run one query per label (or per metric), one after another, and stop when one fails.\n\
             To count the distinct values of each label of a metric, use: \
             cx metrics count-label-values <metric>{skip}"
        );
    }
    confirm_destructive(&format!("{problem} Send it anyway?"), yes, agent_mode)
}

fn quote(s: &str) -> String {
    serde_json::Value::from(s).to_string()
}

/// The matchers that select `metric`, narrowed by the user's `selector`
/// (`service="checkout"`, with or without braces), without the outer braces.
pub(super) fn matchers(metric: &str, selector: Option<&str>) -> Result<String> {
    if metric.trim().is_empty() || metric.contains(['{', '[', '(', ' ']) {
        bail!(
            "'{metric}' is not a metric name. Give only the name, and put label filters in \
             --selector, for example: --selector 'service=\"checkout\"'"
        );
    }
    let name = format!("__name__={}", quote(metric));
    let Some(selector) = selector else {
        return Ok(name);
    };
    let inner = selector.trim();
    let inner = inner
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .unwrap_or(inner)
        .trim()
        .trim_end_matches(',');
    let plain = tokens(inner).all(|t| match t {
        Token::Word(w) => !w.eq_ignore_ascii_case("or"),
        Token::Punct(c) => matches!(c, '=' | '!' | '~' | ',' | '"'),
    });
    if !plain {
        bail!(
            "--selector takes label matchers joined with commas, for example: \
             'service=\"checkout\",env=~\"prod|staging\"'"
        );
    }
    if inner.is_empty() {
        return Ok(name);
    }
    Ok(format!("{name},{inner}"))
}

/// Counts the distinct non-empty values of `label` over the last
/// `window_secs` seconds.
pub(super) fn count_values_query(matchers: &str, label: &str, window_secs: u64) -> String {
    let classic = !label.starts_with(|c: char| c.is_ascii_digit())
        && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let label = if classic {
        label.to_string()
    } else {
        quote(label)
    };
    format!(
        "count(count by ({label}) (last_over_time({{{matchers},{label}!=\"\"}}[{window_secs}s])))"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matchers_accept_a_selector_with_or_without_braces() {
        let plain = "__name__=\"http_requests_total\"";
        assert_eq!(matchers("http_requests_total", None).unwrap(), plain);
        assert_eq!(matchers("http_requests_total", Some("{}")).unwrap(), plain);
        let expected = format!("{plain},service=\"checkout\",env=~\"a|b\"");
        for selector in [
            "service=\"checkout\",env=~\"a|b\"",
            "{service=\"checkout\",env=~\"a|b\"}",
            " { service=\"checkout\",env=~\"a|b\", } ",
        ] {
            assert_eq!(
                matchers("http_requests_total", Some(selector)).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn matchers_reject_anything_but_matchers() {
        for selector in [
            "service=\"a\"}[24h]) or vector(1",
            "service=\"a\" or service=\"b\"",
            "service=\"a\" # note",
        ] {
            assert!(
                matchers("http_requests_total", Some(selector)).is_err(),
                "{selector}"
            );
        }
        for metric in ["", "http_requests_total{service=\"a\"}", "rate(x[5m])"] {
            assert!(matchers(metric, None).is_err(), "{metric}");
        }
        // Brackets and keywords inside a value are fine.
        assert!(matchers("x", Some("route=\"/a/{id} or (b)\"")).is_ok());
    }

    #[test]
    fn count_query_skips_empty_values_and_quotes_odd_names() {
        assert_eq!(
            count_values_query("__name__=\"x\"", "job", 300),
            "count(count by (job) (last_over_time({__name__=\"x\",job!=\"\"}[300s])))"
        );
        assert_eq!(
            count_values_query("__name__=\"x\"", "service.name", 60),
            "count(count by (\"service.name\") (last_over_time({__name__=\"x\",\"service.name\"!=\"\"}[60s])))"
        );
    }

    fn branches(n: usize, separator: &str) -> String {
        (0..n)
            .map(|i| {
                format!(
                    "label_replace(count(count by (l{i}) (last_over_time(\
                     http_requests_total{{job=\"order\"}}[5m]))), \"label\", \"l{i}\", \"\", \"\")"
                )
            })
            .collect::<Vec<_>>()
            .join(separator)
    }

    #[test]
    fn counts_or_in_any_case_and_position() {
        for (expr, joins) in [
            ("a or b", 1),
            ("a OR b Or c", 2),
            ("a\nor b\n  or\nc", 2),
            ("(a)or(b)", 1),
            ("sort_desc(a or b or c)", 2),
            ("sum by (job) (a or (b or c)) > 0", 2),
            ("a or on (job) b", 1),
            ("a # one or two or three\nor b", 1),
        ] {
            assert_eq!(count_joins(expr), joins, "{expr}");
        }
        assert_eq!(count_joins(&branches(40, " or ")), 39);
        assert_eq!(count_joins(&branches(40, "\nor ")), 39);
        assert_eq!(
            count_joins(&format!("sort_desc({})", branches(40, "\nor "))),
            39
        );
    }

    #[test]
    fn counts_union_arguments() {
        for (expr, joins) in [
            ("union(a, b, c)", 2),
            ("UNION (a, b)", 1),
            ("(a, b, c)", 2),
            ("sort_desc((a, b))", 1),
            ("x or (a, b)", 2),
            ("x or on (job) (a, b, c)", 3),
            ("x * on (job, pod) group_left (team, env) (a, b)", 1),
            ("x > bool (a, b)", 1),
            ("union(label_set(a, \"l\", \"x\"), b)", 1),
        ] {
            assert_eq!(count_joins(expr), joins, "{expr}");
        }
        assert_eq!(count_joins(&format!("union({})", branches(40, ", "))), 39);
        assert_eq!(count_joins(&format!("({})", branches(40, ", "))), 39);
    }

    #[test]
    fn does_not_count_text_that_only_looks_like_a_join() {
        for expr in [
            "errors_total",
            "or_something",
            "http_requests_total{job=\"order\"}",
            "sum by (or_something) (x{or_something=\"1\"})",
            "x{a=\"b or c or d\"}",
            "label_replace(x, \"l\", 'a or b', \"src\", `c:\\ or (d, e)`)",
            "x{a=\"quote \\\" or b\"}",
            "x{a=\"b\" or c=\"d\" or e=\"f\"}",
            "sum by (a, b, c, d, e, f, g, h, i, j, k, l) (x)",
            "a * on (b, c) group_left (d, e) f",
            "quantile by (job) (0.9, x)",
            "foo\\-or",
            "",
        ] {
            assert_eq!(count_joins(expr), 0, "{expr}");
        }
    }

    #[test]
    fn refuses_only_above_the_limit() {
        for expr in [
            "sum(rate(http_errors_total[5m])) or vector(0)".to_string(),
            branches(3, " or "),
            branches(MAX_JOINS + 1, " or "),
        ] {
            assert!(confirm_many_joins(&expr, false, true).is_ok(), "{expr}");
        }
        let expr = branches(MAX_JOINS + 2, " or ");
        let err = confirm_many_joins(&expr, false, true)
            .unwrap_err()
            .to_string();
        assert!(err.contains("joins 12 sub-queries"), "{err}");
        assert!(err.contains("count-label-values"), "{err}");
        assert!(!err.contains("--yes"), "{err}");
        assert!(confirm_many_joins(&expr, true, true).is_ok());
    }
}
