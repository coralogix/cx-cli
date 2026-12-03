# Claude Products (Anthropic integration)

This file covers every Claude product the Anthropic org uses (Claude Code, Cowork, claude.ai surfaces), using data pulled from Anthropic's Analytics API (Admin and Compliance keys are only detected, not read for usage), merged with Claude Code OTel telemetry where the org also exports it.

**All Anthropic API data is PromQL metrics (`anthropic_*`). There are no DataPrime datasets and no spans for it.** The only DataPrime source for Claude products is the Claude Code OTel session-log dataset (see `claude-code.md`).

## Integration types

Check which integrations are connected first. Read both the `CLAUDE_CODE` and `CLAUDE_AI` entries (`CLAUDE_AI` = claude.ai chat). This file covers the Anthropic API key types; `NATIVE_OTLP` and `CORALOGIX_HOOK` (live Claude Code telemetry, repos, transcripts) are in claude-code.md.

| Integration type | Set up by | Data it provides | Cost fidelity | Notable gaps |
|---|---|---|---|---|
| `VENDOR_ANALYTICS_API` | Anthropic Analytics API key (Claude Enterprise plan), pulled daily. Detected by `anthropic_analytics_tokens{product=~"claude_code\|cowork"}` for `CLAUDE_CODE`, `{product="chat"}` for `CLAUDE_AI` | Every `anthropic_analytics_*` and `anthropic_org_*` metric below: org and per-user cost, tokens, requests, sessions/chats per product, seats and active users, skills/connectors, tool decisions, commits/lines/PRs. Covers every seated user | **Billed.** `amount_type="actual"` is the post-discount amount Anthropic bills (actual cost). `list` = list price, used only for discount savings (`list − actual`) | Daily and restated (cost ~24h, sessions/chats/skills ~48h). No per-session detail, repos, prompts, `effort`, or `cx_application_name`/`cx_subsystem_name` |
| `VENDOR_ADMIN_API` | Anthropic Admin API key | `anthropic_admin_api_key_usage`: org-wide API usage | None (no usage or cost is read from this key) | Proves an Anthropic integration exists, **not** that Claude Code is used. No users, products or cost breakdown |
| `VENDOR_COMPLIANCE_API` | Anthropic Compliance API key | `anthropic_compliance_org_users_total`: org user count | None | Org-wide: can't separate claude.ai from Claude Code, so one probe marks both `CLAUDE_CODE` and `CLAUDE_AI` (`CLAUDE_COMPLIANCE` is its governance view). No usage or cost |

### Answering by integration
- An integration that could not be verified: say the data may be missing, never report zero.
- **`VENDOR_ANALYTICS_API` present**: answer "how much did we spend" from `amount_type="actual"` and call it billed cost. Quote `list` only as list price or to compute savings. Per-session and per-repo $ still come from OTel and stay estimates.
- **Only `VENDOR_ADMIN_API` and/or `VENDOR_COMPLIANCE_API`**: an Anthropic org is connected but there is no usage or cost data from it. Say cost and usage need the Analytics API key (or Claude Code OTel for estimates); don't report $0.
- **API types without `NATIVE_OTLP`**: no session list, transcripts, prompts, effort, repos, app/subsystem split or sub-day freshness.
- **`NATIVE_OTLP` without `VENDOR_ANALYTICS_API`**: there is no billed cost; any $ is Claude Code's list-price estimate (claude-code.md). No chats, seats or adoption.
- **claude.ai chat questions**: need `CLAUDE_AI` with `VENDOR_ANALYTICS_API`. OTel has no chat data.

## Data sources

| Signal | Identifier | Holds | Query |
|---|---|---|---|
| Metrics (API, org level) | `anthropic_analytics_cost`, `anthropic_analytics_tokens`, `anthropic_org_cache_creation`, `anthropic_org_requests_total` | Cost (actual and list), tokens by type, cache-write tiers, requests. Split by `product` / `model` / `group` / `organization`. **No `user_email`.** | PromQL instant |
| Metrics (API, seats) | `anthropic_analytics_seats_assigned`, `anthropic_analytics_active_users`, `anthropic_analytics_adoption_rate`, `anthropic_analytics_pending_invites` | Org seat posture, DAU/WAU/MAU | PromQL instant |
| Metrics (API, per user) | `anthropic_analytics_user_*` (list below) | Per-user cost, tokens, requests, sessions, chats, tool decisions, skills/connectors, commits/lines/PRs | PromQL instant / range |
| Metrics (API, per entity) | `anthropic_analytics_skill_{users,invocations,sessions,cost}`, `anthropic_analytics_connector_{users,calls,sessions}` | Skill and connector adoption | PromQL instant |
| Presence probes | `anthropic_admin_api_key_usage` (`VENDOR_ADMIN_API`), `anthropic_compliance_org_users_total` (`VENDOR_COMPLIANCE_API`) | Only show that an Admin or Compliance key is connected | PromQL instant |
| OTel metrics (`NATIVE_OTLP`; repos need `CORALOGIX_HOOK`) | `claude_code_*` | Live Claude Code telemetry: sessions, repos, per-session data, `organization_id` | see `claude-code.md` |
| OTel logs (`NATIVE_OTLP`) | `source ai.sessions.claude` (legacy `ai_sessions_claude`) | Per-event Claude Code session log (`cost_usd`, `effort`, prompts) | DataPrime |

Prefer the connected-integrations list. Manual checks: `count(count_over_time(anthropic_analytics_cost[30d]))` (empty means no Analytics key). OTel check: `count(count_over_time(claude_code_session_count_total[30d]))`.

Per-user metrics:
- `anthropic_analytics_user_cost`, `_user_tokens`, `_user_requests`: carry `model`.
- `anthropic_analytics_user_sessions`, `_user_chat_activity`: carry `product` but **not** `model`. These are the only per-user metrics with a per-product split.
- `anthropic_analytics_user_tool_decisions`: labels `tool`, `decision` (`accepted` / `rejected`).
- `anthropic_analytics_user_skills_used`, `_user_distinct_skills_used`, `_user_connectors_used`, `_user_distinct_connectors_used`, `_user_office_distinct_connectors_used`: no `model`.
- `anthropic_analytics_user_commits`, `_user_lines_added`, `_user_lines_removed`, `_user_pull_requests`: carry neither `model` nor `group`.

## Key fields & dimensions

| Dimension | Label | Notes |
|---|---|---|
| User | `user_email` | Only on `_user_*` metrics. `user_name` is sometimes present on `_user_cost`. |
| Anthropic org | `organization` | Values look like `org_01…`. One email can have one row per org, so key users on `(user_email, organization)`. |
| Product | `product` | `claude_code` and `cowork` are agent surfaces. Other values are claude.ai surfaces (e.g. `claude_in_chrome`). `all` is a rollup: exclude it when summing per product. |
| Model | `model` | Plain family names (e.g. `claude-opus-5`). OTel models carry suffixes (`[1m]`, `-YYYYMMDD`). Strip them before joining the two. |
| Group | `group` | Often unpopulated. If so, group breakdowns come back empty. |
| API key group | `source` | Values `analytics` / `admin` / `compliance`. |
| Cost basis | `amount_type` | `actual` (post-discount, billed) or `list`. Skill cost uses `list` / `overage`. |
| Token type | `token_type` | `uncached_input_tokens`, `cache_read_input_tokens`, `cache_creation_input_tokens`, `output_tokens`. Every series of `anthropic_org_cache_creation` is a cache-write tier. |
| Active-user window | `window` | `daily` / `weekly` / `monthly`. A series with no `product` label is the all-products total. |
| Skill / connector | `skill_name` / `connector_name` | Raw slugs. Some connectors are bare UUIDs. |
| Connector call kind | `call_type` | `read` / `write` / `unclassified`. |
| Day | `date` | One series per day per entity. |

There is **no work-type / task-category dimension** in this data. For "distribution of work", use the product split (agent sessions vs claude.ai chats, below) or the OTel `effort` split (`claude-code.md`).

## Query pattern (applies to every `anthropic_*` metric)

These metrics are **restated daily gauges**. They are not counters. Always collapse them with `max_over_time`, then `sum`. Never use `increase`/`rate`, because that multiplies values by the sample count. Use window `W` = the selected range with a **minimum of `1d`** (a shorter window lands between samples). Run it as an instant query at the window end. For trends, use a range query with **`step=1d`** and `[1d]` inside the selector. Put a label in a matcher only if the metric carries it, because a missing label returns an empty vector.

```promql
sum by (<labels>) (max_over_time(<metric>{<matchers>}[W]))
```

## Query recipes

Every recipe needs `VENDOR_ANALYTICS_API` unless its heading says otherwise.

### Total cost, savings, cost by product or model
```promql
sum by (amount_type) (max_over_time(anthropic_analytics_cost[W]))
```
Actual cost = the `actual` row. Discount savings = `list − actual`.
```promql
sort_desc(sum by (product) (max_over_time(anthropic_analytics_cost{amount_type="actual"}[W])))
```
Swap `product` for `model` to rank models. Keep the `amount_type="actual"` matcher: every cost row exists once as `actual` and once as `list`, so dropping it adds billed and list prices together. Tokens and requests come from `sum(max_over_time(anthropic_analytics_tokens[W]))` and `anthropic_org_requests_total`. For period-over-period change, compare against the same query evaluated at the end of the previous equal window.

### Cost breakdown: by model / group
```promql
sum by (model, amount_type) (max_over_time(anthropic_analytics_cost[W]))
sum by (model, token_type) (max_over_time(anthropic_analytics_tokens[W]))
sum by (model) (max_over_time(anthropic_org_cache_creation[W]))
sum by (model) (max_over_time(anthropic_org_requests_total[W]))
```
Swap `model` for `group` to break down by group. Input tokens = uncached + cache read + cache creation + the `anthropic_org_cache_creation` series, so input tokens line up with list cost. Share % = actual cost per row ÷ total actual cost. Total cost is API actual cost only. Claude Code OTel cost for a model the API does not report (`sum by (model) (increase(claude_code_cost_usage_USD_total[W]))`) is a list-price estimate: report it on its own line, never add it to the actual total.

### Cost breakdown: by product (actual only)
```promql
sum by (product) (max_over_time(anthropic_analytics_cost{amount_type="actual"}[1d]))
```
Run it as a range query with step `1d`, or as an instant query over `[W]` for totals. There is no list-basis per-product view. To compare products, join with MAU per product (seats query below) and chats. Without API data, only Claude Code is visible, from OTel (list-price cost, users, sessions; see `claude-code.md`).

### Tokens breakdown
```promql
sum by (token_type) (max_over_time(anthropic_analytics_tokens[1d]))
sum by (token_type) (max_over_time(anthropic_org_cache_creation[1d]))
```
Run as a range query with step `1d`. Map types to buckets: `uncached_input_tokens`→input, `cache_read_input_tokens`→cache read, `cache_creation_input_tokens` plus all of `anthropic_org_cache_creation`→cache write, `output_tokens`→output. Ignore unknown types. **Choose-one rule:** if Claude Code OTel reports any tokens for the window, report OTel tokens *only* (`claude_code_token_usage_tokens_total`, see `claude-code.md`) and use the API only as a fallback. Do not add the two together.

Per user: `sum by (model) (max_over_time(anthropic_analytics_user_tokens{user_email="<email>"}[W]))`.

### Activity distribution (product / work surface)
```promql
sum by (product) (max_over_time(anthropic_analytics_user_sessions[1d]))
sum by (product) (max_over_time(anthropic_analytics_user_chat_activity[1d]))
```
Run as range queries with step `1d`. Sessions cover agent surfaces (`claude_code`, `cowork`). Chats cover claude.ai products, where `claude_code`/`cowork` are excluded. Chat volume exists only in the API. OTel has none. **Sessions union:** API sessions with `product="claude_code"` + OTel sessions from users the API doesn't know (`count(count by (session_id) (increase(claude_code_token_usage_tokens_total{type="input",user_email!~"<api emails>"}[1d])))`, summed per day).

### Top users
```promql
sum by (user_email, organization, amount_type, group, user_name) (max_over_time(anthropic_analytics_user_cost[W]))
sum by (user_email, organization) (max_over_time(anthropic_analytics_user_tokens[W]))
sum by (user_email, organization) (max_over_time(anthropic_analytics_user_requests[W]))
sum by (user_email, organization) (max_over_time(anthropic_analytics_user_sessions{product="claude_code"}[W]))
sum by (user_email, organization, decision) (max_over_time(anthropic_analytics_user_tool_decisions[W]))
sum by (user_email, organization) (max_over_time(anthropic_analytics_user_commits[W]))
```
Use the same shape for `_lines_added`, `_lines_removed`, `_pull_requests`, `_skills_used`, `_distinct_skills_used`, `_connectors_used`, `_distinct_connectors_used`, and `_office_distinct_connectors_used`. Rank by actual cost. Keep `organization` in the grouping, because summing over it merges separate accounts that share an email. Users found only in OTel are added from `claude_code_*` with `user_email!~"<api emails>"`. They get a list cost from `claude_code_cost_usage_USD_total` but no actual (billed) cost. API code-impact numbers cover every seated user and take precedence. OTel numbers are used only where the API reports 0.

Per-user product split: `sum by (product, amount_type) (max_over_time(anthropic_analytics_user_cost{user_email="<email>"}[W]))`. Use the same query for `_user_tokens`, `_user_requests`, `_user_sessions`, and `_user_chat_activity` (drop `model` from the sessions/chats matchers).

### Top repositories (needs `CORALOGIX_HOOK` + `NATIVE_OTLP`)
The Anthropic API has no repository data. Repos come entirely from `claude_code_session_repo_info` joined to Claude Code OTel. Use the repo recipes in `claude-code.md`.

### Sessions (list needs `NATIVE_OTLP`)
The API gives only session **counts** (per user / product / day). It has no per-session data. Per-session cost, including the most expensive sessions, comes from Claude Code OTel (Sessions in `claude-code.md`) and is a list-price estimate, never billed cost.

### Skills & connectors
```promql
sum by (skill_name) (max_over_time(anthropic_analytics_skill_invocations[W]))
```
Use the same shape for `anthropic_analytics_skill_users` and `anthropic_analytics_skill_sessions`, and for `anthropic_analytics_skill_cost{amount_type="list"}` (cost) and `anthropic_analytics_skill_cost{amount_type="overage"}` (overage spend). Read each basis separately.
```promql
sum by (connector_name) (max_over_time(anthropic_analytics_connector_calls{call_type="read"}[W]))
```
Use the same shape for `call_type="write"`, `anthropic_analytics_connector_users`, and `anthropic_analytics_connector_sessions`. Build one row per name that appears in any of these metrics. Never put `user_email` or `model` in these matchers. To chart one entity daily, add `skill_name="<x>"` / `connector_name="<x>"` and run as a range query with step `1d`.

### Seats & adoption
```promql
sum(max by (organization) (max_over_time(anthropic_analytics_seats_assigned[W])))
sum(max by (organization) (max_over_time(anthropic_analytics_pending_invites[W])))
sum by (product, window) (max by (organization, product, window) (max_over_time(anthropic_analytics_active_users[W])))
max(max_over_time(anthropic_analytics_adoption_rate[W]))
```
Take the peak per org, then sum across orgs. Summing over `date` would multiply by the day count. Do not filter seats by `product`/`model`/`user_email`. Seats in use ≈ monthly active users with no `product` label (all products). Don't sum per-product active users, because the same users show up in several products. Seat utilization = MAU (all products) ÷ seats assigned. Stickiness = WAU ÷ MAU (all products).

Last active day per user: run a range query with step `1d` on `sum by (user_email) (max_over_time(anthropic_analytics_user_requests[1d]))`; the last active day is the latest day with a value above 0. Seat holders with no activity at all don't appear.

Tool rejection rate = rejected ÷ (accepted + rejected), from `sum by (tool, decision) (max_over_time(anthropic_analytics_user_tool_decisions[W]))`.

## Caveats

- **Freshness**: API data is pulled and restated **once a day** (UTC days). Today is partial, and recent days may still be restated. Sub-day questions need OTel. For live numbers, prefer `claude_code_*`.
- **Units**: cost in USD. `actual` = billed after discount; `list` = list price. Mixing the two double-counts, so pin `amount_type` or group by it. Total cost is API actual cost only.
- **Union, not sum**: When adding OTel to API numbers, exclude API users from the OTel side with `user_email!~"a|b|…"` (about 200 emails is the practical regex limit; users past it are double-counted). Tokens are choose-one, not a union. OTel has a single org-wide figure per user, so never stamp it on each of a multi-org user's API rows.
- **Filter compatibility**: `organization`/`product`/`group`/`source`/`user_email` exist only on the API side. When a question is scoped by one of these, answer from the API only. `cx_application_name`/`cx_subsystem_name` exist only in OTel, so scope those answers to OTel only. `model` works on both sides once normalized.
- **Empty results**: an empty `anthropic_analytics_cost` over 30d means no Analytics key (report it as not connected, not as $0; an Admin or Compliance key may still exist). An empty `group` breakdown usually means the label isn't populated. A missing label in a matcher also returns empty, so check which metric carries which label.
- Per-product cost exists only on the actual basis. Sessions per user exist only for `claude_code`/`cowork`. Chats exist only for claude.ai products.
