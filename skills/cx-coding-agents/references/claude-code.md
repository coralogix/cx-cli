# Claude Code

This file covers Claude Code's own telemetry. Almost everything (cost, tokens, sessions, users, models, tools, code impact, repos) comes from **PromQL metrics**. Per-request cost and tokens, reasoning effort and prompt/response text live in its **OTel logs dataset**, the source of per-session cost. [roi.md](roi.md) joins the same logs and spans to tickets and PRs.

## Integration types

Check which integrations are connected first and read the `CLAUDE_CODE` entry. This file covers the two telemetry types; the Anthropic API key types (`VENDOR_ANALYTICS_API`, `VENDOR_ADMIN_API`, `VENDOR_COMPLIANCE_API`) are in claude-products.md.

| Integration type | Set up by | Data it provides | Cost fidelity | Notable gaps |
|---|---|---|---|---|
| `NATIVE_OTLP` | Claude Code's own OTel exporter (`CLAUDE_CODE_ENABLE_TELEMETRY=1` + OTLP env, usually distributed via Claude Code managed settings or MDM). Detected by `claude_code_cost_usage_USD_total` | All `claude_code_*` metrics below (cost, tokens, sessions, active time, lines/commits/PRs, edit-tool decisions, per `user_email`/`session_id`/`model`), plus OTel log events in the logs dataset (`cost_usd`, tokens, `effort`, events). Prompt and response text only if prompt capture was enabled (`OTEL_LOG_USER_PROMPTS`, `OTEL_LOG_RAW_API_BODIES`) | **List-price estimate.** Claude Code computes it client-side as tokens × the model's public price; report it as a list-price estimate: actual cost is not provided via OTel, and the estimate excludes seat and plan-specific pricing. For subscription seats (Pro/Max/Team/Enterprise) it is not what the org pays | Covers the machines the configuration reached. No seats, adoption, claude.ai chats or billed cost. No repos (needs the hook) |
| `CORALOGIX_HOOK` | Coralogix repository-tracking `PostToolUse` hook (`claude.py`) on the developer machine. Detected by `claude_code_session_repo_info` | One metric, `claude_code_session_repo_info`: `session_id` → `repository_name` | None (no tokens or cost of its own) | `user_email` is not always set. Useful only joined to `NATIVE_OTLP` metrics on `session_id`. Managed vs. unmanaged repo classification also needs the customer's GitHub App connection |

### Answering by integration
- An integration that could not be verified: say the data may be missing, never report zero.
- **Only `NATIVE_OTLP`**: every $ figure is an estimate at list price. Say so explicitly ("estimated list-price cost reported by Claude Code, not your bill"). Billed cost needs the Anthropic Analytics API, which is available on the Claude Enterprise plan (claude-products.md). Activity numbers cover the machines the telemetry configuration reached (usually org-wide via managed settings or MDM), which may not be every licensed seat.
- **No `CORALOGIX_HOOK`**: no per-repo data. Say repo attribution needs the Coralogix repository-tracking hook; don't guess repos from app/subsystem names.
- **`CORALOGIX_HOOK` without `NATIVE_OTLP`**: you can list repos and session ids, but there is no cost, tokens or user to attach to them.
- **No `NATIVE_OTLP`** (API types only): no sessions detail, transcripts, prompts, effort, repos or live data. Use claude-products.md.
- **Empty logs dataset with `NATIVE_OTLP` present**: log export may be off, or the range is older than the current dataset (see Data sources). Per-session cost falls back to the cost metric and prompt text can't be shown; metrics are still valid.

## Data sources

| Signal | Identifier | Holds | Query |
|---|---|---|---|
| Metrics (`NATIVE_OTLP`) | `claude_code_*` (OTel counters, per session) | Cost, tokens, sessions, active time, lines/commits/PRs, edit-tool decisions | PromQL |
| Metric (info, `CORALOGIX_HOOK`) | `claude_code_session_repo_info` | session to `repository_name` mapping (git remote URL) | PromQL |
| Logs dataset (`NATIVE_OTLP` log export) | `source default/ai.raw.anthropic.claude_code.logs`; events before 2026-11-10 are in `source ai.sessions.claude` (legacy name `ai_sessions_claude`) | Per-event session log: one `api_request` per model call (`cost_usd`, tokens, `effort`), user prompts, API response bodies, tool events | DataPrime |

For a range that starts before 2026-11-10, read both: `source default/ai.raw.anthropic.claude_code.logs | union (source ai.sessions.claude)`. A missing source fails the whole query, so drop the one that does not exist (or use `ai_sessions_claude`).

## Metrics and labels

All are cumulative counters split per session, except the info series.

| Metric | Meaning (unit) | Has `model`? |
|---|---|---|
| `claude_code_cost_usage_USD_total` | Estimated cost, USD (list price) | yes |
| `claude_code_token_usage_tokens_total` | Tokens; `type` = `input` / `output` / `cacheRead` / `cacheCreation` | yes |
| `claude_code_session_count_total` | Session starts (count) | **no** |
| `claude_code_active_time_total_s_total` | Active time, seconds | no |
| `claude_code_lines_of_code_count_total` | Lines; `type` = `added` / `removed` | no |
| `claude_code_commit_count_total` | Git commits | no |
| `claude_code_pull_request_count_total` | Pull requests | no |
| `claude_code_code_edit_tool_decision_total` | Edit-tool permission decisions; `tool_name` (edit tools only, e.g. `Edit`, `Write`, `NotebookEdit`), `decision` (`accept`, `reject`) | no |
| `claude_code_session_repo_info` | Info series (value 1): `session_id`, `repository_name`, `cx_application_name`, `cx_subsystem_name`; `user_email` is not always set | no |

Dimensions (exact label names):
- user: `user_email`
- model: `model` (values can carry suffixes like `claude-opus-4-8[1m]` or `-20250101`)
- session: `session_id`
- repo: `repository_name` (only on `claude_code_session_repo_info`)
- Coralogix routing: `cx_application_name`, `cx_subsystem_name`
- Claude org/login: `organization_id`
- tool: `tool_name`, decision: `decision`; token/line kind: `type`

## How to read

- Counters: always `sum(increase(<metric>{<filters>}[<range>]))` with `<range>` = the whole window, run as an instant query at the window end. For a trend, a range query with `[<step>]` = the step (suggested step: `max(60s, range/100)`). Never read raw values. Very short windows can show `increase()` extrapolation spikes; prefer wider steps.
- Group with `sum by (<label>)`. Distinct counts are `count(count by (<label>) (increase(...)))`.
- Model filter: use this tolerant regex, `model=~"(claude-opus-4-8)(-\\d{8})?(\\[[^\\]]*\\])?"`. Never put `model` on a metric that lacks it (the series vanish).
- Unfiltered org-wide token queries can exceed the backend series budget (422). Narrow with a filter or split by `type` (one query per type, sum the results). Sum the full per-type results per user or session first, then rank: a `topk` on each type before the sum drops parts of the totals.

## Definitions

- **Cost**: `claude_code_cost_usage_USD_total`, Claude Code's client-side list-price estimate. Label it "estimated" in every answer. If the team also has `VENDOR_ANALYTICS_API`, billed cost comes from there (claude-products.md).
- **Session**: one `session_id`. Distinct sessions = distinct `session_id` on the token metric with `type="input"` (every session bills input; the matcher only cuts series). `claude_code_session_count_total` counts session starts and has no `model`; for sessions scoped to a model, count distinct `session_id` on the cost metric with the model filter. Sessions per model the same way, by `(model, session_id)`.
- **Session cost**: the sum of `cost_usd` over the session's `api_request` events in the logs dataset, over the whole session: read from 60 days before the window start to now, not clipped to the window. Use `claude_code_cost_usage_USD_total` only for a session with no log rows; the two can differ widely. Rank sessions (most expensive, a user's top sessions) by this cost, taking as candidates the sessions with cost in the window on the metric or on `api_request` rows.
- **Session start** in a window: its first activity inside the window, never earlier. On the metric, the first sample time of the raw counter `sum by (session_id) (claude_code_cost_usage_USD_total)` in a range query from the window start at a 5-minute step (raw samples, not `increase`). On the logs, the earliest `api_request` time minus its `duration_ms` (a record's time is the end of the call).
- **Session tokens** in a list or ranking of sessions: `sum by (session_id) (increase(claude_code_token_usage_tokens_total[<window>]))` over all four types, inside the window, even though the same list takes session cost from the logs over the whole session. For one session's own detail: the sum of `input_tokens + output_tokens + cache_read_tokens + cache_creation_tokens` over its `api_request` rows, whole session. The two can differ widely: give the one asked for and name the other in one line.
- **One session's steps** (spans in `default/ai.raw.anthropic.claude_code.spans`, `tags['session.id']`): prompts (turns) = `claude_code.interaction` spans; model requests = `claude_code.llm_request` spans plus `api_request` log rows whose `request_id` has no span; tool calls = `claude_code.tool` spans, and MCP calls are those whose `tool_name` starts with `mcp__`, reported apart from the other tool calls. A session with no spans uses its log events (`user_prompt`, `api_request`, `api_error`, `tool_result`).
- **One session's repositories**: the repos of its `session_branch_link` rows (roi.md) plus `vcs.owner.name` / `vcs.repository.name` on its spans and logs, merged as `org/repo`; `claude_code_session_repo_info` can miss them.
- **Active user**: a distinct `user_email` with input tokens in the window.
- **Tokens**: `input` is uncached input only. Input tokens as billed = `input + cacheRead + cacheCreation`. All tokens = all four types.
- **Cache hit rate**: `cacheRead` ÷ (`input` + `cacheRead` + `cacheCreation`); cache creation counts in the denominator.
- **Effective $/1M tokens** for a model: its cost ÷ its tokens (all types) × 1,000,000.
- **Acceptance rate**: `decision="accept"` ÷ all decisions on `claude_code_code_edit_tool_decision_total`. Only edit-type tools are reported, not every tool call.
- **Code impact**: lines (`type="added"` / `"removed"`), commits and PRs from their counters; they are lines accepted into the working copy, not committed lines.
- **Work type**: there is no work-type or task-category dimension. Use sessions over time, tokens by type, tools, code impact and the `effort` split instead.

## Repositories (needs `CORALOGIX_HOOK` + `NATIVE_OTLP`)

A repo is reachable only by joining `claude_code_session_repo_info` to the other metrics on `session_id`. Read the map with `max_over_time` (it is an info series, not a counter):

```promql
max by (session_id, repository_name) (max_over_time(claude_code_session_repo_info{<app/subsystem/session_id filters only>}[<range>]))
```

- Per-repo values: join the map with per-session values (`sum by (session_id) (increase(<metric>[<range>]))`) yourself. A session's cost, tokens, lines, commits or PRs are **split evenly across its repos**. Per-repo cost is therefore an approximation. Sessions with no repo row are outside the split. The hook's `repository_name="unknown"` row is usage without a repo: keep it in rankings. A repo's share = its value ÷ the sum over all repo rows (the `unknown` row included), not ÷ the org total.
- A user's row for one repo: cost, tokens and sessions from that repo's split; the user's models are every model they used in the window, not only on that repo (the repo-scoped model list is the other reading).
- Users per repo, joined server-side:
  ```promql
  group by (user_email, repository_name) (
    max by (session_id, repository_name) (max_over_time(claude_code_session_repo_info[<range>]))
    * on(session_id) group_left(user_email)
    max by (session_id, user_email) (increase(claude_code_cost_usage_USD_total{<filters>}[<range>])))
  ```
- `repository_name` is a raw git remote URL: merge the https and ssh spellings of the same repo and show `org/repo`.
- The org-wide map is the heaviest query. For one user, first get their `session_id`s and pass `session_id=~"id1|id2|…"` (at most 100 per query).

## Session logs dataset

Records come in two shapes, `$d.logRecord.<field>` and `$d.<field>` (older records): always read both with `firstNonNull(nested, flat)` or you undercount. Cast numbers with `:number`.

| Field (under `attributes`) | Meaning |
|---|---|
| `session.id` (or flat `session_id`) | Session id, same as the metric `session_id` |
| `user.email` (or `user_email`) | User |
| `event.name` | Event type, e.g. `api_request`, `user_prompt`, `tool_result`; the body also holds it as `claude_code.<event>` (`claude_code.api_response_body` and `claude_code.api_error` have only the body) |
| `prompt` | User prompt text on `claude_code.user_prompt`; `<REDACTED>` when prompt logging is off |
| `body` | Raw API response JSON on `claude_code.api_response_body`; assistant text = the `text` blocks inside its `content` |
| `cost_usd` | Per-request list-price cost (number), only on `api_request` |
| `model`, `input_tokens`, `output_tokens`, `cache_read_tokens`, `cache_creation_tokens`, `duration_ms` | Model and tokens of one request, and its duration in ms, on `api_request` |
| `effort` | Reasoning effort (`low`, `medium`, `high`, `xhigh`, `max`), only on API-request events |

Session transcript (needs prompt capture):

```dataprime
source default/ai.raw.anthropic.claude_code.logs
| filter ($d.logRecord.attributes['session.id'] == '<session_id>' || $d.attributes['session.id'] == '<session_id>' || $d.attributes['session_id'] == '<session_id>') && (['claude_code.user_prompt', 'claude_code.api_response_body'].arrayContains($d.logRecord.body) || ['claude_code.user_prompt', 'claude_code.api_response_body'].arrayContains($d.body))
| create body_norm from firstNonNull($d.logRecord.body, $d.body)
| create resp_body from firstNonNull($d.logRecord.attributes['body'], $d.attributes['body'])
| create prompt_norm from firstNonNull($d.logRecord.attributes['prompt'], $d.attributes['prompt'])
| create ts_norm from firstNonNull($d.logRecord.timeUnixNano, $d.timeUnixNano)
| extract $d.resp_body into parsed using jsonobject()
| create role from case { $d.body_norm == 'claude_code.user_prompt' -> 'user', $d.body_norm == 'claude_code.api_response_body' -> 'assistant', _ -> 'unknown' }
| dedupeby $d.ts_norm, $d.body_norm orderby $d.ts_norm asc
| choose $d.role as role, $d.prompt_norm as prompt, $d.parsed.content as content_blocks, $d.parsed.text as flat_text, $d.ts_norm as ts
```

A user prompt is a record whose body is `claude_code.user_prompt` or whose `event.name` is `user_prompt`.

## Caveats

- Cost is Claude Code's own list-price estimate, never the customer's invoice.
- Sessions, active time, lines, commits, PRs, tool decisions and repo info have **no `model` label**: model filters can't apply to them.
- `claude_code_session_repo_info` is not a reliable source of `user_email`; per-user repo answers use the `session_id` join.
- `cost_usd` and `effort` exist only on API-request events.
- Empty metrics = no `NATIVE_OTLP` (check the connected integrations) or nothing in this window (use a window of at least 1h). Empty logs dataset with non-empty metrics = event logging not exported or the range is older than the dataset; don't treat as zero usage.
