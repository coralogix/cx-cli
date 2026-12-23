# Claude Code

This file covers Claude Code's own telemetry. Almost everything (cost, tokens, sessions, users, models, tools, code impact, repos) comes from **PromQL metrics**. Per-request cost and tokens, reasoning effort and prompt/response text live in its **OTel logs dataset**, the source of per-session cost. [roi.md](roi.md) joins the same logs and spans to tickets and PRs.

## Integration types

Check which integrations are connected first and read the `CLAUDE_CODE` entry. This file covers the two telemetry types; the Anthropic API key types (`VENDOR_ANALYTICS_API`, `VENDOR_ADMIN_API`, `VENDOR_COMPLIANCE_API`) are in claude-products.md.

| Integration type | Set up by | Data it provides | Cost fidelity | Notable gaps |
|---|---|---|---|---|
| `NATIVE_OTLP` | Claude Code's own OTel exporter (`CLAUDE_CODE_ENABLE_TELEMETRY=1` + OTLP env, usually distributed via Claude Code managed settings or MDM). Detected by `claude_code_cost_usage_USD_total` | All `claude_code_*` metrics below (cost, tokens, sessions, active time, lines/commits/PRs, edit-tool decisions, per `user_email`/`session_id`/`model`), plus OTel log events in the logs dataset (`cost_usd`, tokens, `effort`, events). Prompt and response text only if prompt capture was enabled (`OTEL_LOG_USER_PROMPTS`, `OTEL_LOG_RAW_API_BODIES`) | **List-price estimate.** Claude Code computes it client-side as tokens × the model's public price; report it as a list-price estimate: actual cost is not provided via OTel, and the estimate excludes seat and plan-specific pricing. For subscription seats (Pro/Max/Team/Enterprise) it is not what the org pays | Covers the machines the configuration reached. No seats, adoption, claude.ai chats or billed cost. No repos (needs the hook) |
| `CORALOGIX_HOOK` | Coralogix repository-tracking `PostToolUse` hook (`claude.py`) on the developer machine. Detected by `claude_code_session_repo_info` | `session_id` → repository, in the metric `claude_code_session_repo_info` (`repository_name`) and, in newer versions, in spans (`$l.serviceName == 'claude-code-hook'`; Repositories below) | None (no tokens or cost of its own) | `user_email` is not always set. Useful only joined to `NATIVE_OTLP` metrics on `session_id`. Managed vs. unmanaged repo classification also needs the customer's GitHub App connection |

Whether the hook is installed and reporting: any `claude_code_session_repo_info` series or `claude-code-hook` span in the window means yes; run the checks and answer, never ask first.

**Managed repositories** (repos "our company manages") are the organization prefixes and repository list in the team's repository settings. That setting cannot be read: say so, give the per-repo figures without a managed split, and never guess it from repo or organization names.

### Answering by integration
- An integration that could not be verified: say the data may be missing, never report zero.
- **Only `NATIVE_OTLP`**: every $ figure is an estimate at list price. Say so explicitly ("estimated list-price cost reported by Claude Code, not your bill"). Billed cost needs the Anthropic Analytics API, which is available on the Claude Enterprise plan (claude-products.md). Activity numbers cover the machines the telemetry configuration reached (usually org-wide via managed settings or MDM), which may not be every licensed seat.
- **`NATIVE_OTLP` and `VENDOR_ANALYTICS_API` both connected**: org, per-product, per-user, per-model and per-day cost, tokens, sessions, users, tool decisions and code impact follow claude-products.md (Combining the API with Claude Code OTel), which decides per figure whether to add the two sides, fill one from the other, or read one side only; read it before answering.
- **No `CORALOGIX_HOOK`**: per-repo data comes only from sessions whose own telemetry names the repo (Repositories below); sessions without it have no repo, and repo attribution for them needs the Coralogix repository-tracking hook. Don't guess repos from app/subsystem names.
- **`CORALOGIX_HOOK` without `NATIVE_OTLP`**: you can list repos and session ids, but there is no cost, tokens or user to attach to them.
- **No `NATIVE_OTLP`** (API types only): no sessions detail, transcripts, prompts, effort, repos or live data. Use claude-products.md.
- **Empty logs dataset with `NATIVE_OTLP` present**: log export may be off, or the range is older than the current dataset (see Data sources). Per-session cost falls back to the cost metric and prompt text can't be shown; metrics are still valid. A logs dataset that cannot be read at all (source does not exist or not allowed) takes the same fallbacks: per-session cost follows Session cost below (reprice, else the cost metric), labeled a list-price estimate because the per-request logs are not readable; values only the logs or spans hold (prompt text, one session's whole-session tokens and steps) are not available. The dataset is restricted by default, so with the metrics present the likely cause is access: say so (datasets.md, No access, or really 0).

## Data sources

| Signal | Identifier | Holds | Query |
|---|---|---|---|
| Metrics (`NATIVE_OTLP`) | `claude_code_*` (OTel counters, per session) | Cost, tokens, sessions, active time, lines/commits/PRs, edit-tool decisions | PromQL |
| Metric (info, `CORALOGIX_HOOK`) | `claude_code_session_repo_info` | session to `repository_name` mapping (bare `org/repo`) | PromQL |
| Logs dataset (`NATIVE_OTLP` log export) | `source default/ai.raw.anthropic.claude_code.logs` | Per-event session log: one `api_request` per model call (`cost_usd`, tokens, `effort`), user prompts, API response bodies, tool events | DataPrime |

The dataset does not always reach back to the start of the window. For a figure from these logs, read the window's first event (`aggregate min($m.timestamp)`); when `claude_code_cost_usage_USD_total` has data on earlier days of the window, say that the figure is complete only from the day after that first event, and never present it as the whole window. When it fails with "source does not exist", try `ai_sessions_claude` (some accounts still send there). When neither exists, keep going on the metrics: per-session cost falls back to `claude_code_cost_usage_USD_total` (Session cost below); say the logs dataset is missing or the user has no access to it (datasets.md).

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
- repo: `vcs_repository_url_full` on Claude Code's own metrics (newer clients) and `repository_name` on `claude_code_session_repo_info` (Repositories below)
- Coralogix routing: `cx_application_name`, `cx_subsystem_name`
- Claude org/login: `organization_id`
- tool: `tool_name`, decision: `decision`; token/line kind: `type`

## How to read

- Counters: always `sum(sum_over_time(<metric>{<filters>}[<range>]))` with `<range>` = the whole window, run as an instant query at the window end. The `claude_code_*` metrics are delta samples, so `increase()` reads low: never use it on them. For a trend, a range query with `[<step>]` = the step (suggested step: `max(60s, range/100)`). Never read raw values.
- Group with `sum by (<label>)`. Distinct counts are `count(count by (<label>) (sum_over_time(...)))`.
- Model filter: use this tolerant regex, `model=~"(claude-opus-4-8)(-\\d{8})?(\\[[^\\]]*\\])?"`. Never put `model` on a metric that lacks it (the series vanish).
- Unfiltered org-wide token queries can exceed the backend series budget (422). Narrow with a filter or split by `type` (one query per type, sum the results). Sum the full per-type results per user or session first, then rank: a `topk` on each type before the sum drops parts of the totals.

## Definitions

- **Cost**: the sum of `cost_usd` over every `api_request` row of the logs dataset (never deduped by `request_id`): Claude Code's own list-price estimate. The counter `claude_code_cost_usage_USD_total` holds the same estimate but undercounts: use it for the per-repo splits and Effective $/1M tokens below, or when the logs cannot be read (say the figure is too low). Label it "estimated" in every answer. If the team also has `VENDOR_ANALYTICS_API`, billed cost comes from there (claude-products.md).
- **Session**: one `session_id`. Distinct sessions = distinct `session_id` on the token metric with `type="input"` (every session bills input; the matcher only cuts series). `claude_code_session_count_total` counts session starts and has no `model`; for sessions scoped to a model, count distinct `session_id` on the cost metric with the model filter. Sessions per model the same way, by `(model, session_id)`.
- **Session cost**. Each session's cost, in this order: (1) its log cost; (2) else its tokens repriced at the API list rate (below); (3) only when that reprice is 0, its `claude_code_cost_usage_USD_total`. Log cost = the sum of `cost_usd` over the session's `api_request` rows from 60 days before the window start to now, not clipped to the window. A session with no log rows (or all of them, when the logs cannot be read) is repriced, and labeled a list-price estimate for that reason: its window tokens per model (`sum by (session_id, model) (sum_over_time(claude_code_token_usage_tokens_total[<window>]))`, all four types) times that model's rate, where rate = API list cost ÷ API tokens per `model` over the 7 days ending now (`anthropic_analytics_cost{amount_type="list"}` ÷ `anthropic_analytics_tokens` + `anthropic_org_cache_creation`, window totals read as claude-products.md says; compare model names without a `[1m]` suffix or `-YYYYMMDD` date; a model with no rate takes the all-model rate, total list cost ÷ total tokens). Use `claude_code_cost_usage_USD_total` only when the reprice is 0 or there is no Analytics key; the sources can differ widely.
- **Ranking sessions by cost** (most expensive, a user's top sessions, any list):
  1. One query, with the question's window as its time range, returns the ranking itself. It takes the 120 sessions that cost most inside the window and prices each over the whole session. A session that spent little in the window is left out on purpose, whatever it cost before. Its rows, in its order, are the answer (also "the top 100" and "the 100th").
  ```dataprime
  source default/ai.raw.anthropic.claude_code.logs between @'<window start>' - 60d and now()
  | filter firstNonNull($d.logRecord.body, $d.body) == 'claude_code.api_request'
  | create a from firstNonNull($d.logRecord.attributes, $d.attributes)
  | choose firstNonNull(a['session.id'], a['session_id']):string as session_id, toLowerCase(firstNonNull(a['user.email'], a['user_email']):string) as user, a['cost_usd']:number as cost_usd
  | groupby session_id aggregate any_value(user) as user, sum(cost_usd) as cost
  | join left (
      source default/ai.raw.anthropic.claude_code.logs
      | filter firstNonNull($d.logRecord.body, $d.body) == 'claude_code.api_request'
      | create a from firstNonNull($d.logRecord.attributes, $d.attributes)
      | choose firstNonNull(a['session.id'], a['session_id']):string as session_id, a['cost_usd']:number as cost_usd
      | groupby session_id aggregate sum(cost_usd) as window_cost
      | orderby window_cost desc
      | limit 120
    ) using session_id into top
  | filter top.window_cost != null
  | join left (
      source system/ai.coding_agents_roi_lifecycle between now() - 60d and now() | union (| source system/__internal__.ai.coding_agents_roi_lifecycle between now() - 60d and now() |)
      | filter entity == 'session_branch_link'
      | groupby session_id, repo_name aggregate count() as links
      | groupby session_id aggregate collect(repo_name) as repos
    ) using session_id into link
  | orderby cost desc
  | limit 100
  | choose session_id, user, cost, link.repos as repos
  ```
  Keep the `choose` before the `groupby`: whole rows can pass the query's size limit and lose cost silently. The link read is roi.md's `<ROI_ROWS>`: when it fails, retry it as roi.md rule 2 says. One user: filter on them in both log reads. A filter the logs do not have (a repository), or logs that cannot be read: take the ids from `topk(100, sum by (session_id) (sum_over_time(claude_code_cost_usage_USD_total{<filter>}[<window>])))` at the window end, and price them as Session cost says (in this query, `session_id.in(<ids>)` replaces the `top` join and its filter). Tokens next to this list: Session tokens in a list (below), never the log rows' tokens.
  2. Repos: a session with a row in the Repositories map below, read over the window only, takes those; every other session takes `repos` of this query. Never widen the map's range. Neither: say none.
- **Session start** in a window: its first activity inside the window, never earlier. On the metric, a range query from the window start at step `5m`, `sum by (session_id) (last_over_time(claude_code_cost_usage_USD_total{session_id=~"<ids>"}[5m]))` (not `increase`): the start is the time of the session's first returned point as is, never earlier (a session already running starts at the window start). It is accurate to 5 minutes: the first use is in the 5 minutes before that point. On the logs, the earliest `api_request` time minus its `duration_ms` (a record's time is the end of the call).
- **One session's tokens** (one session named by its id, never a list: how many tokens session X used, even when the question names a window to place the session): the whole-session total, only from the logs or spans: the sum of `input_tokens + output_tokens + cache_read_tokens + cache_creation_tokens` over its `api_request` rows from 60 days before the window start to now; with no such rows, the same four token tags summed over its `claude_code.llm_request` spans. Query those first. With neither (or neither dataset readable), the total is not available: say so, and never give `sum_over_time(claude_code_token_usage_tokens_total{session_id=...}[<window>])` as the session's tokens, not even as an option.
- **Session tokens in a list or ranking of sessions** (several sessions side by side): `sum by (session_id) (sum_over_time(claude_code_token_usage_tokens_total[<window>]))` over all four types, inside the window, although the list's cost is whole-session.
- **One session's steps** (spans in `default/ai.raw.anthropic.claude_code.spans`, `tags['session.id']`; query them first over the whole session, and use log events only when that returns no span): prompts (turns) = `claude_code.interaction` spans; a turn holds every step that starts from its span's start until the next turn's start (steps sorted by start; a step that starts in the same millisecond as a prompt belongs to that prompt's turn), its duration runs to the later of its span's end and its last step's end, and its cost is the sum of its `claude_code.llm_request` costs (the `cost_usd` of the `api_request` log row with the same `request_id`), never a grouping by `prompt.id`; model requests = `claude_code.llm_request` spans plus `api_request` log rows whose `request_id` has no span; tool calls = `claude_code.tool` spans, and MCP calls are those whose `tool_name` starts with `mcp__`, reported apart from the other tool calls: the tool calls figure you lead with leaves them out. A tool call failed when its `claude_code.tool.execution` child span has `success` = `false`, or when the user rejected it (a `claude_code.tool.blocked_on_user` span, or a `tool_decision` log event, with `decision` = `reject`); never read failures from the `claude_code.tool` span itself. A session with no spans uses its log events (`user_prompt`, `api_request`, `api_error`, `tool_result`).
- **One session's pull requests**: every PR on the branches of its `session_branch_link` rows (roi.md), whenever it was opened or merged; the window only picks the session, it does not clip its PRs or their cost (cost per PR: One session's links in roi.md).
- **One session's repositories** (one session's own detail; a list of sessions uses step 2 above): the repos of its `session_branch_link` rows (roi.md) plus `vcs.owner.name` / `vcs.repository.name` on its spans and logs, merged as `org/repo`; `claude_code_session_repo_info` can miss them.
- **Active user**: a distinct `user_email` with input tokens in the window.
- **Tokens**: `input` is uncached input only. Input tokens as billed = `input + cacheRead + cacheCreation`. All tokens = all four types.
- **Cache hit rate**: `cacheRead` ÷ (`input` + `cacheRead` + `cacheCreation`); cache creation counts in the denominator.
- **Effective $/1M tokens** for a model: its cost ÷ its tokens (all types) × 1,000,000, both from the same source (both counters, or both from the logs).
- **Tool decisions and acceptance rate**: with `VENDOR_ANALYTICS_API` connected, a Claude-only answer takes accepted and rejected decisions (org, per user, per tool) only from the API's `anthropic_analytics_user_tool_decisions` (claude-products.md); never add `claude_code_code_edit_tool_decision_total` there. An acceptance figure across agents adds that counter for users the API does not report (cross-agent.md, Combining agents). When the API reports no decisions in the window (no Analytics key included), a Claude-only answer uses that counter for every user instead: `decision="accept"` ÷ all decisions, edit-type tools only.
- **Code impact**: lines (`type="added"` / `"removed"`), commits and PRs from their counters; they are lines accepted into the working copy, not committed lines.
- **Work type**: there is no work-type or task-category dimension. Use sessions over time, tokens by type, tools, code impact and the `effort` split instead.

## Repositories (needs `NATIVE_OTLP`; `CORALOGIX_HOOK` fills older clients)

A session's repo can be in four places. Per session, use the first that names one: `claude_code.interaction` spans, Claude Code's own `vcs_repository_url_full` label on its metrics, the hook's `claude_code_session_repo_info`, the hook's spans. Always read the spans too: they can be the only place for most sessions. This query reads the two metric places; join its map to the other metrics on `session_id`. Read them with `max_over_time` (info values, not counters) under `group by`, so every map row is 1 (never multiply a map value into per-session values):

```promql
group by (session_id, repository_name) (label_replace(max_over_time(claude_code_cost_usage_USD_total{vcs_repository_url_full!=""}[<range>]), "repository_name", "$1", "vcs_repository_url_full", "(?:.*[:/])?([^/:]+/[^/]+?)(?:\\.git)?/?"))
or on(session_id)
group by (session_id, repository_name) (max_over_time(claude_code_session_repo_info{<app/subsystem/session_id filters only>}[<range>]))
```

This query reads the two span places (`native` rows win over the metric map, `hook` rows only fill sessions it does not name):

```dataprime
source default/ai.raw.anthropic.claude_code.spans | union (source spans)
| filter $l.operationName == 'claude_code.interaction' || $l.serviceName == 'claude-code-hook'
| create session_id from firstNonNull($d.tags['session.id'], $d.tags['session_id']):string
| create repo_url from firstNonNull($d.tags['vcs.repository.url.full'], $d.tags['vcs_repository_url_full']):string
| filter session_id != null && repo_url != null
| create origin from if($l.operationName == 'claude_code.interaction', 'native', 'hook')
| groupby session_id, repo_url, origin aggregate count() as spans
```

Cut `repo_url` to `org/repo` as above and merge in code. When a source cannot be read, follow datasets.md, and say that sessions may be missing from the repo figures. A repo's sessions are its mapped sessions with cost or token telemetry in the window; a mapped session without telemetry is not counted.

- Per-repo values: join the map with per-session values (`sum by (session_id) (sum_over_time(<metric>[<range>]))`; never take a user's models from these per-session rows, see the next bullet) yourself, with one `<range>`, the question's window, for both the map and the values (never a longer range for the map: it adds repos and splits sessions further). A session's cost, tokens, lines, commits or PRs are **split evenly across its repos**. Per-repo cost is therefore an approximation. Sessions with no repo row are outside the split. The hook's `repository_name="unknown"` row is usage without a repo: keep it in rankings as a row of its own (it takes a place in a top N; never move it to a note). A repo's share = its value ÷ the sum over all repo rows (the `unknown` row included), not ÷ the org total.
- A user's row for one repo: cost, tokens and sessions from that repo's split; the user's models are every model they used in the window, not only on that repo: `sum by (user_email, model) (sum_over_time(claude_code_cost_usage_USD_total[<window>]))`, with no repo or `session_id` filter.
- Users per repo, joined server-side (only for sessions the metric map names; with span rows, join `session_id` to `user_email` in code instead):
  ```promql
  group by (user_email, repository_name) (
    (<the repo map above>)
    * on(session_id) group_left(user_email)
    max by (session_id, user_email) (sum_over_time(claude_code_cost_usage_USD_total{<filters>}[<range>])))
  ```
- Repo name forms: the hook stores `repository_name` bare, as `org/repo` (sometimes only `repo`), never a URL; `vcs_repository_url_full` and the span tag hold a git URL (https or ssh). The map above cuts the URL to `org/repo`, so both sources share one name. To keep one repo, put the same matcher on both sides of the map, `repository_name` on the hook side and `vcs_repository_url_full` on the native side: `=~"(.*[:/])?<repo>(\\.git)?/?"` (or `<org>/<repo>` in place of `<repo>`), with the prefix and the `.git` suffix optional, so the bare and the URL forms both match; a required URL prefix drops every hook session.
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
