# Claude Products (Anthropic integration)

This file covers every Claude product the Anthropic org uses (Claude Code, Cowork, claude.ai surfaces), using data pulled from Anthropic's Analytics API (Admin and Compliance keys are only detected, not read for usage), merged with Claude Code OTel telemetry where the org also exports it.

**Every figure from the Anthropic APIs is read from PromQL metrics (`anthropic_*`), never from raw records or spans.** The records behind them (API keys, activity events, users, projects, chats) are in the `default/ai.raw.anthropic.*_logs` datasets, restricted by default: use them only for a question about the records themselves (datasets.md). The one DataPrime source of figures here is the Claude Code OTel session-log dataset (see `claude-code.md`).

## Integration types

Check which integrations are connected first. Read both the `CLAUDE_CODE` and `CLAUDE_AI` entries (`CLAUDE_AI` = claude.ai chat). This file covers the Anthropic API key types; `NATIVE_OTLP` and `CORALOGIX_HOOK` (live Claude Code telemetry, repos, transcripts) are in claude-code.md.

| Integration type | Set up by | Data it provides | Cost fidelity | Notable gaps |
|---|---|---|---|---|
| `VENDOR_ANALYTICS_API` | Anthropic Analytics API key (Claude Enterprise plan), pulled daily. Detected by `anthropic_analytics_tokens{product=~"claude_code\|cowork"}` for `CLAUDE_CODE`, `{product="chat"}` for `CLAUDE_AI` | Every `anthropic_analytics_*` and `anthropic_org_*` metric below: org and per-user cost, tokens, requests, sessions/chats per product, seats and active users, skills/connectors, tool decisions, commits/lines/PRs. Covers every seated user | **Billed.** `amount_type="actual"` is the post-discount amount Anthropic bills (actual cost). `list` = list price, used only for discount savings (`list − actual`) | Daily and restated (cost ~24h, sessions/chats/skills ~48h). No per-session detail, repos, prompts, `effort`, or `cx_application_name`/`cx_subsystem_name` |
| `VENDOR_ADMIN_API` | Anthropic Admin API key | `anthropic_admin_api_key_usage`: org-wide API usage | None (no usage or cost is read from this key) | Proves an Anthropic integration exists, **not** that Claude Code is used. No users, products or cost breakdown |
| `VENDOR_COMPLIANCE_API` | Anthropic Compliance API key | `anthropic_compliance_org_users_total`: org user count | None | Org-wide: can't separate claude.ai from Claude Code, so one probe marks both `CLAUDE_CODE` and `CLAUDE_AI` (`CLAUDE_COMPLIANCE` is its governance view). No usage or cost |

### Answering by integration
- An integration that could not be verified: say the data may be missing, never report zero.
- **`VENDOR_ANALYTICS_API` present**: answer "how much did we spend" in total from `amount_type="actual"` and call it billed cost; per product, use By product below. Quote `list` only as list price or to compute savings. Per-session and per-repo $ still come from OTel and stay estimates.
- **Only `VENDOR_ADMIN_API` and/or `VENDOR_COMPLIANCE_API`**: an Anthropic org is connected but there is no usage or cost data from it. Say cost and usage need the Analytics API key (or Claude Code OTel for estimates); don't report $0.
- **API types without `NATIVE_OTLP`**: no session list, transcripts, prompts, effort, repos, app/subsystem split or sub-day freshness.
- **`NATIVE_OTLP` without `VENDOR_ANALYTICS_API`**: there is no billed cost; any $ is Claude Code's list-price estimate (claude-code.md). No chats, seats or adoption.
- **claude.ai chat questions**: need `CLAUDE_AI` with `VENDOR_ANALYTICS_API`. OTel has no chat data.

## Data sources

| Signal | Identifier | Holds |
|---|---|---|
| Metrics (API, org level) | `anthropic_analytics_cost`, `anthropic_analytics_tokens`, `anthropic_org_cache_creation`, `anthropic_org_requests_total` | Cost (actual and list, USD), tokens by type, cache-write tiers, requests. Split by `product` / `model` / `group` / `organization`. **No `user_email`.** |
| Metrics (API, seats) | `anthropic_analytics_seats_assigned`, `anthropic_analytics_active_users`, `anthropic_analytics_adoption_rate`, `anthropic_analytics_pending_invites` | Org seat posture, DAU/WAU/MAU |
| Metrics (API, per user) | `anthropic_analytics_user_*` (list below) | Per-user cost, tokens, requests, sessions, chats, tool decisions, skills/connectors, commits/lines/PRs |
| Metrics (API, per entity) | `anthropic_analytics_skill_{users,invocations,sessions,cost}`, `anthropic_analytics_connector_{users,calls,sessions}` | Skill and connector adoption |
| Presence probes | `anthropic_admin_api_key_usage` (`VENDOR_ADMIN_API`), `anthropic_compliance_org_users_total` (`VENDOR_COMPLIANCE_API`) | Only show that an Admin or Compliance key is connected |
| OTel metrics (`NATIVE_OTLP`; repos need `CORALOGIX_HOOK`) | `claude_code_*` | Live Claude Code telemetry: sessions, repos, per-session data, `organization_id` (see `claude-code.md`) |
| OTel logs (`NATIVE_OTLP`) | `source default/ai.raw.anthropic.claude_code.logs` | Per-event Claude Code session log (`cost_usd`, `effort`, prompts) |

Prefer the connected-integrations list. Manual checks: `count(count_over_time(anthropic_analytics_cost[30d]))` (empty means no Analytics key). OTel check: `count(count_over_time(claude_code_session_count_total[30d]))`.

Per-user metrics:
- `anthropic_analytics_user_cost`, `_user_tokens`, `_user_requests`: carry `model` and `product`.
- `anthropic_analytics_user_sessions`, `_user_chat_activity`: carry `product` but **not** `model`.
- `anthropic_analytics_user_tool_decisions`: labels `tool`, `decision` (`accepted` / `rejected`).
- `anthropic_analytics_user_skills_used`, `_user_distinct_skills_used`, `_user_connectors_used`, `_user_distinct_connectors_used`, `_user_office_distinct_connectors_used`: no `model`. `_skills_used` and `_connectors_used` count uses (how many times); the `_distinct_` ones count different skills or connectors.
- `anthropic_analytics_user_commits`, `_user_lines_added`, `_user_lines_removed`, `_user_pull_requests`: carry neither `model` nor `group`.

## Key fields & dimensions

| Dimension | Label | Notes |
|---|---|---|
| User | `user_email` | Only on `_user_*` metrics. `user_name` is sometimes present on `_user_cost`. |
| Anthropic org | `organization` | One email can have one row per org, so key users on `(user_email, organization)`; summing over it merges separate accounts that share an email. |
| Product | `product` | `claude_code` and `cowork` are the agent surfaces; pin them only where a definition names them (sessions, active days). A Claude cost, token or user figure across agents or for ROI keeps every product; a Claude-only figure keeps every product unless the user names one. `code_review` and `cc_security_autopatch` are Claude Code features. Every other value is a claude.ai surface (e.g. `chat`, `chat_cowork_unified`, `claude_in_chrome`, `office_agent`), so a Claude.ai scope ("the Claude apps other than Claude Code and Cowork") is `product!~"claude_code|cowork|code_review|cc_security_autopatch|all"`, never a list of values. Cowork is only `product="cowork"`: `chat_cowork_unified` is a claude.ai surface despite its name and stays in a Claude.ai scope; never exclude it. The Claude Code scope (Claude Code and Cowork, also when the user asks for both together) is `product=~"claude_code|cowork|code_review|cc_security_autopatch"`: Claude Code's review and security features belong to it. `all` is a rollup: exclude it when summing per product. |
| Model | `model` | Plain family names (e.g. `claude-opus-5`). OTel models carry suffixes (`[1m]`, `-YYYYMMDD`). Strip them before joining the two. |
| Group | `group` | Often unpopulated. If so, group breakdowns come back empty. |
| API key group | `source` | Values `analytics` / `admin` / `compliance`. |
| Cost basis | `amount_type` | `actual` (post-discount, billed) or `list`. Skill cost uses `list` / `overage`. |
| Token type | `token_type` | `uncached_input_tokens`, `cache_read_input_tokens`, `cache_creation_input_tokens`, `output_tokens`. Per-user `anthropic_analytics_user_tokens` also has `total_tokens`, the sum of the four: read it alone or the four types, never both. Every series of `anthropic_org_cache_creation` is a cache-write tier. |
| Active-user window | `window` | `daily` / `weekly` / `monthly`. On the active-user metrics only, the all-products total is `product="all"` (older data: the series with no `product` label). On token, cost and other usage metrics a series with no `product` label is real usage: keep it in every all-products sum. |
| Skill / connector | `skill_name` / `connector_name` | Raw slugs. Some connectors are bare UUIDs. |
| Connector call kind | `call_type` | `read` / `write` / `unclassified`. |
| Day | `date` | One series per day per entity. |

There is **no work-type / task-category dimension** in this data. For "distribution of work", use the product split (agent sessions vs claude.ai chats) or the OTel `effort` split (`claude-code.md`).

## How to read (every `anthropic_*` metric)

These metrics are **restated daily gauges**, not counters. Always collapse them with `max_over_time`, then `sum`. Never use `increase`/`rate`, because that multiplies values by the sample count. Use window `W` = the selected range with a **minimum of `1d`** (a shorter window lands between samples). Run it as an instant query at the window end. Every `anthropic_analytics_*` and `anthropic_org_*` series carries a `date` label, so per-day values come from the same instant query with `sum by (date, <labels>)`, keeping only the window's dates: a day is its `date` label (the real spend date), never a point's timestamp. A window total is that one instant read, never a sum of range-query points (each point is already a trailing `W` read). In a range query the point at T holds the day ending at T, that is day T - 1d. The product's daily charts label each point with T, so their per-day numbers look one day later than the true day: say so when a user compares with those charts. Put a label in a matcher only if the metric carries it, because a missing label returns an empty vector. Keep every label inside `max_over_time`: never collapse series with an inner `max by (...)` before the `sum`, because series that differ on any label are separate values (only the org-level gauges below take a peak). For period-over-period change, evaluate the same query at the end of the previous equal window with the previous window's `date` values: either the earlier evaluation time or `offset`, never both.

```promql
sum by (<labels>) (max_over_time(<metric>{<matchers>}[W]))
```

Seat, invite and active-user gauges are org-level: take the peak per org, then sum across orgs. Summing over `date` would multiply by the day count:

```promql
sum by (product, window) (max by (organization, product, window) (max_over_time(anthropic_analytics_active_users[W])))
```

Do not filter seats by `product`/`model`/`user_email`.

Active users of each Claude product (how many active users each product had) read `window="monthly"` from this gauge, and when Claude Code OTel is connected the `claude_code` row is that gauge + every OTel user, the sum itself as the answer (By product, below): never the weekly or daily gauge, the gauge alone, or per-user request rows.

## Definitions

These are the API side. When Claude Code OTel is also connected (`NATIVE_OTLP`) and the scope includes Claude Code (Claude overall, Claude Code, or Claude Code and Cowork), Combining the API with Claude Code OTel (below) decides per figure whether the answer adds the OTel side, fills from it, or reads one side only; read it before answering any such figure (sessions, users, cost per session and tokens included).

- **Billed cost**: `anthropic_analytics_cost{amount_type="actual"}`. Every cost row exists once as `actual` and once as `list`: pin `amount_type` or group by it, or billed and list prices add up. Discount savings = `list − actual`. Per-product cost exists only on the actual basis.
- **Input tokens**: uncached + cache read + cache creation + every `anthropic_org_cache_creation` series, so input tokens line up with list cost. Token buckets: `uncached_input_tokens` → input, `cache_read_input_tokens` → cache read, `cache_creation_input_tokens` plus all of `anthropic_org_cache_creation` → cache write, `output_tokens` → output. Ignore unknown types.
- **Billed cost change** against the previous equal window: org `anthropic_analytics_cost{amount_type="actual"}` of the scope's products in both windows, the same query at each window's end. Without API cost, compare Claude Code request-log cost in both windows.
- **Requests**: `anthropic_org_requests_total` (org) and `anthropic_analytics_user_requests` (per user, all products); gauges, read like the rest. A user's request count is this API value; a user with no API row has none (Claude Code `api_request` log events are model calls, another unit).
- **Sessions and chats**: agent sessions = `anthropic_analytics_user_sessions` with `product` `claude_code` or `cowork` (the agent surfaces; the metric can hold other products too). Chats = `anthropic_analytics_user_chat_activity` for claude.ai products, with `claude_code` and `cowork` excluded. Chat volume exists only in the API; OTel has none. A chat is not a session in a Claude-only answer, except the `claude_code` row of a per-product breakdown (By product, below); a session total across agents counts chats in the Claude leg (the Combining agents table in cross-agent.md).
- **Seats in use** ≈ monthly active users for all products. Seat utilization = MAU (all products) ÷ seats assigned. Stickiness = WAU ÷ MAU (all products). Never sum per-product active users: the same users show up in several products. Adoption rate: `max` of `anthropic_analytics_adoption_rate` over the window.
- **People who used Claude.ai**: distinct `user_email` whose per-user rows in the Claude.ai scope have actual or list cost, tokens, requests or chats above 0 in the window.
- **Last active day** of a user: the latest `date` label (not a point's timestamp) returned by `sum by (date) (max_over_time(anthropic_analytics_user_requests{user_email="<email>",<the scope's product matcher>}[1d])) > 0` in a range query at step `1d` (the window equals the step; a bare selector is rejected above a 1-minute step), keeping only the window's dates (the first point can return the day before the window). For a user with no API row, when the scope includes Claude Code, it is the last day with `sum(sum_over_time(claude_code_session_count_total{user_email="<email>"}[1d])) > 0` (same range query; the point at T is day T - 1d). Seat holders with no activity on either side don't appear.
- **Tool decisions** (accepted, rejected, per user or per tool) and **tool rejection rate** = rejected ÷ (accepted + rejected) on `anthropic_analytics_user_tool_decisions`, of the scope's products. In a Claude-only answer this is the only source of tool decisions: no OTel side is added or filled (the OTel edit-tool rate only when the API has no decisions). An acceptance figure across agents adds the OTel fill (the Combining agents table in cross-agent.md).
- **Users and sessions of a skill or connector** over a window: `anthropic_analytics_skill_users`, `_skill_sessions`, `anthropic_analytics_connector_users` and `_connector_sessions` hold one day's distinct count per day, and the figure is their sum over the window's days (the read pattern above). Answer with that one number and say a person active on several days counts once per day; no window-distinct count exists.
- **Skills**: `anthropic_analytics_skill_cost{amount_type="list"}` is cost and `{amount_type="overage"}` is overage spend; read each basis separately. Connector calls split by `call_type`. A skills or connectors listing has one row per name that appears in any of the skill or connector metrics. Never put `user_email` or `model` in these matchers. A named skill or connector matches its exact `skill_name` / `connector_name`; a slug that only contains the name (another prefix) is another entry: name it in one line, never add it.
- **Repositories and per-session data**: the API has none. Repos come from `claude_code_session_repo_info` joined to Claude Code OTel; per-session cost, including the most expensive sessions, comes from Claude Code OTel and is a list-price estimate (claude-code.md).

## Combining the API with Claude Code OTel

When both exist, the same users and sessions show up on both sides. Apply these rules to Claude-only answers whose scope includes Claude Code (Claude overall, Claude Code, or Claude Code and Cowork): the API side reads the scope's products, and the OTel side (Claude Code only) joins by these rules. A Claude.ai scope has no OTel side; a figure across agents takes its Claude leg from the Combining agents table in cross-agent.md, as each row of it says (its actual cost adds no OTel cost):

- **Cost**: spend per product is By product (next line). Total billed cost is API actual cost only. The request-log cost of what the API does not cover (List cost, step 2) is a list-price estimate: report it on its own line, never add it to the actual total. Only the By product rows add the two.
- **By product** (each product's cost and share, active users, chats): "what did we (actually) spend on each product" leads with these rows, in the headline and in the first table, never with an API-only table: "actually spend" is everyday wording, not the `actual` basis. Only a question that says billed, invoiced or charged leads with the billed part. A question about active users, chats or sessions "of each Claude product" is this table: never count per-user request or session rows for it. The `claude_code` row: cost = API `claude_code` actual cost + the request-log cost of what the API does not cover (List cost, step 2), with its billed part next to it; active users = the API monthly active users (`anthropic_analytics_active_users{window="monthly"}`, read as above) + OTel distinct `user_email` with `type="input"` tokens, every user (no `<api emails>` exclusion), and that sum is the row's figure (never the gauge alone with the sum as a note or a ceiling, though it counts a person in both sources twice); its chats figure = OTel distinct `session_id` with `type="input"` tokens once over the whole window, every user, plus any API `_user_chat_activity` chats of `claude_code` (API sessions not added). Other products: API actual cost, the monthly active-users gauge, `_user_chat_activity` chats. Share = row ÷ the sum of the rows. Say this row is billed cost plus a list-price estimate.
- **Cost per session**: (API list cost + request-log cost of what the API does not cover) ÷ (API sessions + distinct `session_id` of those same log rows). API cost and sessions take the products the question names (Claude Code alone: `product="claude_code"`; with Cowork: `product=~"claude_code|cowork"`). Nobody counts on both sides.
- **List cost** (the total, per model or per user; every Claude-only list-price figure, even when the question names no model). The API covers whole organizations, and one person can work in two, so split by organization, never by email:
  1. What the API covers: `sum by (model) (max_over_time(anthropic_analytics_cost{amount_type="list",<scope products>}[W]))`, model names normalized. Take totals and models from this org metric; per-user rows miss some cost.
  2. Everything else: Claude Code request logs of the other organizations, rows with no organization included, one row per request. `<API organizations>` = the `organization` values of `anthropic_analytics_cost` in the window (none: drop the `org` filter). Run it every time, except in an API-only answer (API only, below):
  ```dataprime
  source default/ai.raw.anthropic.claude_code.logs
  | filter firstNonNull($d.logRecord.body, $d.body) == 'claude_code.api_request'
  | create attributes from firstNonNull($d.logRecord.attributes, $d.attributes)
  | create org from attributes['organization.id']:string
  | filter org == null || !org.in(<API organizations>)
  | choose firstNonNull(attributes['request_id']:string, $m.cxEventId:string) as request, firstNonNull(attributes['session.id'], attributes['session_id']):string as session_id, toLowerCase(firstNonNull(attributes['user.email'], attributes['user_email']):string) as user_email, attributes['model']:string as model, attributes['cost_usd']:number as cost
  | dedupeby request keep 1
  ```
  then `sum(cost)`, by `model`, `user_email` or in total (keep the `choose` before the `dedupeby`). These logs can start inside the window: run the first-event check of claude-code.md, Data sources. When they do, step 2 misses the earlier days, so say that the list cost is too low and from which day it is complete.
  3. A model's, a user's or the total list cost = 1 + 2 (a user's step 1 = `anthropic_analytics_user_cost`).
  `claude_code_cost_usage_USD_total` undercounts the same requests: use it for step 2 (`organization_id!~"<API organizations>"`) only when the logs cannot be read, and say the figure is then too low. Shape of the answer: one row per model (list cost, of which log estimate), then the total.
- **Tokens: choose one** (a Claude-only answer). A question about Claude.ai, or one that says "across all Claude products" or splits by product or group, reads API tokens (`anthropic_analytics_tokens`, per model when asked): OTel has Claude Code only. Every other Claude-only token figure (Claude Code, Claude Code and Cowork, or "per Claude model" with no product named): if Claude Code OTel reports any tokens for the window, report OTel tokens only (`claude_code_token_usage_tokens_total` by `type`, every user, no `<api emails>` exclusion); a model only the API has then shows no tokens. Use the API only when OTel has none. Never add the two. A model's token share = its tokens ÷ the same source's total. A figure across agents instead adds the OTel tokens of users the API does not report to the API tokens (the Combining agents table in cross-agent.md).
- **`<api emails>`** (the users the API reports): every distinct `user_email` with an `anthropic_analytics_user_*` series of the scope's products in the question's whole window, zero-valued series included (cost, tokens, requests, sessions, chats, tool decisions, skills, connectors, code impact), not only the users of the metric at hand, also for a per-day figure. As a PromQL set: `group by (user_email) (max_over_time({__name__=~"anthropic_analytics_user_.+",product=~"<scope products>",date=~"<days>"}[W]))` (drop the `product` matcher for Claude overall); the fill is `<OTel read by (user_email)> unless on(user_email) <that set>`.
- **Sessions: union, counted per UTC day.** The session count of Claude Code (plus Cowork when named), in these steps. Not for a figure per Claude product (chats or sessions of each product, Claude Code's row included): that is the By product row above. Not for a figure that combines agents (sessions of each agent, Claude among them): that is the Sessions row of cross-agent.md, which counts `(user_email, session_id)` pairs.
  1. API per day: `sum by (date) (max_over_time(anthropic_analytics_user_sessions{product=~"<claude_code, plus cowork when named>",date=~"<days>"}[W]))`.
  2. OTel fill per day: a range query, step `1d`, points at each day's end: `count(count by (session_id) (sum by (user_email, session_id) (sum_over_time(claude_code_token_usage_tokens_total{type="input"}[1d])) unless on(user_email) <api emails set>))` (a session counts once, even when its series carry more than one `user_email`). No `> 0` filter. A window of one day or less is one read over the window.
  3. Each day = step 1 + step 2; the window total = the sum of the days. A session active on three days counts three times. Never count distinct `session_id` once over the whole window for this figure (that is the cost-per-session and By product denominator).
  4. Change against the previous equal window: steps 1 to 3 over the previous window's days, but step 2's `unless` set stays the current window's `<api emails>` (its `date` matcher lists the current window's days and its `@` is the current window end), never the previous window's users.
- **One user's tokens, cost and sessions** (a list of users or one user's detail): tokens = the user's OTel tokens when they have any in the window (the answer itself, per day or in total: never headline the API tokens next to them as the full picture), else their API tokens (in a list, a user with API rows in several orgs keeps the API rows); cost = the user's API cost on the basis asked (`actual` billed or `list`; give both when none is named), and on the list basis plus their request-log cost in other organizations (List cost, step 2), which is all of it for a user with no API row; sessions = the user's API sessions in scope; for a user with no API row, `sum by (user_email) (sum_over_time(claude_code_session_count_total[<window>]))` (with a model filter, distinct `session_id` on the cost metric with that filter); this also ranks top users by sessions; tool decisions (accepted, rejected) = the user's API `_user_tool_decisions` only; a user with no API row has none.
- **Users: union.** Steps: (1) API users = every `(user_email, organization)` row of the scope's per-user metrics, zero-valued rows included (the `<api emails>` set). (2) OTel users = the union of `user_email` from three reads over the window, with no `> 0` filter and no `type` matcher: `sum by (user_email) (sum_over_time(claude_code_cost_usage_USD_total[<window>]))`, the same on `claude_code_token_usage_tokens_total` (all types) and on `claude_code_session_count_total`. Input tokens alone miss users. (3) Count = API users + OTel users not in `<api emails>`. Seen in both = an API user with OTel tokens above 0. OTel-only users have a list cost (List cost, step 2) but no actual (billed) cost. OTel has a single org-wide figure per user, so never stamp it on each of a multi-org user's API rows.
- **Code impact per user** (commits, lines added and removed, PRs): the user's API value; where it is 0, their OTel value; plus the OTel-only users with their OTel values. Rank on these merged values.
- **API only**: a question that asks for Anthropic's own figures ("as Anthropic reports it", "according to Anthropic") takes only the API's rows, for totals, rankings, who is in the top, and per-person lists. Never add request logs or OTel to it. The same for the scopes that Filter compatibility (below) answers from the API only.
- An exclusion regex `user_email!~"a|b"` holds about 200 emails; past that, users count twice.
- **Filter compatibility**: `organization`/`product`/`group`/`source` exist only on the API side. A scope of Claude Code, or Claude Code and Cowork, still adds the OTel side by the rules above (OTel is Claude Code). Any other product scope, and a question scoped by `organization`, `group` or `source`, is answered from the API only. `user_email` exists on both sides: one user's figures follow the one-user rule above. `cx_application_name`/`cx_subsystem_name` exist only in OTel, so scope those answers to OTel only. `model` works on both sides once normalized.

## Caveats

- **Freshness**: API data is pulled and restated **once a day** (UTC days). Today is partial, and recent days may still be restated. Sub-day questions need OTel. For live numbers, prefer `claude_code_*`.
- **Units**: cost in USD. `actual` = billed after discount; `list` = list price.
- **Empty results**: an empty `anthropic_analytics_cost` over 30d means no Analytics key (report it as not connected, not as $0; an Admin or Compliance key may still exist). An empty `group` breakdown usually means the label isn't populated. A missing label in a matcher also returns empty, so check which metric carries which label.
