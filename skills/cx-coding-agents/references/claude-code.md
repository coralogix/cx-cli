# Claude Code

The recipes in this file use **no spans**; [roi.md](roi.md) reads Claude Code's spans and per-request logs. Almost everything (cost, tokens, sessions, users, models, tools, code impact, repos) comes from **PromQL metrics**. Prompt/response text and the reasoning-effort fields live only in a **dedicated logs dataset**.

## Integration types

Check which integrations are connected first and read the `CLAUDE_CODE` entry. This file covers the two telemetry types; the Anthropic API key types (`VENDOR_ANALYTICS_API`, `VENDOR_ADMIN_API`, `VENDOR_COMPLIANCE_API`) are in claude-products.md.

| Integration type | Set up by | Data it provides | Cost fidelity | Notable gaps |
|---|---|---|---|---|
| `NATIVE_OTLP` | Claude Code's own OTel exporter (`CLAUDE_CODE_ENABLE_TELEMETRY=1` + OTLP env, usually distributed via Claude Code managed settings or MDM). Detected by `claude_code_cost_usage_USD_total` | All `claude_code_*` metrics below (cost, tokens, sessions, active time, lines/commits/PRs, edit-tool decisions, per `user_email`/`session_id`/`model`), plus OTel log events in `source ai.sessions.claude` (`cost_usd`, `effort`, events). Prompt and response text only if prompt capture was enabled (`OTEL_LOG_USER_PROMPTS`, `OTEL_LOG_RAW_API_BODIES`) | **List-price estimate.** Claude Code computes it client-side as tokens × the model's public price. Call it "Estimated cost": actual cost is not provided via OTel, and the estimate excludes seat and plan-specific pricing. For subscription seats (Pro/Max/Team/Enterprise) it is not what the org pays | Covers the machines the configuration reached. No seats, adoption, claude.ai chats or billed cost. No repos (needs the hook) |
| `CORALOGIX_HOOK` | Coralogix repository-tracking `PostToolUse` hook (`claude.py`) on the developer machine. Detected by `claude_code_session_repo_info` | One metric, `claude_code_session_repo_info`: `session_id` → `repository_name` | None (no tokens or cost of its own) | No `user_email`. Useful only joined to `NATIVE_OTLP` metrics on `session_id`. Managed vs. unmanaged repo classification also needs the customer's GitHub App connection |

### Answering by integration
- An integration that could not be verified: say the data may be missing, never report zero.
- **Only `NATIVE_OTLP`**: every $ figure is an estimate at list price. Say so explicitly ("estimated list-price cost reported by Claude Code, not your bill"). Billed cost needs the Anthropic Analytics API, which is available on the Claude Enterprise plan (claude-products.md). Activity numbers cover the machines the telemetry configuration reached (usually org-wide via managed settings or MDM), which may not be every licensed seat.
- **No `CORALOGIX_HOOK`**: no per-repo data. Say repo attribution needs the Coralogix repository-tracking hook; don't guess repos from app/subsystem names.
- **`CORALOGIX_HOOK` without `NATIVE_OTLP`**: you can list repos and session ids, but there is no cost, tokens or user to attach to them.
- **No `NATIVE_OTLP`** (API types only): no sessions detail, transcripts, prompts, effort, repos or live data. Use the API recipes in claude-products.md.
- **Empty `ai.sessions.claude` with `NATIVE_OTLP` present**: log export or prompt capture may be off, or the legacy dataset name is in use. Prompt text can't be shown; metrics are still valid.

## Data sources

| Signal | Identifier | Holds | Query |
|---|---|---|---|
| Metrics (`NATIVE_OTLP`) | `claude_code_*` (OTel counters, per session) | Cost, tokens, sessions, active time, lines/commits/PRs, edit-tool decisions | PromQL instant query (totals/rankings), PromQL range query (trends) |
| Metric (info, `CORALOGIX_HOOK`) | `claude_code_session_repo_info` | session to `repository_name` mapping (git remote URL) | PromQL |
| Logs dataset (`NATIVE_OTLP` log export) | `source ai.sessions.claude` (legacy name: `source ai_sessions_claude`) | Per-event session log: user prompts, API response bodies, `cost_usd`, `effort` | DataPrime |

Which dataset name exists depends on the account. Try `ai.sessions.claude` first; if empty, retry `ai_sessions_claude`.

## Metrics and labels

| Metric | Meaning | Has `model`? |
|---|---|---|
| `claude_code_cost_usage_USD_total` | Estimated cost, USD (list price) | yes |
| `claude_code_token_usage_tokens_total` | Tokens; `type` = `input` / `output` / `cacheRead` / `cacheCreation` | yes |
| `claude_code_session_count_total` | Session starts | **no** |
| `claude_code_active_time_total_s_total` | Active time, seconds | no |
| `claude_code_lines_of_code_count_total` | Lines; `type` = `added` / `removed` | no |
| `claude_code_commit_count_total` | Git commits | no |
| `claude_code_pull_request_count_total` | Pull requests | no |
| `claude_code_code_edit_tool_decision_total` | Edit-tool permission decisions; `tool_name`, `decision` (`accept`, …) | no |
| `claude_code_session_repo_info` | Info series; labels only `session_id`, `repository_name`, `cx_application_name`, `cx_subsystem_name` | no (and **no `user_email`**) |

Dimensions (exact label names):
- user: `user_email`
- model: `model` (values can carry suffixes like `claude-opus-4-8[1m]` or `-20250101`)
- session: `session_id`
- repo: `repository_name` (only on `claude_code_session_repo_info`)
- Coralogix routing: `cx_application_name`, `cx_subsystem_name`
- Claude org/login: `organization_id` (on token metric)
- tool: `tool_name`, decision: `decision`; token/line kind: `type`

`<filters>` below = any comma-joined matchers, e.g. `user_email="a@b.com",cx_application_name="x"`. For a model filter use this tolerant regex: `model=~"(claude-opus-4-8)(-\\d{8})?(\\[[^\\]]*\\])?"`. Don't put `model` on metrics that lack it (the series vanish). `<range>` = whole selected window (e.g. `7d`), run as an instant query at the end of the window.

## Query recipes

### Overview / headline KPIs

```promql
sum(increase(claude_code_cost_usage_USD_total{<filters>}[<range>]))
```
Total estimated cost (list price, see Integration types).

```promql
count(count by (session_id) (increase(claude_code_token_usage_tokens_total{type="input",<filters>}[<range>])))
```
Distinct sessions (the `type="input"` matcher is only to cut series count; every session bills input).

```promql
count(count by (user_email) (increase(claude_code_token_usage_tokens_total{type="input",<filters>}[<range>])))
```
Active users.

```promql
sum(increase(claude_code_active_time_total_s_total{<filters>}[<range>]))
```
Active time in seconds.

### Cost breakdown

```promql
sum by (model) (increase(claude_code_cost_usage_USD_total{<filters>}[<range>]))
```
Cost by model. Swap `model` for `cx_application_name` or `cx_subsystem_name` for those splits.

```promql
sum(increase(claude_code_cost_usage_USD_total{<filters>}[<step>]))
```
Cost over time: range query with step = window (suggested step: `max(60s, range/100)`).

### Token breakdown

```promql
sum by (type) (increase(claude_code_token_usage_tokens_total{<filters>}[<range>]))
```
Input / output / cacheRead / cacheCreation. "Input tokens as billed" = `input + cacheRead + cacheCreation`.

```promql
sum by (model) (increase(claude_code_token_usage_tokens_total{type="output",<filters>}[<range>]))
```
Per-model tokens of one type (change `type`, or drop it for all tokens).

```promql
sum(increase(claude_code_token_usage_tokens_total{<filters>}[<step>]))
```
Tokens over time (range query).

Cache hit rate (AI Center formula, %):
```promql
sum(increase(claude_code_token_usage_tokens_total{type="cacheRead",<filters>}[<range>]))
/ sum(increase(claude_code_token_usage_tokens_total{type=~"input|cacheRead|cacheCreation",<filters>}[<range>])) * 100
```

### Activity distribution

There is no work-type / task-category dimension for Claude Code (that exists only for Cursor). Use sessions over time, tokens by type, tools, and code impact instead.

```promql
count(count by (session_id) (increase(claude_code_token_usage_tokens_total{type="input",<filters>}[<step>])))
```
Sessions over time (range query).

### Top users

```promql
topk(10, sum by (user_email) (increase(claude_code_cost_usage_USD_total{<filters>}[<range>])))
```
Top spenders. Same shape for tokens (`claude_code_token_usage_tokens_total`), active time, lines, commits, PRs.

```promql
sum by (user_email) (increase(claude_code_session_count_total{<filters-without-model>}[<range>]))
```
Sessions per user. If a model filter is needed, use the model-aware variant:
```promql
count by (user_email) (count by (user_email, session_id) (increase(claude_code_cost_usage_USD_total{<filters>}[<range>])))
```

```promql
sum by (user_email, model) (increase(claude_code_cost_usage_USD_total{<filters>}[<range>]))
```
Models each user uses, with spend.

### Top repositories (needs `CORALOGIX_HOOK` + `NATIVE_OTLP`)

Repo is only reachable by joining `claude_code_session_repo_info` on `session_id`:

```promql
max by (session_id, repository_name) (max_over_time(claude_code_session_repo_info{<app/subsystem/session_id filters only>}[<range>]))
```
Session → repo map. Then join with per-session values:
```promql
sum by (session_id) (increase(claude_code_cost_usage_USD_total{<filters>}[<range>]))
```
Join the two results yourself, as AI Center does: a session's cost/tokens/lines/commits/PRs are **split evenly across its repos**; sessions without a repo row go to `unknown`. `repository_name` is a raw git remote URL (https and ssh spellings of the same repo should be merged).

Repos per user (server-side join):
```promql
group by (user_email, repository_name) (
  max by (session_id, repository_name) (max_over_time(claude_code_session_repo_info[<range>]))
  * on(session_id) group_left(user_email)
  max by (session_id, user_email) (increase(claude_code_cost_usage_USD_total{<filters>}[<range>])))
```
The org-wide repo map is the heaviest query; for one user, first get their `session_id`s and pass `session_id=~"id1|id2|…"` (≤100 per query).

### Models

```promql
count by (model) (count by (model, session_id) (increase(claude_code_cost_usage_USD_total{<filters>}[<range>])))
```
Sessions per model. Cost per model: see Cost breakdown. Effective $/1M tokens = cost by model ÷ tokens by model (all types).

### Sessions

```promql
topk(20, sum by (session_id) (increase(claude_code_cost_usage_USD_total{<filters>}[<range>])))
```
Most expensive sessions. Enrich those ids with (add `session_id=~"…"`):
```promql
sum by (user_email, session_id) (increase(claude_code_cost_usage_USD_total{<filters>}[<range>]))
count by (session_id, model) (increase(claude_code_cost_usage_USD_total{<filters>}[<range>]))
sum by (session_id) (increase(claude_code_token_usage_tokens_total{<filters>}[<range>]))
sum by (session_id) (increase(claude_code_active_time_total_s_total{<filters>}[<range>]))
sum by (session_id) (increase(claude_code_lines_of_code_count_total{<filters>}[<range>]))
```
(owner, models, tokens, active time, lines; commits/PRs analogous).

Session transcript (logs dataset; needs prompt capture, see Integration types):
```dataprime
source ai.sessions.claude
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
Assistant text = `text` blocks inside `content_blocks`. Prompts may be `<REDACTED>` if the customer disabled prompt logging.

Sessions of a user that have readable text:
```dataprime
source ai.sessions.claude
| filter (firstNonNull($d.logRecord.attributes['user.email'], $d.logRecord.attributes['user_email'], $d.attributes['user.email'], $d.attributes['user_email']) == '<user_email>') && (['claude_code.user_prompt', 'claude_code.api_response_body'].arrayContains($d.logRecord.body) || ['claude_code.user_prompt', 'claude_code.api_response_body'].arrayContains($d.body))
| create session_norm from firstNonNull($d.logRecord.attributes['session.id'], $d.attributes['session.id'], $d.attributes['session_id'])
| groupby $d.session_norm aggregate count() as events
```

### Tools and acceptance

```promql
topk(5, sum by (tool_name) (increase(claude_code_code_edit_tool_decision_total{<filters>}[<range>])))
```
Most-used edit tools (only edit-type tools are reported, not every tool call).

```promql
sum(increase(claude_code_code_edit_tool_decision_total{decision="accept",<filters>}[<range>]))
/ sum(increase(claude_code_code_edit_tool_decision_total{<filters>}[<range>])) * 100
```
Acceptance rate %. Add `sum by (decision)` / `by (tool_name, decision)` for the rejection split.

### Code impact

```promql
sum(increase(claude_code_lines_of_code_count_total{type="added",<filters>}[<range>]))
```
Lines added (`type="removed"` for removed). Commits / PRs: same shape with `claude_code_commit_count_total`, `claude_code_pull_request_count_total`; add `by (user_email)` or `by (session_id)` for rankings.

### Insights (AI Center thresholds)

Metric-based:
- **Cost concentration**: users whose cost ≥ 10× the per-user average (from cost by `user_email`); reports their count and share.
- **Unmanaged repo spend** (needs `CORALOGIX_HOOK`): cost on repos not in the customer's managed-repo settings > 10% of total (needs the managed-repo list from AI Center settings, which is not in the telemetry; without it, report per-repo cost only).
- **Default model FYI**: > 50% of cost on a `fable-5` model.
- **Cache inefficiency**: cache hit rate (formula above) < 90% with ≥ 100k input+cache tokens; also compares first vs second half of the window (`[<half-range>]` evaluated at mid-point and end).

Logs-dataset based (fields read via `firstNonNull(nested, flat)`; cast numbers with `:number`):
```dataprime
source ai.sessions.claude
| create effort from firstNonNull($d.logRecord.attributes['effort'], $d.attributes['effort'])
| create cost from firstNonNull($d.logRecord.attributes['cost_usd']:number, $d.attributes['cost_usd']:number)
| groupby effort aggregate sum(cost) as cost
```
- **Effort over-provisioned**: `high`+`xhigh`+`max` effort cost > 60% of total.

```dataprime
source ai.sessions.claude
| create sid from firstNonNull($d.logRecord.attributes['session.id'], $d.attributes['session.id'], $d.attributes['session_id'])
| create cost from firstNonNull($d.logRecord.attributes['cost_usd']:number, $d.attributes['cost_usd']:number)
| create up from if(firstNonNull($d.logRecord.body, $d.body) == 'claude_code.user_prompt' || firstNonNull($d.logRecord.attributes['event.name'], $d.attributes['event.name']) == 'user_prompt', 1, 0)
| groupby sid aggregate sum(cost) as cost, sum(up) as userPrompts
| orderby cost desc
```
- **Heavy sessions**: session cost ≥ 10× average session cost and ≥ $100.
- **Re-prompt churn**: share of sessions with many user prompts (long back-and-forth conversations).

## Caveats

- All `claude_code_*` metrics are cumulative counters split per session: always `increase()` / `sum by`, never raw values. Very short windows can show `increase()` extrapolation spikes — prefer wider steps.
- Cost is Claude Code's own client-side list-price estimate, never the customer's invoice; label it "estimated" in every answer. If the team also has `VENDOR_ANALYTICS_API`, billed cost comes from there (claude-products.md).
- Sessions, active time, lines, commits, PRs, tool decisions and repo info have **no `model` label** — model filters can't apply to them.
- `claude_code_session_repo_info` has no `user_email`; per-user repo answers need the session_id join. Repo cost is an even split across a session's repos, so it's an approximation.
- Unfiltered org-wide token queries can exceed the backend series budget (422). Narrow with a filter or split by `type` (one query per type, sum the results).
- In the logs dataset, records come in two shapes (`$d.logRecord.attributes[...]` vs `$d.attributes[...]`); always `firstNonNull` both or you undercount. `cost_usd`/`effort` exist only on API-request events.
- Empty metrics = no `NATIVE_OTLP` (check the connected integrations) or nothing in this window (use a window of at least 1h). Empty logs dataset with non-empty metrics = event logging not exported or the other dataset name is in use; don't treat as zero usage.
