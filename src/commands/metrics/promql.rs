//! A small PromQL token scan. It is not a parser: the backend accepts
//! MetricsQL, which a strict PromQL parser may reject.

use anyhow::{bail, Result};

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
}
