//! People, sessions, cost and models across Claude, Cursor, Codex and GitHub Copilot.
//!
//! The definitions are the ones in the `cx-coding-agents` skill's
//! `references/cross-agent.md`; change both together.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::LazyLock;

use anyhow::{bail, Context, Result};
use chrono::{DateTime, Days, NaiveDate, NaiveTime, Utc};
use colored::Colorize;
use futures::future::join_all;
use regex::Regex;
use serde_json::{json, Value};
use tokio::sync::Semaphore;

use crate::error::CxError;
use crate::time::parse_datetime_at;

const CLAUDE: &str = "Claude";
const CURSOR: &str = "Cursor";
const CODEX: &str = "Codex";
const COPILOT: &str = "GitHub Copilot";
pub const AGENTS: [&str; 4] = [CLAUDE, CURSOR, CODEX, COPILOT];
const MAX_WINDOW_DAYS: i64 = 92;
const MAX_TOP_PEOPLE: usize = 200;
/// About 35 reads per summary: keep them under the API's rate limit.
const MAX_PARALLEL_READS: usize = 8;

type Rows = Vec<(BTreeMap<String, String>, f64)>;
type Amounts = BTreeMap<String, f64>;
type ByModel = BTreeMap<String, BTreeMap<&'static str, f64>>;

const OTEL_TOKEN_TYPES: [&str; 4] = ["input", "output", "cacheRead", "cacheCreation"];
const COST_READS: [&str; 7] = [
    "api_platform_cost",
    "claude_cost",
    "cursor_actual",
    "cursor_list",
    "codex_ledger",
    "copilot_net",
    "copilot_gross",
];

fn is_model_read(name: &str) -> bool {
    name.starts_with("claude_otel_model_")
        || [
            "claude_model_tokens",
            "claude_model_cache_writes",
            "claude_model_cost",
            "cursor_model_tokens",
            "cursor_model_cost",
        ]
        .contains(&name)
}

/// The email label of the reads that can pass the API's limit of series per query.
/// Those are repeated per first letter of the email, which keeps them exact.
fn split_label(name: &str) -> Option<&'static str> {
    match name {
        "claude_otel_cost"
        | "claude_otel_tokens"
        | "claude_otel_started"
        | "claude_otel_sessions" => Some("user_email"),
        "cursor_event_users"
        | "cursor_actual"
        | "cursor_list"
        | "cursor_model_tokens"
        | "cursor_model_cost" => Some("email"),
        _ if name.starts_with("claude_otel_model_") => Some("user_email"),
        _ => None,
    }
}

const SPLIT: &str = "<split>";
const LETTERS: [&str; 7] = ["a-b", "c-d", "e-i", "j-l", "m-n", "o-r", "s-z"];

fn unsplit(query: &str) -> String {
    query
        .replace(&format!(",{SPLIT}"), "")
        .replace(&format!("{{{SPLIT}}}"), "")
}

fn split(query: &str, label: &str) -> Vec<String> {
    LETTERS
        .iter()
        .map(|group| format!(r#"{label}=~"(?i)[{group}].*""#))
        .chain([format!(r#"{label}!~"(?i)[a-z].*""#)])
        .map(|matcher| query.replace(SPLIT, &matcher))
        .collect()
}

const PERSON: &str = r#"service_account=~"|none""#;
// AI Center no longer counts Cowork. `!=` keeps the series with no `product` label.
const NOT_COWORK: &str = r#"product!="cowork""#;
const COPILOT_ACTIVITY: &str =
    "cli_session_count|cli_prompt_tokens_sum|cli_output_tokens_sum|loc_added_sum";

/// `(name, promql, unix time)` for the window's whole UTC days.
fn queries(first: NaiveDate, last: NaiveDate, now: DateTime<Utc>) -> Vec<(String, String, i64)> {
    let midnight = |day: NaiveDate| day.and_time(NaiveTime::MIN).and_utc().timestamp();
    let now = now.timestamp();
    let start = midnight(first);
    let window_end = midnight(last + Days::new(1));
    let end = window_end.min(now);
    let window = format!("{}s", end - start);
    // Vendor metrics carry the day in `date` and are written days later: read them now.
    let days: Vec<String> = first
        .iter_days()
        .take_while(|day| *day <= last)
        .map(|day| day.to_string())
        .collect();
    let dated = format!(r#"date=~"{}""#, days.join("|"));
    let since = format!("{}s", now - start + 26 * 3600);
    let ledger_at = (window_end + 3 * 86400).min(now);
    let ledger_window = format!("{}s", ledger_at - start);

    let copilot = |names: &str| {
        format!(
            r#"sum by (user_login, user_email) (sum_over_time(last_over_time({{__name__=~"github_copilot_user_({names})"}}[1d])[{window}:1d]))"#
        )
    };
    let billing = |name: &str| {
        format!(
            "sum(sum_over_time(last_over_time(github_copilot_billing_{name}_amount[1d])[{window}:1d]))"
        )
    };

    let at_now = [
        (
            "claude_api_users",
            format!(
                r#"group by (user_email) (max_over_time({{__name__=~"anthropic_analytics_user_.+",{NOT_COWORK},{dated}}}[{since}]))"#
            ),
        ),
        (
            "claude_api_active",
            format!(
                r#"sum by (user_email) (max_over_time({{__name__=~"anthropic_analytics_user_(cost|tokens|sessions|chat_activity|commits|lines_added|lines_removed)",{NOT_COWORK},{dated}}}[{since}])) > 0"#
            ),
        ),
        (
            "claude_api_sessions",
            format!(
                r#"sum by (user_email) (max_over_time(anthropic_analytics_user_sessions{{product="claude_code",{dated}}}[{since}]))"#
            ),
        ),
        (
            "claude_api_chats",
            format!(
                r#"sum by (user_email) (max_over_time(anthropic_analytics_user_chat_activity{{product!~"claude_code|cowork|all",{dated}}}[{since}]))"#
            ),
        ),
        (
            "claude_cost",
            format!(
                "sum by (amount_type, date) (max_over_time(anthropic_analytics_cost{{{NOT_COWORK},{dated}}}[{since}]))"
            ),
        ),
        (
            "claude_model_tokens",
            format!(
                "sum by (model) (max_over_time(anthropic_analytics_tokens{{{NOT_COWORK},{dated}}}[{since}]))"
            ),
        ),
        (
            "claude_model_cache_writes",
            format!(
                "sum by (model) (max_over_time(anthropic_org_cache_creation{{{NOT_COWORK},{dated}}}[{since}]))"
            ),
        ),
        (
            "claude_model_cost",
            format!(
                r#"sum by (model) (max_over_time(anthropic_analytics_cost{{amount_type="actual",{NOT_COWORK},{dated}}}[{since}]))"#
            ),
        ),
        (
            "cursor_dated_users",
            format!(
                r#"sum by (email) (last_over_time({{__name__=~"cursor_(user_conversation_total|commits_total|accepted_lines_added_total|accepted_lines_deleted_total)",{dated}}}[{since}])) > 0"#
            ),
        ),
        (
            "cursor_sessions",
            format!(
                r#"sum by (email) (last_over_time(cursor_user_conversation_total{{dimension="intents",{dated}}}[{since}]))"#
            ),
        ),
        (
            "codex_users",
            format!(
                r#"sum by (user_email) (last_over_time({{__name__=~"openai_analytics_codex_(credits|cost_usd|uncached_text_input_tokens|cached_text_input_tokens|text_output_tokens|threads|lines)",{dated}}}[{since}])) > 0"#
            ),
        ),
        (
            "codex_sessions",
            format!(
                "sum by (user_email) (max without (organization) (last_over_time(openai_analytics_codex_threads{{{dated}}}[{since}])))"
            ),
        ),
        (
            "api_platform_cost",
            format!("sum(last_over_time(openai_administration_cost_usd{{{dated}}}[{since}]))"),
        ),
        (
            "copilot_emails",
            r#"group by (user_login, user_email) (max_over_time(github_copilot_user_user_initiated_interaction_count{user_email!=""}[30d]))"#
                .to_string(),
        ),
    ];
    let at_end = [
        // Separate reads, and one token type: together they pass the series limit.
        (
            "claude_otel_cost",
            format!(
                "sum by (user_email) (sum_over_time(claude_code_cost_usage_USD_total{{{SPLIT}}}[{window}]))"
            ),
        ),
        (
            "claude_otel_tokens",
            format!(
                r#"sum by (user_email) (sum_over_time(claude_code_token_usage_tokens_total{{type="output",{SPLIT}}}[{window}]))"#
            ),
        ),
        (
            "claude_otel_started",
            format!(
                "sum by (user_email) (sum_over_time(claude_code_session_count_total{{{SPLIT}}}[{window}]))"
            ),
        ),
        (
            "claude_otel_sessions",
            format!(
                r#"count by (user_email) (count by (user_email, session_id) (sum_over_time(claude_code_token_usage_tokens_total{{type="input",{SPLIT}}}[{window}])))"#
            ),
        ),
        (
            "cursor_event_users",
            format!(
                r#"sum by (email) (sum_over_time({{__name__=~"cursor_event_(cost_usd|tokens_total)",{PERSON},{SPLIT}}}[{window}])) > 0"#
            ),
        ),
        (
            "cursor_actual",
            format!("sum(sum_over_time(cursor_event_cost_usd{{{PERSON},{SPLIT}}}[{window}]))"),
        ),
        (
            "cursor_list",
            format!("sum(sum_over_time(cursor_event_cost_usd{{{SPLIT}}}[{window}]))"),
        ),
        (
            "cursor_model_tokens",
            format!(
                "sum by (model) (sum_over_time(cursor_event_tokens_total{{{SPLIT}}}[{window}]))"
            ),
        ),
        (
            "cursor_model_cost",
            format!("sum by (model) (sum_over_time(cursor_event_cost_usd{{{SPLIT}}}[{window}]))"),
        ),
        (
            "copilot_users",
            copilot(&format!(
                "{COPILOT_ACTIVITY}|user_initiated_interaction_count_by_model_feature"
            )),
        ),
        ("copilot_active", format!("{} > 0", copilot(COPILOT_ACTIVITY))),
        ("copilot_sessions", copilot("cli_session_count")),
        (
            "copilot_org_sessions",
            format!("sum(sum_over_time(last_over_time(github_copilot_org_cli_session_count[1d])[{window}:1d]))"),
        ),
        ("copilot_net", billing("net")),
        ("copilot_gross", billing("gross")),
    ];
    let otel_models = OTEL_TOKEN_TYPES.map(|kind| {
        (
            format!("claude_otel_model_{kind}"),
            format!(
                r#"sum by (user_email, model) (sum_over_time(claude_code_token_usage_tokens_total{{type="{kind}",{SPLIT}}}[{window}]))"#
            ),
            end,
        )
    });
    let ledger = (
        "codex_ledger".to_string(),
        format!(
            r#"sum by (date) (last_over_time(openai_compliance_costs_usd{{product="codex",{dated}}}[{ledger_window}]))"#
        ),
        ledger_at,
    );

    at_now
        .into_iter()
        .map(|(name, query)| (name.to_string(), query, now))
        .chain(
            at_end
                .into_iter()
                .map(|(name, query)| (name.to_string(), query, end)),
        )
        .chain(otel_models)
        .chain([ledger])
        .collect()
}

/// Rows of an instant vector; anything else is a failed read, never an empty one.
fn rows(resp: &Value) -> Result<Rows> {
    if resp.get("status").and_then(Value::as_str) != Some("success")
        || resp.pointer("/data/resultType").and_then(Value::as_str) != Some("vector")
    {
        bail!("expected an instant vector");
    }
    resp.pointer("/data/result")
        .and_then(Value::as_array)
        .context("expected an instant vector")?
        .iter()
        .map(|sample| {
            let labels = sample
                .get("metric")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                .collect();
            let value = sample
                .pointer("/value/1")
                .and_then(Value::as_str)
                .context("a sample has no value")?
                .parse()?;
            Ok((labels, value))
        })
        .collect()
}

fn label(metric: &BTreeMap<String, String>, name: &str) -> String {
    metric
        .get(name)
        .map(|v| v.trim().to_lowercase())
        .unwrap_or_default()
}

/// Sum by lowercased email; a row with no email is usage, not a person.
fn by_person(rows: &Rows, name: &str) -> Amounts {
    let mut people = Amounts::new();
    for (metric, value) in rows {
        let email = label(metric, name);
        if !email.is_empty() {
            *people.entry(email).or_default() += value;
        }
    }
    people
}

fn copilot_by_person(rows: &Rows, emails: &BTreeMap<String, String>) -> Amounts {
    let mut people = Amounts::new();
    for (metric, value) in rows {
        let login = label(metric, "user_login");
        let mut person = label(metric, "user_email");
        if person.is_empty() {
            person = emails.get(&login).cloned().unwrap_or_default();
        }
        if person.is_empty() && !login.is_empty() {
            person = format!("{login} (GitHub login)");
        }
        if !person.is_empty() {
            *people.entry(person).or_default() += value;
        }
    }
    people
}

fn round2(value: f64) -> f64 {
    format!("{value:.2}").parse().unwrap_or(value)
}

fn whole(value: f64) -> i64 {
    value.round_ties_even() as i64
}

/// `None` when no row matches: no data, not zero.
fn amount(rows: &Rows, amount_type: Option<&str>) -> Option<f64> {
    let values: Vec<f64> = rows
        .iter()
        .filter(|(metric, _)| {
            amount_type.is_none_or(|t| metric.get("amount_type").is_some_and(|a| a == t))
        })
        .map(|(_, value)| *value)
        .collect();
    (!values.is_empty()).then(|| round2(values.iter().sum()))
}

fn days_with_rows(rows: &Rows, amount_type: Option<&str>) -> Value {
    let days: BTreeSet<&String> = rows
        .iter()
        .filter(|(metric, _)| {
            amount_type.is_none_or(|t| metric.get("amount_type").is_some_and(|a| a == t))
        })
        .filter_map(|(metric, _)| metric.get("date").filter(|day| !day.is_empty()))
        .collect();
    json!({ "days": days.len(), "first_day": days.first(), "last_day": days.last() })
}

fn keys(amounts: &Amounts) -> BTreeSet<String> {
    amounts.keys().cloned().collect()
}

fn add_all(into: &mut Amounts, from: Amounts) {
    for (person, value) in from {
        *into.entry(person).or_default() += value;
    }
}

struct Reads(BTreeMap<String, Option<Rows>>);

impl Reads {
    fn get(&self, name: &str) -> &Rows {
        static EMPTY: Rows = Rows::new();
        self.0.get(name).and_then(Option::as_ref).unwrap_or(&EMPTY)
    }

    fn failed(&self) -> Vec<&str> {
        self.0
            .iter()
            .filter(|(_, rows)| rows.is_none())
            .map(|(name, _)| name.as_str())
            .collect()
    }
}

fn people(data: &Reads, top: usize) -> Value {
    let person = |read: &str, name: &str| by_person(data.get(read), name);
    let api_users = keys(&person("claude_api_users", "user_email"));

    let mut otel_usage = person("claude_otel_cost", "user_email");
    add_all(&mut otel_usage, person("claude_otel_tokens", "user_email"));
    let mut otel_users = keys(&otel_usage);
    otel_users.extend(keys(&person("claude_otel_started", "user_email")));

    // Telemetry only fills in the users the API does not report.
    let mut claude_sessions = person("claude_api_sessions", "user_email");
    add_all(
        &mut claude_sessions,
        person("claude_api_chats", "user_email"),
    );
    let mut fill = person("claude_otel_sessions", "user_email");
    fill.retain(|person, _| !api_users.contains(person));
    add_all(&mut claude_sessions, fill);

    let mut claude_active = keys(&person("claude_api_active", "user_email"));
    claude_active.extend(
        otel_usage
            .iter()
            .filter(|(person, usage)| **usage > 0.0 && !api_users.contains(*person))
            .map(|(person, _)| person.clone()),
    );
    let mut cursor_users = keys(&person("cursor_event_users", "email"));
    cursor_users.extend(keys(&person("cursor_dated_users", "email")));
    let codex_users = keys(&person("codex_users", "user_email"));
    // The window's own rows win: the 30-day map is read from now and can miss a login.
    let emails: BTreeMap<String, String> = data
        .get("copilot_emails")
        .iter()
        .chain(data.get("copilot_users"))
        .map(|(metric, _)| (label(metric, "user_login"), label(metric, "user_email")))
        .filter(|(login, email)| !login.is_empty() && !email.is_empty())
        .collect();
    let copilot = |read: &str| copilot_by_person(data.get(read), &emails);

    // In `AGENTS` order. `listed` keeps idle Claude and Copilot rows: `people` counts them.
    let listed = [
        &api_users | &otel_users,
        cursor_users.clone(),
        codex_users.clone(),
        keys(&copilot("copilot_users")),
    ];
    let active = [
        claude_active,
        cursor_users,
        codex_users,
        keys(&copilot("copilot_active")),
    ];
    let sessions = [
        claude_sessions,
        person("cursor_sessions", "email"),
        person("codex_sessions", "user_email"),
        copilot("copilot_sessions"),
    ];

    let everyone: BTreeSet<&String> = listed.iter().flatten().collect();
    struct Usage {
        agents: Vec<&'static str>,
        sessions: BTreeMap<&'static str, i64>,
        total: i64,
    }
    let used: BTreeMap<&String, Usage> = everyone
        .iter()
        .copied()
        .chain(active.iter().flatten())
        .map(|person| {
            let agents = (0..AGENTS.len())
                .filter(|i| active[*i].contains(person))
                .map(|i| AGENTS[i])
                .collect();
            let by_agent: BTreeMap<&'static str, i64> = (0..AGENTS.len())
                .filter_map(|i| {
                    let count = sessions[i].get(person).copied().filter(|n| *n != 0.0)?;
                    Some((AGENTS[i], whole(count)))
                })
                .collect();
            let usage = Usage {
                agents,
                total: by_agent.values().sum(),
                sessions: by_agent,
            };
            (person, usage)
        })
        .collect();

    let mut combinations: BTreeMap<String, usize> = BTreeMap::new();
    for usage in used.values().filter(|u| u.agents.len() > 1) {
        *combinations.entry(usage.agents.join(" + ")).or_default() += 1;
    }
    let mut ranked: Vec<(&&String, &Usage)> = used.iter().collect();
    ranked.sort_by_key(|(person, usage)| (-usage.total, **person));

    let per_agent: BTreeMap<&str, Value> = (0..AGENTS.len())
        .map(|i| {
            let counts = json!({ "active": active[i].len(), "listed": listed[i].len() });
            (AGENTS[i], counts)
        })
        .collect();
    json!({
        "people": everyone.len(),
        "people_with_activity": used.values().filter(|u| !u.agents.is_empty()).count(),
        "people_per_agent": per_agent,
        "people_on_2_or_more_agents": combinations.values().sum::<usize>(),
        "people_on_3_or_more_agents": used.values().filter(|u| u.agents.len() > 2).count(),
        "agent_combinations": combinations,
        "top_people_by_sessions": ranked
            .iter()
            .take(top)
            .filter(|(_, usage)| !usage.sessions.is_empty())
            .map(|(person, usage)| json!({
                "person": person,
                "sessions": usage.total,
                "sessions_by_agent": usage.sessions,
                "agents_used": usage.agents,
            }))
            .collect::<Vec<_>>(),
    })
}

/// Each agent's total, with the usage that has no email and so is no person's.
fn sessions(data: &Reads, failed: &[&str]) -> Value {
    let api_users = by_person(data.get("claude_api_users"), "user_email");
    let values = |name: &str| data.get(name).iter().map(|(_, value)| *value);
    let fill = data
        .get("claude_otel_sessions")
        .iter()
        .filter(|(metric, _)| !api_users.contains_key(&label(metric, "user_email")))
        .map(|(_, value)| *value);
    let claude: Vec<f64> = values("claude_api_sessions")
        .chain(values("claude_api_chats"))
        .chain(fill)
        .collect();
    let any_failed = |names: &[&str]| failed.iter().any(|f| names.contains(f));
    let count = |reads: &[&str], rows: Vec<f64>| {
        (!any_failed(reads) && !rows.is_empty()).then(|| whole(rows.iter().sum()))
    };
    let claude_reads = [
        "claude_api_users",
        "claude_api_sessions",
        "claude_api_chats",
        "claude_otel_sessions",
    ];
    let others = ["cursor_sessions", "codex_sessions", "copilot_org_sessions"];
    let [cursor, codex, copilot] = others.map(|name| count(&[name], values(name).collect()));
    let per_agent = [count(&claude_reads, claude), cursor, codex, copilot];
    let known: Vec<i64> = per_agent.iter().flatten().copied().collect();
    let complete = !any_failed(&claude_reads) && !any_failed(&others);
    json!({
        "per_agent": BTreeMap::from_iter(AGENTS.into_iter().zip(per_agent)),
        "total": (complete && !known.is_empty()).then(|| known.iter().sum::<i64>()),
    })
}

fn cost(data: &Reads, failed: &[&str]) -> Value {
    let read = |name: &str, amount_type: Option<&str>| amount(data.get(name), amount_type);
    let actual = [
        read("claude_cost", Some("actual")),
        read("cursor_actual", None),
        read("codex_ledger", None),
        read("copilot_net", None),
    ];
    let known: Vec<f64> = actual.iter().flatten().copied().collect();
    let any_failed = |names: &[&str]| failed.iter().any(|f| names.contains(f));
    let complete = !any_failed(&[
        "claude_cost",
        "cursor_actual",
        "codex_ledger",
        "copilot_net",
    ]);
    let total = (complete && !known.is_empty()).then(|| round2(known.iter().sum()));

    let api_users = by_person(data.get("claude_api_users"), "user_email");
    let unbilled = (!any_failed(&["claude_api_users", "claude_otel_cost"])).then(|| {
        by_person(data.get("claude_otel_cost"), "user_email")
            .iter()
            .filter(|(person, usd)| **usd > 0.0 && !api_users.contains_key(*person))
            .count()
    });
    json!({
        "actual_billed": BTreeMap::from_iter(AGENTS.into_iter().zip(actual)),
        "actual_billed_total": total,
        "days_with_billed_cost": {
            CLAUDE: (!any_failed(&["claude_cost"]))
                .then(|| days_with_rows(data.get("claude_cost"), Some("actual"))),
            CODEX: (!any_failed(&["codex_ledger"]))
                .then(|| days_with_rows(data.get("codex_ledger"), None)),
        },
        "openai_api_platform_billed": read("api_platform_cost", None),
        "claude_code_people_with_no_billed_cost": unbilled,
        "list_price": {
            CLAUDE: {
                "api_part": read("claude_cost", Some("list")),
                "still_to_add": "request-log cost of organizations the API does not \
    cover: claude-products.md, List cost, step 2",
            },
            CURSOR: read("cursor_list", None),
            CODEX: { "read_from": "`cost_usd` of the Usage query in codex.md" },
            COPILOT: read("copilot_gross", None),
        },
    })
}

fn model_name(metric: &BTreeMap<String, String>) -> String {
    static NOISE: LazyLock<[Regex; 3]> = LazyLock::new(|| {
        [r"^(anthropic|openai)/", r"\[[^\]]*\]$", r"-[0-9]{8}$"]
            .map(|pattern| Regex::new(pattern).expect("valid pattern"))
    });
    let name = NOISE.iter().fold(label(metric, "model"), |name, noise| {
        noise.replace(&name, "").into_owned()
    });
    if name.is_empty() {
        "unknown".into()
    } else {
        name
    }
}

fn models(data: &Reads) -> Value {
    fn add<'a>(
        into: &mut ByModel,
        agent: &'static str,
        rows: impl IntoIterator<Item = &'a (BTreeMap<String, String>, f64)>,
    ) {
        for (metric, value) in rows {
            *into
                .entry(model_name(metric))
                .or_default()
                .entry(agent)
                .or_default() += value;
        }
    }

    let api_users = by_person(data.get("claude_api_users"), "user_email");
    let (mut tokens, mut cost, mut unbilled) = (ByModel::new(), ByModel::new(), ByModel::new());
    add(&mut tokens, CLAUDE, data.get("claude_model_tokens"));
    add(&mut tokens, CLAUDE, data.get("claude_model_cache_writes"));
    for kind in OTEL_TOKEN_TYPES {
        let fill: Vec<_> = data
            .get(&format!("claude_otel_model_{kind}"))
            .iter()
            .filter(|(metric, _)| !api_users.contains_key(&label(metric, "user_email")))
            .collect();
        add(&mut tokens, CLAUDE, fill.iter().copied());
        add(&mut unbilled, CLAUDE, fill);
    }
    add(&mut tokens, CURSOR, data.get("cursor_model_tokens"));
    add(&mut cost, CLAUDE, data.get("claude_model_cost"));
    add(&mut cost, CURSOR, data.get("cursor_model_cost"));

    let of = |map: &ByModel, name: &str, agent: &str| {
        map.get(name)
            .and_then(|by_agent| by_agent.get(agent))
            .copied()
            .unwrap_or(0.0)
    };
    let total = |map: &ByModel, name: &str| of(map, name, CLAUDE) + of(map, name, CURSOR);
    let names: BTreeSet<&String> = tokens
        .keys()
        .chain(cost.keys())
        .filter(|name| total(&tokens, name) > 0.0 || total(&cost, name) > 0.0)
        .collect();
    let mut ranked: Vec<&String> = names.into_iter().collect();
    ranked.sort_by(|a, b| {
        total(&cost, b)
            .total_cmp(&total(&cost, a))
            .then(total(&tokens, b).total_cmp(&total(&tokens, a)))
            .then(a.cmp(b))
    });

    let row = |name: &String| {
        let agents: Vec<&str> = [CLAUDE, CURSOR]
            .into_iter()
            .filter(|agent| of(&tokens, name, agent) > 0.0 || of(&cost, name, agent) > 0.0)
            .collect();
        let by_agent: BTreeMap<&str, i64> = [CLAUDE, CURSOR]
            .into_iter()
            .map(|agent| (agent, of(&tokens, name, agent)))
            .filter(|(_, count)| *count != 0.0)
            .map(|(agent, count)| (agent, whole(count)))
            .collect();
        json!({
            "model": name,
            "agents": agents,
            "cost_usd": cost.contains_key(name).then(|| round2(total(&cost, name))),
            "tokens": whole(total(&tokens, name)),
            "tokens_by_agent": by_agent,
            "tokens_with_no_billed_cost": whole(total(&unbilled, name)),
        })
    };
    let (with_cost, no_cost): (Vec<&String>, Vec<&String>) = ranked
        .iter()
        .copied()
        .partition(|name| cost.contains_key(*name));

    let all_tokens: f64 = ranked.iter().map(|name| total(&tokens, name)).sum();
    json!({
        "covers": [CLAUDE, CURSOR],
        "still_to_add": "Before ranking: (1) claude-products.md, List cost, step 2, by \
    model, read once for every model (no filter on the model): the answer's table shows it in \
    its own `Unbilled list cost` column next to `cost_usd`, and it is the only cost of a row in \
    `models_with_no_cost`; (2) Codex rows: tokens and list-price `cost_usd` per model from the \
    Usage query in codex.md. GitHub Copilot has no cost per model. For a token total across \
    agents: `tokens_of_all_models` covers Claude and Cursor only, so add the Codex and Copilot \
    CLI tokens (cross-agent.md, Tokens row).",
        "models_with_usage": ranked.len(),
        "tokens_of_all_models": whole(all_tokens),
        // Every row: the Codex rows join before the cut to a top N.
        "models_by_cost": with_cost.into_iter().map(row).collect::<Vec<_>>(),
        "models_with_no_cost": no_cost.into_iter().map(row).collect::<Vec<_>>(),
    })
}

/// A checked window of whole UTC days, inclusive.
#[derive(Clone, Copy, Debug)]
pub struct Window {
    first: NaiveDate,
    last: NaiveDate,
    now: DateTime<Utc>,
}

impl Window {
    /// `now-30d` to `now` is 30 days, today included; fixed times take the days they touch.
    pub fn parse(start: &str, end: &str, top: usize, now: DateTime<Utc>) -> Result<Self> {
        let relative = |time: &str| time.trim().to_lowercase().starts_with("now");
        let (from, to) = (parse_datetime_at(start, now)?, parse_datetime_at(end, now)?);
        let today = now.date_naive();
        if from >= to || from.date_naive() > today {
            bail!("--start must be before --end and must not be in the future (now is {now}).");
        }
        let (first, last) = if relative(start) && relative(end) {
            let days = ((to - from).num_seconds() as u64).div_ceil(86400).max(1);
            (to.date_naive() - Days::new(days - 1), to.date_naive())
        } else {
            let last_instant = to - chrono::Duration::nanoseconds(1);
            (from.date_naive(), last_instant.date_naive())
        };
        if (last - first).num_days() >= MAX_WINDOW_DAYS {
            bail!("The window can be at most {MAX_WINDOW_DAYS} days.");
        }
        if !(1..=MAX_TOP_PEOPLE).contains(&top) {
            bail!("top must be between 1 and {MAX_TOP_PEOPLE}.");
        }
        Ok(Self {
            first,
            last: last.min(today),
            now,
        })
    }
}

/// The API answers 422 when a query passes its limit of series.
fn over_the_limit(error: &anyhow::Error) -> bool {
    matches!(error.downcast_ref(), Some(CxError::Api { status: 422, .. }))
}

/// People, sessions, cost and models across the agents. `query` runs one instant
/// PromQL query at a unix time and returns the API's response.
///
/// A failed read never turns into a zero: it is named in `warnings` and the figures
/// that need it are null. Errors only when every read failed (e.g. a bad API key).
/// `models` is most of the result's size, so it is read and returned only on request.
pub async fn summarize<F, Fut>(
    window: Window,
    top: usize,
    include_models: bool,
    query: F,
) -> Result<Value>
where
    F: Fn(String, i64) -> Fut,
    Fut: Future<Output = Result<Value>>,
{
    let Window { first, last, now } = window;
    let slots = Semaphore::new(MAX_PARALLEL_READS);
    let run = |promql: String, at: i64| {
        let (slots, query) = (&slots, &query);
        async move {
            let _slot = slots.acquire().await?;
            rows(&query(promql, at).await?)
        }
    };
    let read = |(name, promql, at): (String, String, i64)| async move {
        let mut result = run(unsplit(&promql), at).await;
        let label = split_label(&name).filter(|_| result.as_ref().is_err_and(over_the_limit));
        if let Some(label) = label {
            let parts = split(&promql, label).into_iter().map(|part| run(part, at));
            result = join_all(parts)
                .await
                .into_iter()
                .collect::<Result<Vec<Rows>>>()
                .map(|parts| parts.into_iter().flatten().collect());
        }
        (name, result)
    };

    let mut errors = BTreeSet::new();
    let reads = queries(first, last, now)
        .into_iter()
        .filter(|(name, ..)| include_models || !is_model_read(name));
    let results = join_all(reads.map(read)).await;
    let data = Reads(
        results
            .into_iter()
            .map(|(name, result)| {
                let rows = result.map_err(|e| errors.insert(format!("{e:#}"))).ok();
                (name, rows)
            })
            .collect(),
    );
    let failed = data.failed();
    if failed.len() == data.0.len() {
        let causes: Vec<String> = errors.into_iter().collect();
        bail!("every read of the summary failed: {}", causes.join("; "));
    }
    for error in errors {
        eprintln!("{}", format!("A summary read failed: {error}").yellow());
    }

    let people_failed = failed.iter().any(|name| {
        !COST_READS.contains(name) && !is_model_read(name) && *name != "copilot_org_sessions"
    });
    let models_failed = failed
        .iter()
        .any(|name| is_model_read(name) || *name == "claude_api_users");
    let mut result = json!({
        "window": {
            "first_day": first.to_string(),
            "last_day": last.to_string(),
            "timezone": "UTC",
            "days": (last - first).num_days() + 1,
        },
        "people": (!people_failed).then(|| people(&data, top)),
        "sessions": sessions(&data, &failed),
        "cost_usd": cost(&data, &failed),
    });
    if include_models {
        result["models"] = json!((!models_failed).then(|| models(&data)));
    }
    if !failed.is_empty() {
        result["warnings"] = json!([format!(
            "Could not read: {}. Figures that need them are null.",
            failed.join(", ")
        )]);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    const COST: &str = "claude_code_cost_usage_USD_total";

    fn sample(labels: Value, value: f64) -> Value {
        json!({ "metric": labels, "value": [1_700_000_000, value.to_string()] })
    }

    fn emails(value: f64, emails: &[&str]) -> Vec<Value> {
        emails
            .iter()
            .map(|e| sample(json!({ "user_email": e }), value))
            .collect()
    }

    fn total(value: f64) -> Vec<Value> {
        vec![sample(json!({}), value)]
    }

    /// Keyed by a fragment only that read's query contains; the first match wins.
    fn reads() -> Vec<(&'static str, Vec<Value>)> {
        const ANN: &str = "Ann@example.com";
        const OTEL: [&str; 2] = ["ann@example.com", "otel@example.com"];
        const CODEX_USERS: [&str; 2] = ["ANN@example.com", "hub@example.com"];
        let cur = || vec![sample(json!({ "email": "cur@example.com" }), 4.0)];
        vec![
            (
                r#""anthropic_analytics_user_.+""#,
                emails(0.0, &[ANN, "idle@example.com"]),
            ),
            ("anthropic_analytics_user_(cost", emails(1.0, &[ANN])),
            ("anthropic_analytics_user_sessions{", emails(3.0, &[ANN])),
            (
                "anthropic_analytics_user_chat_activity{",
                emails(2.0, &[ANN]),
            ),
            (
                r#"anthropic_analytics_cost{amount_type="actual""#,
                vec![sample(json!({ "model": "Opus" }), 10.0)],
            ),
            (
                "anthropic_analytics_tokens{",
                vec![sample(json!({ "model": "anthropic/opus-20260101" }), 100.0)],
            ),
            (
                "anthropic_org_cache_creation{",
                vec![sample(json!({ "model": "opus" }), 10.0)],
            ),
            (
                "sum by (user_email, model)",
                vec![
                    sample(
                        json!({ "user_email": "ann@example.com", "model": "opus" }),
                        1000.0,
                    ),
                    sample(
                        json!({ "user_email": "otel@example.com", "model": "opus[1m]" }),
                        1.0,
                    ),
                ],
            ),
            (
                "sum by (model) (sum_over_time(cursor_event_tokens_total",
                vec![
                    sample(json!({ "model": "opus" }), 5.0),
                    sample(json!({ "model": "grok" }), 7.0),
                ],
            ),
            (
                "sum by (model) (sum_over_time(cursor_event_cost_usd",
                vec![sample(json!({ "model": "grok" }), 50.0)],
            ),
            (
                "anthropic_analytics_cost{",
                vec![
                    sample(
                        json!({ "amount_type": "actual", "date": "2026-11-28" }),
                        4.0,
                    ),
                    sample(
                        json!({ "amount_type": "actual", "date": "2026-12-04" }),
                        6.0,
                    ),
                    sample(json!({ "amount_type": "list", "date": "2026-12-01" }), 12.0),
                ],
            ),
            // Ann is reported by the API, so her telemetry must not be added again.
            (
                "count by (user_email, session_id)",
                emails(7.0, &[OTEL[0], OTEL[1], ""]),
            ),
            (COST, emails(1.0, &[OTEL[0], OTEL[1], ""])),
            ("claude_code_token_usage_tokens_total", emails(1.0, &OTEL)),
            ("claude_code_session_count_total", emails(1.0, &OTEL)),
            (
                "cursor_event_(cost_usd|tokens_total)",
                vec![
                    sample(json!({ "email": " ann@example.com " }), 5.0),
                    sample(json!({ "email": "" }), 9.0),
                ],
            ),
            ("cursor_(user_conversation_total", cur()),
            (r#"dimension="intents""#, cur()),
            (
                r#"cursor_event_cost_usd{service_account=~"|none"}"#,
                total(20.0),
            ),
            ("cursor_event_cost_usd", total(21.0)),
            ("openai_analytics_codex_(credits", emails(1.0, &CODEX_USERS)),
            ("openai_analytics_codex_threads", emails(1.0, &CODEX_USERS)),
            (
                "openai_compliance_costs_usd",
                vec![sample(json!({ "date": "2026-12-03" }), 30.0)],
            ),
            ("openai_administration_cost_usd", total(60.0)),
            (
                "github_copilot_user_user_initiated_interaction_count{",
                vec![sample(
                    json!({ "user_login": "Hub", "user_email": "hub@example.com" }),
                    1.0,
                )],
            ),
            (
                "user_initiated_interaction_count_by_model_feature",
                vec![
                    sample(json!({ "user_login": "hub" }), 1.0),
                    sample(json!({ "user_login": "nomail" }), 0.0),
                ],
            ),
            (
                "loc_added_sum",
                vec![sample(json!({ "user_login": "hub" }), 1.0)],
            ),
            (
                "github_copilot_user_(cli_session_count)",
                vec![sample(json!({ "user_login": "hub" }), 6.0)],
            ),
            ("github_copilot_org_cli_session_count", total(8.0)),
            ("billing_net_amount", total(40.0)),
            ("billing_gross_amount", total(41.0)),
        ]
    }

    #[derive(Default)]
    struct Fake {
        failing: Option<&'static str>,
        empty: Option<&'static str>,
        too_large: Option<&'static str>,
        calls: Mutex<Vec<(String, i64)>>,
    }

    impl Fake {
        fn answer(&self, promql: String, at: i64) -> Result<Value> {
            self.calls.lock().unwrap().push((promql.clone(), at));
            let vector = |rows: Vec<Value>| {
                Ok(json!({
                    "status": "success",
                    "data": { "resultType": "vector", "result": rows }
                }))
            };
            let reads = reads();
            if let Some(fragment) = self.too_large.filter(|f| promql.contains(f)) {
                if !promql.contains("(?i)") {
                    return Err(CxError::Api {
                        status: 422,
                        message: "series limit exceeded".into(),
                    }
                    .into());
                }
                let first = promql.contains("[a-b]");
                let rows = reads.into_iter().find(|(f, _)| first && *f == fragment);
                return vector(rows.map(|(_, rows)| rows).unwrap_or_default());
            }
            let (fragment, rows) = reads
                .into_iter()
                .find(|(f, _)| promql.contains(f))
                .expect("a known read");
            if self.failing == Some(fragment) {
                bail!("metrics API down");
            }
            vector(if self.empty == Some(fragment) {
                Vec::new()
            } else {
                rows
            })
        }

        async fn summary(&self, top: usize) -> Value {
            self.summary_with(top, true).await
        }

        async fn summary_with(&self, top: usize, include_models: bool) -> Value {
            let window =
                Window::parse("2026-11-28T00:00:00Z", "2026-12-05T00:00:00Z", top, now()).unwrap();
            summarize(window, top, include_models, |q, at| async move {
                self.answer(q, at)
            })
            .await
            .expect("the summary should not fail")
        }
    }

    fn now() -> DateTime<Utc> {
        "2026-12-20T10:00:00Z".parse().unwrap()
    }

    #[tokio::test]
    async fn people_are_merged_by_email_across_agents() {
        let result = Fake::default().summary(10).await;
        let people = &result["people"];

        // ann, idle, otel, cur, hub and the Copilot login with no email.
        assert_eq!(people["people"], 6);
        assert_eq!(people["people_with_activity"], 4);
        assert_eq!(people["people_on_2_or_more_agents"], 2);
        assert_eq!(people["people_on_3_or_more_agents"], 1);
        assert_eq!(
            people["agent_combinations"],
            json!({ "Claude + Cursor + Codex": 1, "Codex + GitHub Copilot": 1 })
        );
        assert_eq!(
            people["people_per_agent"][COPILOT],
            json!({ "active": 1, "listed": 2 })
        );
    }

    #[tokio::test]
    async fn sessions_do_not_count_a_claude_user_twice() {
        let result = Fake::default().summary(3).await;
        assert_eq!(
            result["people"]["top_people_by_sessions"],
            json!([
                {
                    "person": "hub@example.com", "sessions": 7,
                    "sessions_by_agent": { "Codex": 1, "GitHub Copilot": 6 },
                    "agents_used": ["Codex", "GitHub Copilot"]
                },
                {
                    "person": "otel@example.com", "sessions": 7,
                    "sessions_by_agent": { "Claude": 7 }, "agents_used": ["Claude"]
                },
                {
                    "person": "ann@example.com", "sessions": 6,
                    "sessions_by_agent": { "Claude": 5, "Codex": 1 },
                    "agents_used": ["Claude", "Cursor", "Codex"]
                }
            ])
        );
    }

    #[tokio::test]
    async fn sessions_per_agent_include_usage_with_no_email() {
        // Claude: API 3 + chats 2 + telemetry of otel 7 and of the row with no email 7.
        assert_eq!(
            Fake::default().summary(10).await["sessions"],
            json!({
                "per_agent": { CLAUDE: 19, CURSOR: 4, CODEX: 2, COPILOT: 8 },
                "total": 33,
            })
        );
    }

    #[tokio::test]
    async fn sessions_of_an_agent_with_no_data_are_null_not_zero() {
        let fake = Fake {
            empty: Some("github_copilot_org_cli_session_count"),
            ..Fake::default()
        };
        let sessions = fake.summary(10).await["sessions"].take();
        assert_eq!(sessions["per_agent"][COPILOT], Value::Null);
        assert_eq!(sessions["total"], 25);
    }

    #[tokio::test]
    async fn a_failed_sessions_read_gives_no_total_and_keeps_people() {
        let fake = Fake {
            failing: Some("github_copilot_org_cli_session_count"),
            ..Fake::default()
        };
        let result = fake.summary(10).await;
        assert_eq!(result["sessions"]["per_agent"][COPILOT], Value::Null);
        assert_eq!(result["sessions"]["per_agent"][CODEX], 2);
        assert_eq!(result["sessions"]["total"], Value::Null);
        assert_eq!(result["people"]["people"], 6);
    }

    #[tokio::test]
    async fn costs_keep_billed_and_list_apart() {
        let result = Fake::default().summary(10).await;
        let cost = &result["cost_usd"];

        assert_eq!(
            cost["actual_billed"],
            json!({ "Claude": 10.0, "Cursor": 20.0, "Codex": 30.0, "GitHub Copilot": 40.0 })
        );
        assert_eq!(cost["actual_billed_total"], 100.0);
        assert_eq!(cost["claude_code_people_with_no_billed_cost"], 1);
        assert_eq!(cost["list_price"][CLAUDE]["api_part"], 12.0);
        assert_eq!(cost["list_price"][CURSOR], 21.0);
        assert_eq!(cost["list_price"][COPILOT], 41.0);
        assert_eq!(cost["openai_api_platform_billed"], 60.0);
        assert_eq!(
            cost["days_with_billed_cost"],
            json!({
                "Claude": { "days": 2, "first_day": "2026-11-28", "last_day": "2026-12-04" },
                "Codex": { "days": 1, "first_day": "2026-12-03", "last_day": "2026-12-03" }
            })
        );
    }

    #[tokio::test]
    async fn models_merge_claude_and_cursor_by_name() {
        let result = Fake::default().summary(10).await;
        assert_eq!(result["models"]["models_with_usage"], 2);
        assert_eq!(result["models"]["tokens_of_all_models"], 126);
        assert_eq!(
            result["models"]["models_by_cost"],
            json!([
                {
                    "model": "grok", "agents": ["Cursor"], "cost_usd": 50.0,
                    "tokens": 7, "tokens_by_agent": { "Cursor": 7 },
                    "tokens_with_no_billed_cost": 0
                },
                // 100 API + 10 cache writes + 4 token types of the user the API misses + 5 Cursor.
                {
                    "model": "opus", "agents": ["Claude", "Cursor"], "cost_usd": 10.0,
                    "tokens": 119, "tokens_by_agent": { "Claude": 114, "Cursor": 5 },
                    "tokens_with_no_billed_cost": 4
                }
            ])
        );
    }

    #[tokio::test]
    async fn every_model_is_returned_whatever_the_top() {
        let result = Fake::default().summary(1).await;
        assert_eq!(result["models"]["models_with_usage"], 2);
        let rows = result["models"]["models_by_cost"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
    }

    #[tokio::test]
    async fn models_are_read_only_on_request() {
        let (short, full) = (Fake::default(), Fake::default());
        let result = short.summary_with(10, false).await;
        let mut expected = full.summary(10).await;
        expected.as_object_mut().unwrap().remove("models");
        assert_eq!(result, expected);
        let reads = |fake: &Fake| fake.calls.lock().unwrap().len();
        assert_eq!(reads(&full) - reads(&short), 9);
    }

    #[tokio::test]
    async fn an_error_that_is_not_the_series_limit_is_not_split() {
        let fake = Fake {
            failing: Some(COST),
            ..Fake::default()
        };
        assert_eq!(fake.summary(10).await["people"], Value::Null);
        let calls = fake.calls.lock().unwrap();
        assert!(!calls.iter().any(|(q, _)| q.contains("(?i)")));
    }

    #[tokio::test]
    async fn a_model_with_no_cost_row_has_null_cost_not_zero() {
        let fake = Fake {
            empty: Some("sum by (model) (sum_over_time(cursor_event_cost_usd"),
            ..Fake::default()
        };
        let result = fake.summary(10).await;
        let grok = &result["models"]["models_with_no_cost"][0];
        assert_eq!(grok["model"], "grok");
        assert_eq!(grok["cost_usd"], Value::Null);
        let with_cost = result["models"]["models_by_cost"].as_array().unwrap();
        assert_eq!(with_cost.len(), 1);
    }

    #[tokio::test]
    async fn a_failed_model_read_gives_null_models_only() {
        let fake = Fake {
            failing: Some("anthropic_org_cache_creation{"),
            ..Fake::default()
        };
        let result = fake.summary(10).await;
        assert_eq!(result["models"], Value::Null);
        assert_eq!(result["people"]["people"], 6);
        assert_eq!(result["cost_usd"]["actual_billed_total"], 100.0);
    }

    #[tokio::test]
    async fn a_failed_people_read_gives_null_people_and_keeps_cost() {
        let fake = Fake {
            failing: Some("openai_analytics_codex_(credits"),
            ..Fake::default()
        };
        let result = fake.summary(10).await;
        assert_eq!(result["people"], Value::Null);
        assert_eq!(result["cost_usd"]["actual_billed_total"], 100.0);
        assert_eq!(
            result["warnings"],
            json!(["Could not read: codex_users. Figures that need them are null."])
        );
    }

    #[tokio::test]
    async fn a_failed_cost_read_gives_no_total() {
        let fake = Fake {
            failing: Some("billing_net_amount"),
            ..Fake::default()
        };
        let result = fake.summary(10).await;
        assert_eq!(result["cost_usd"]["actual_billed"][COPILOT], Value::Null);
        assert_eq!(result["cost_usd"]["actual_billed_total"], Value::Null);
        assert_eq!(result["people"]["people"], 6);
    }

    #[tokio::test]
    async fn an_agent_with_no_billing_data_is_null_and_left_out_of_the_total() {
        let fake = Fake {
            empty: Some("openai_compliance_costs_usd"),
            ..Fake::default()
        };
        let result = fake.summary(10).await;
        assert_eq!(result["cost_usd"]["actual_billed"][CODEX], Value::Null);
        assert_eq!(result["cost_usd"]["actual_billed_total"], 70.0);
        assert!(result.get("warnings").is_none());
    }

    #[tokio::test]
    async fn a_read_over_the_series_limit_is_split_by_email() {
        let fake = Fake {
            too_large: Some(COST),
            ..Fake::default()
        };
        assert_eq!(fake.summary(10).await, Fake::default().summary(10).await);

        let calls = fake.calls.lock().unwrap();
        let split: Vec<&String> = calls
            .iter()
            .map(|(q, _)| q)
            .filter(|q| q.contains(COST) && q.contains("(?i)"))
            .collect();
        assert_eq!(split.len(), 8);
        let rest = r#"user_email!~"(?i)[a-z].*""#;
        assert_eq!(split.iter().filter(|q| q.contains(rest)).count(), 1);
    }

    #[tokio::test]
    async fn cursor_model_reads_are_split_over_the_series_limit() {
        for read in [
            "sum by (model) (sum_over_time(cursor_event_cost_usd",
            "sum by (model) (sum_over_time(cursor_event_tokens_total",
        ] {
            let fake = Fake {
                too_large: Some(read),
                ..Fake::default()
            };
            assert_eq!(fake.summary(10).await, Fake::default().summary(10).await);
        }
    }

    #[test]
    fn a_copilot_login_with_and_without_email_is_one_person() {
        let row = |labels: &[(&str, &str)]| {
            let labels = labels.iter().map(|(k, v)| (k.to_string(), v.to_string()));
            (labels.collect::<BTreeMap<_, _>>(), 1.0)
        };
        let rows = vec![
            row(&[("user_login", "Late"), ("user_email", "ann@example.com")]),
            row(&[("user_login", "late")]),
        ];
        let data = Reads(BTreeMap::from([
            ("copilot_users".to_string(), Some(rows.clone())),
            ("copilot_active".to_string(), Some(rows)),
        ]));
        assert_eq!(people(&data, 10)["people"], 1);
    }

    #[test]
    fn a_window_is_rounded_to_whole_utc_days() {
        for (start, end, first, last) in [
            ("now-30d", "now", "2026-11-21", "2026-12-20"),
            ("now-31d", "now-1d", "2026-11-20", "2026-12-19"),
            ("now-6h", "now", "2026-12-20", "2026-12-20"),
            (
                "2026-12-01T00:00:00Z",
                "2026-12-04T23:59:59Z",
                "2026-12-01",
                "2026-12-04",
            ),
        ] {
            let window = Window::parse(start, end, 10, now()).unwrap();
            assert_eq!(window.first.to_string(), first);
            assert_eq!(window.last.to_string(), last);
        }
    }

    #[tokio::test]
    async fn each_read_runs_at_its_own_time() {
        let fake = Fake::default();
        fake.summary(10).await;
        let calls = fake.calls.lock().unwrap();
        let time_of = |fragment: &str| {
            let found = calls.iter().find(|(q, _)| q.contains(fragment));
            found.expect("the read ran").1
        };
        assert!(calls.iter().all(|(q, _)| !q.contains(SPLIT)));
        assert_eq!(
            time_of("sum(sum_over_time(cursor_event_cost_usd[604800s]))"),
            1796428800, // 2026-12-05T00:00:00Z
        );
        assert_eq!(
            time_of("openai_compliance_costs_usd"),
            1796428800 + 3 * 86400
        );
        assert_eq!(time_of("anthropic_analytics_user_.+"), now().timestamp());
    }

    #[tokio::test]
    async fn an_error_when_every_read_fails() {
        let window =
            Window::parse("2026-11-28T00:00:00Z", "2026-12-05T00:00:00Z", 10, now()).unwrap();
        let result = summarize(window, 10, true, |_, _| async { bail!("unauthorized") }).await;
        assert!(result.unwrap_err().to_string().contains("unauthorized"));
    }

    #[test]
    fn a_response_that_is_not_a_vector_is_a_failed_read() {
        assert!(rows(&json!({ "status": "error", "error": "too many series" })).is_err());
        let scalar =
            json!({ "status": "success", "data": { "resultType": "scalar", "result": [1, "0"] } });
        assert!(rows(&scalar).is_err());
    }

    #[test]
    fn rejects_a_bad_window() {
        const DEC_1: &str = "2026-12-01T00:00:00Z";
        for (start, end, top, message) in [
            ("yesterday", "now", 10, "yesterday"),
            ("2026-12-04T00:00:00Z", DEC_1, 10, "must be before"),
            (
                "2999-01-01T00:00:00Z",
                "2999-01-02T00:00:00Z",
                10,
                "in the future",
            ),
            ("2026-01-01T00:00:00Z", DEC_1, 10, "at most 92 days"),
            ("now-93d", "now", 10, "at most 92 days"),
            ("now-1d", "now", 0, "between 1 and 200"),
            ("now-1d", "now", 201, "between 1 and 200"),
        ] {
            let error = Window::parse(start, end, top, now()).unwrap_err();
            assert!(error.to_string().contains(message), "{error}");
        }
    }

    #[test]
    fn a_window_that_ends_later_stops_today() {
        let window =
            Window::parse("2026-12-18T00:00:00Z", "2026-12-25T00:00:00Z", 10, now()).unwrap();
        assert_eq!(window.last.to_string(), "2026-12-20");
    }

    #[test]
    fn no_claude_read_counts_cowork() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let reads = queries(day, day, now());
        let claude: Vec<&String> = reads
            .iter()
            .map(|(_, promql, _)| promql)
            .filter(|promql| promql.contains("anthropic_"))
            .collect();

        assert_eq!(claude.len(), 8);
        for promql in claude {
            assert!(
                promql.contains(NOT_COWORK)
                    || promql.contains(r#"product="claude_code""#)
                    || promql.contains(r#"product!~"claude_code|cowork|all""#),
                "{promql}"
            );
        }
    }
}
