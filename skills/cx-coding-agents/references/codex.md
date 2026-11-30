# OpenAI Codex

OpenAI API Platform (api.openai.com keys, usage, cost) is a different product; see openai-api-platform.md. Never mix its numbers with Codex.

## Integration types

Check which integrations are connected first. The integration types for the `CODEX` product decide which planes below exist. Planes can cover **different populations** (vendor APIs cover the whole workspace; OTel and hook cover the machines their configuration reached): never sum or divide a number from one plane by a number from another, and say which plane each number came from.

| Integration type | Set up by | Data it provides | Cost fidelity | Notable gaps |
|---|---|---|---|---|
| `VENDOR_ANALYTICS_API` | OpenAI Codex Analytics admin key, polled from `api.chatgpt.com` | Metrics `openai_analytics_codex_*`: credits, `cost_usd`, `cost_available`, tokens, threads, turns, lines added/removed, per-model / per-client splits, PR review funnel. Whole ChatGPT workspace, **user × day**, ~30-day retention | **Credits** = vendor-reported consumption (not gated). `cost_usd` = OpenAI's `estimated_cost_usd`, a **list-price estimate**: call it "list cost" (an estimate, not the exact billed price); absent when the workspace hides cost | No session grain, no tools, no repos, no latency, no workspace name, no remaining balance |
| `VENDOR_COMPLIANCE_API` | OpenAI Compliance Logs Platform (`/logs` export, re-published by a puller). Detected by `openai_compliance_events{event_type=~"CODEX_LOG\|CODEX_SECURITY_LOG"}` | Metrics `openai_compliance_codex_session_tokens`, `openai_compliance_codex_session_turns`, `openai_compliance_user_identity` (`openai_compliance_codex_tool_calls_total` exists but AI Center does not read it). Whole workspace, **session** grain | **None.** Tokens only, no money field. A per-session $ is an **estimate** (tokens × per-model rate taken from Analytics `cost_usd`), so it needs Analytics too | No credits, lines or review data. No workspace/app/subsystem label |
| `NATIVE_OTLP` | Codex CLI / Desktop's own OTel exporter. Detected by metric `codex_turn_e2e_duration_ms_count` | Logs (`service.name` `codex_cli_rs` / `codex-app-server`): per-response tokens, `conversation.id`, model, user, tool results. Spans: `run_turn` latency. `codex_*` metrics (no tokens/credits) | **None.** Any $ from these tokens is your own estimate | Covers the machines the exporter configuration reached (usually distributed via MDM). No credits, lines, review data, seats or whole-workspace view |
| `CORALOGIX_HOOK` | Coralogix repo-tracker hook on the developer machine | Metrics `codex_session_repo_info`, `codex_session_commits` (hook ≥1.1), `codex_session_prs_opened` (≥1.1), `codex_session_lines_added` / `_removed` (≥1.2), per session × `repository_name` | None (no tokens). Repo $ = tokens joined from Compliance/OTel × Analytics rate, an estimate | No user label: join `session_id` = `conversation.id`. Covers the machines the hook was distributed to |
| `CORALOGIX_TRANSCRIPT_COLLECTOR` | Coralogix collector shipping session transcripts as logs | Session transcripts as logs | None | Detection is currently disabled, so it is never listed as connected. Schema unconfirmed: do not rely on it |

Related OpenAI products, **not Codex** and not in the Code Agents integrations list: `CHATGPT` / `CHATGPT_COMPLIANCE` (ChatGPT chat usage, `openai_compliance_events{event_type="CONVERSATION_MESSAGE"}`). Never mix their numbers into Codex answers. `CODEX_COMPLIANCE` is Codex's compliance view (identity, governance, audit records, prompts/responses via the Compliance Logs Platform): no usage or cost.

### Answering by integration
- An integration that could not be verified because its probe failed: say the data may be missing or incomplete rather than reporting zero.
- **Only `NATIVE_OTLP`**: tokens, sessions, models, tools and turn latency for instrumented developers only. There is no cost. If the user wants dollars, give tokens, and label any $ figure you compute (tokens × a public model rate) as a rough estimate, not spend. No seats, credits, code impact, PR reviews or whole-workspace totals.
- **`VENDOR_ANALYTICS_API` present**: use it for every "how much / who / which model / cost" question. It covers every seat. Credits are the trustworthy figure. Report `cost_usd` as "list cost (estimate)", never as billed spend. If no `cost_usd` series exists for a workspace (`cost_available` = 0), say "cost not exposed", never $0. A user's credits can then be valued at $0.04/credit ("credit value", value consumed, not an amount charged).
- **Per-session or per-repo $**: always an estimate (Compliance or OTel tokens × Analytics per-model rate). It does not sum to the workspace total. Without Analytics there is no rate, so give tokens only.
- **Tools**: only from `NATIVE_OTLP` logs. Without it, say tool usage is not collected.
- **Repos, commits, PRs per session**: only with `CORALOGIX_HOOK`. Users/tokens per repo also need Compliance or OTel for the join.
- **Session grain for the whole workspace**: only `VENDOR_COMPLIANCE_API`. Analytics alone has no sessions; OTel alone has only instrumented sessions.

No custom DataPrime dataset is used for Codex.

## Key fields & dimensions

**Analytics metrics** (`openai_analytics_codex_<name>`), labels `user_email`, `user_id`, `workspace_id` (id only, no name label):
- `credits`, `cost_usd`, `cost_available` (0/1 flag: workspace exposes cost), `uncached_text_input_tokens`, `cached_text_input_tokens`, `text_output_tokens`, `threads`, `turns`
- `lines` (+ `change="added"|"removed"`; **no `model` label**)
- per model, + `model`, `speed` (`fast` | `standard`): `model_credits`, `model_cost_usd`, `model_uncached_text_input_tokens`, `model_cached_text_input_tokens`, `model_text_output_tokens`
- per client surface, + `client_id`: `client_credits`, `client_cost_usd`, `client_uncached_text_input_tokens`, `client_cached_text_input_tokens`, `client_text_output_tokens`
- code review (labels `workspace_id` only): `pr_reviews`, `review_comments`, `review_comments_by_priority` (`priority="p0|p1|p2"`), `review_response_pr_reviews`, `review_response_comments`, `review_replies`, `review_reactions`, `review_reactions_by_type` (`reaction="upvote|downvote|other"`), `review_comments_engaged`, `review_comments_replied`, `review_comments_reacted`, `review_comments_reacted_by_type`

**Compliance metrics** labels: `session_id` (= CLI `conversation.id`), `user_id`, `model`, `token_type` (`input` | `cached_input` | `output` | `reasoning_output`), `service_tier`, `reasoning_effort`, `client_id`. No workspace, application or subsystem label.

**CLI logs**: read every attribute as `firstNonNull($d.logRecord.attributes['<k>'], $d.attributes['<k>'])` (two log shapes). Keys: `event.name` (`codex.sse_event`, `codex.tool_result`, `codex.turn_ttft`), `event.kind` (`response.completed`), `conversation.id`, `user.email`, `user.account_id` (ChatGPT workspace id), `model`, `input_token_count`, `output_token_count`, `cached_token_count`, `tool_name`, `success` (bool or string), `mcp_server` (empty for built-in tools). There is **no `turn.id`**: count completed responses for turns. Coralogix labels on logs are lowercase: `$l.applicationname`, `$l.subsystemname`.

**Hook metrics** labels: `session_id`, `repository_name` (git remote). **No user label**: join to Compliance or CLI logs on `session_id` = `conversation.id`.

## How to query

- Analytics and Compliance metrics are **daily gauges**: always `last_over_time(...)`, never `increase`/`rate` (idle days read 0). For a window total run an instant query at the window end with selector `[<N>d]` (N = window in whole days). For trends use a range query with step `1d` and `[1d]` inside.
- `<f>` below = optional matchers from `user_email`, `model`, `workspace_id`. Do not put `model` on `_lines`, `_threads`/`_turns` (no per-model split), or review metrics (workspace only), or the series vanish.
- CLI logs: `<base>` below means
  ```dataprime
  source logs
  | filter $d.resource.attributes['service.name']:string == 'codex_cli_rs' || $d.resource.attributes['service.name']:string == 'codex-app-server'
  ```
  and `<resp>` means `| filter firstNonNull($d.logRecord.attributes['event.name'], $d.attributes['event.name']) == 'codex.sse_event' | filter firstNonNull($d.logRecord.attributes['event.kind'], $d.attributes['event.kind']) == 'response.completed'`. In recipes `A('<k>')` abbreviates the `firstNonNull(...)` pair; expand it when you run the query. Filter users case-insensitively (`A('user.email'):string.toLowerCase()`).

## Query recipes

### Cost & credits (needs VENDOR_ANALYTICS_API)
```promql
sum(last_over_time(openai_analytics_codex_credits{<f>}[<N>d]))
sum(last_over_time(openai_analytics_codex_cost_usd{<f>}[<N>d]))
```
Credits consumed, and list cost (`cost_usd` is OpenAI's `estimated_cost_usd`: an estimate, not the billed price). "Credit value" = credits × $0.04 ($40 / 1,000 credits, any model). It is value consumed, not an amount billed. OpenAI exposes no remaining-balance signal.

```promql
max(last_over_time(openai_analytics_codex_cost_available[<N>d]))
```
0 means the workspace hides member cost. Report "not exposed", never $0. AI Center decides by the presence of `cost_usd` series per workspace, not by this flag; do the same. Credits are reported either way.

```promql
sum by (workspace_id) (last_over_time(openai_analytics_codex_credits{<f>}[<N>d]))
count by (workspace_id) (count by (workspace_id, user_email) (last_over_time(openai_analytics_codex_credits{<f>}[<N>d])))
```
Cost by workspace: credits (swap in `_cost_usd`, `_lines{change="added"}`) and active users per workspace.

```promql
sum(last_over_time(openai_analytics_codex_credits{<f>}[1d]))          # range, step 1d
sum by (client_id) (last_over_time(openai_analytics_codex_client_credits{<f>}[1d]))
```
Credits over time, and split by client surface (CLI, IDE, cloud, …). The per-client sum undercounts the day total. Show the remainder as "unattributed".

```promql
sum by (model, speed) (last_over_time(openai_analytics_codex_model_credits{<f>}[<N>d]))
```
Credits per model and speed tier (swap `_model_cost_usd`). Fast-tier share > 40% (with ≥1,000 credits) triggers the "Fast tier is driving credits" insight.

Per-session cost (needs VENDOR_COMPLIANCE_API + VENDOR_ANALYTICS_API): only an estimate. Take Compliance session tokens (below) × a per-model $/token derived from `model_cost_usd / model tokens`. These estimates do not sum to the workspace total.

### Tokens
```promql
sum(last_over_time(openai_analytics_codex_uncached_text_input_tokens{<f>}[<N>d]))
sum(last_over_time(openai_analytics_codex_cached_text_input_tokens{<f>}[<N>d]))
sum(last_over_time(openai_analytics_codex_text_output_tokens{<f>}[<N>d]))
```
Workspace token totals (needs VENDOR_ANALYTICS_API). Total = uncached + cached + output. Cache hit rate = cached / (cached + uncached). Below 70% (≥100k input) triggers the "Prompt cache is barely used" insight. Use the `_model_*` variants `by (model, speed)` for the model table, and `_client_*` `by (client_id)` for clients.

```promql
max by (session_id, user_id, model, token_type, service_tier, reasoning_effort, client_id) (last_over_time(openai_compliance_codex_session_tokens[<N>d]))
```
Compliance tokens per session (needs VENDOR_COMPLIANCE_API). Group by **all** labels, then sum client-side (a mid-session tier/model change splits series). Here `input` already contains `cached_input`. Total = input + output + reasoning_output. Re-sum by `service_tier` / `reasoning_effort` for "tokens by tier/effort". If reasoning_output / (output + reasoning_output) > 20%, AI Center raises the "Reasoning tokens are high" insight.

```dataprime
<base> <resp>
| create input from A('input_token_count') | create output from A('output_token_count') | create cached from A('cached_token_count')
| aggregate sum(input:number) as totalInput, sum(output:number) as totalOutput, sum(cached:number) as totalCached
| create totalTokens from totalInput + totalOutput
```
CLI-instrumented tokens only (needs NATIVE_OTLP). For a series use `groupby roundTime($m.timestamp, 1h) as Time aggregate ...`.

### Activity / work distribution
```promql
sum(last_over_time(openai_analytics_codex_threads{<f>}[<N>d]))
sum(last_over_time(openai_analytics_codex_turns{<f>}[<N>d]))
```
Threads and turns (needs VENDOR_ANALYTICS_API; whole workspace). Avg turns/thread ≥ 15 (≥50 threads) triggers the "Threads are running long" insight.

```promql
sum by (client_id) (last_over_time(openai_analytics_codex_client_credits{<f>}[<N>d]))
```
Where work happens (client surface). `service_tier` / `reasoning_effort` / `client_id` on Compliance session tokens give the session-level split.

```dataprime
<base> <resp>
| create conversation_id from A('conversation.id') | filter conversation_id != null
| aggregate distinct_count(conversation_id) as conversations, count() as turns
```
CLI conversations and turns (needs NATIVE_OTLP). Active time: group all CLI events by `conversation_id` with `max($m.timestamp)`/`min($m.timestamp)` (no `<resp>` filter), then `sum((end - start) / 1ms)`.

```dataprime
source spans
| filter $l.serviceName == 'codex_cli_rs' || $l.serviceName == 'codex-app-server'
| filter $l.operationName == 'run_turn'
| create dur_ms from $m.duration:number / 1000
| aggregate avg(dur_ms) as avg_ms
```
Average turn latency (needs NATIVE_OTLP). Span filters use `tags['user.email']`, `tags['model']`, `$l.applicationName`.

### Top users
```promql
sum by (user_email) (last_over_time(openai_analytics_codex_credits{<f>}[<N>d]))
```
Users by credits (needs VENDOR_ANALYTICS_API; swap `_cost_usd`, token metrics, `_threads`, `_turns`). Sort, then take the top N.

```promql
count by (user_email) (count_over_time(openai_analytics_codex_credits{<f>}[<N>d]))
count by (user_email, model) (last_over_time(openai_analytics_codex_model_credits{<f>}[<N>d]))
```
Active days per user (days with a credits sample), and models each user used.

Credit concentration insight: with ≥10 active users and ≥1,000 credits, AI Center checks whether the top 3 users by credits **together** reach ≥10× the average per-user credits.

```dataprime
<base> <resp>
| create user from A('user.email') | filter user != null
| create input from A('input_token_count') | create output from A('output_token_count')
| groupby user aggregate sum(input:number) as totalInput, sum(output:number) as totalOutput
| create totalTokens from totalInput + totalOutput | sort by totalTokens desc | limit 10
```
CLI-instrumented users by tokens (needs NATIVE_OTLP).

### Models
```promql
sum by (model, speed) (last_over_time(openai_analytics_codex_model_text_output_tokens{<f>}[<N>d]))
```
Model usage (needs VENDOR_ANALYTICS_API; also `_model_credits`, `_model_cost_usd`, input variants). If full-size models carry > 50% of tokens, AI Center raises the "Full-size models carry most traffic" insight.

```dataprime
<base> <resp>
| create model from A('model') | create conversation_id from A('conversation.id')
| filter model != null && conversation_id != null
| groupby model aggregate distinct_count(conversation_id) as sessions
```
CLI sessions per model (needs NATIVE_OTLP). Use `count() as requestCount` and token sums for per-model request volume.

### Threads / sessions
```promql
max by (session_id) (last_over_time(openai_compliance_codex_session_turns[<N>d]))
max by (user_id, email) (last_over_time(openai_compliance_user_identity[<N>d]))
```
Turns per session (needs VENDOR_COMPLIANCE_API; whole workspace) and the `user_id` to email join for the session token query. The identity metric's label is `email`, not `user_email`. A session's last-active time is the timestamp of its last sample in a range query on `max by (session_id) (openai_compliance_codex_session_tokens)` (step 10m).

```dataprime
<base> <resp>
| create conversation_id from A('conversation.id') | create user_email from A('user.email')
| filter conversation_id != null && user_email != null
| create input from A('input_token_count') | create output from A('output_token_count')
| groupby conversation_id, user_email aggregate count() as turns, sum(input:number) as totalInput, sum(output:number) as totalOutput, min($m.timestamp) as startedNs, max($m.timestamp) as lastEventNs
| sort by turns desc | limit 50
```
Longest CLI threads (needs NATIVE_OTLP; turns = completed responses).

Most expensive sessions: rank Compliance sessions by estimated cost (see Cost). A session > 10× the average priced session (≥10 sessions) triggers the "One session cost far more" insight.

### Tools (needs NATIVE_OTLP)
```dataprime
<base>
| filter A('event.name') == 'codex.tool_result'
| create tool_name from A('tool_name') | create conversation_id from A('conversation.id')
| create mcp_server from A('mcp_server'):string
| create succeeded from if(A('success'):string == 'true', 1, 0)
| groupby tool_name, mcp_server aggregate count() as calls, sum(succeeded) as succeededCalls, distinct_count(conversation_id) as conversations, max($m.timestamp) as lastUsedNs
| sort by calls desc
```
Tool calls, success rate, MCP versus built-in (non-empty `mcp_server` = MCP). Add `A('user.email')` to the groupby for per-user. Only calls that ran are logged, so a block or rejection rate is **not observable**.

### Code impact (needs VENDOR_ANALYTICS_API)
```promql
sum(last_over_time(openai_analytics_codex_lines{change="added",<user/workspace>}[<N>d]))
sum by (user_email) (last_over_time(openai_analytics_codex_lines{change="removed"}[<N>d]))
```
Lines added/removed (no model filter). Lines per 1k credits = lines / credits × 1000 (low where attribution is sparse). If removed > 50% of changes (≥500 lines), AI Center raises the "Codex removes as much as it adds" insight.

### Repositories (needs CORALOGIX_HOOK; join needs VENDOR_COMPLIANCE_API or NATIVE_OTLP)
```promql
max by (session_id, repository_name) (last_over_time(codex_session_repo_info[<N>d]))
max by (session_id, repository_name) (max_over_time(codex_session_commits[<N>d]))
```
Session to repo, plus commits (swap `codex_session_prs_opened`, `codex_session_lines_added`, `codex_session_lines_removed`; cumulative per session). To get users/tokens per repo, join `session_id` to Compliance session tokens (preferred) or CLI logs:

```dataprime
<base> <resp>
| create conversation_id from A('conversation.id') | create user_email from A('user.email') | create model from A('model')
| create input from A('input_token_count') | create output from A('output_token_count')
| groupby conversation_id, user_email, model aggregate sum(input:number) as inputTokens, sum(output:number) as outputTokens
```
A session touching several repos splits its tokens evenly across them. Sessions without the hook have no repo.

### Code review (needs VENDOR_ANALYTICS_API; workspace grain only)
```promql
sum(last_over_time(openai_analytics_codex_pr_reviews{workspace_id="<ws>"}[<N>d]))
sum(last_over_time(openai_analytics_codex_review_comments_by_priority{priority="p0"}[<N>d]))
sum(last_over_time(openai_analytics_codex_review_comments_engaged[<N>d]))
```
PR reviews, comments by priority, and engagement (replies/reactions via the metrics listed above). < 1 comment/review (≥10 reviews) triggers "PR reviews come back empty". Engaged/comments < 2/3 (≥50 comments) triggers "Codex review comments go unanswered".

### Seats / adoption insights (needs VENDOR_ANALYTICS_API)
```promql
count by (user_email) (last_over_time(openai_analytics_codex_credits[30d]))
sum by (user_email) (last_over_time(openai_analytics_codex_credits[21d]))
```
Unused seats: roster members (anyone with credits in 30 days) who used < 500 credits in the last 21 days. Gated on ≥1,000 workspace credits. There is no membership metric, so a seat with zero usage for 30 days is invisible. Fading seats: compare `[7d]` vs `[7d] offset 7d` per `user_email`, both anchored at the window end. Spend acceleration: the last 7 days ≥ 1.3× the previous 7 days.

## Caveats
- Prefer the Analytics plane for any "how much / who / which model" question: it covers every seat. CLI logs cover only exporter-configured developers. Say which plane a number came from.
- Never present a $ figure as billed spend. Analytics `cost_usd` is a list-price estimate, and session/repo/OTel-derived $ are token × rate estimates.
- Analytics data is daily (UTC) with ~30-day retention. Windows shorter than a day still read a whole day.
- `workspace_id` is an id only. Analytics has no application/subsystem dimension, and Compliance has none of workspace/app/subsystem.
- Threads/turns have no per-model split. Don't divide model-filtered tokens by unfiltered threads.
- A CLI log `user.email` may be absent on `codex.tool_result`, depending on exporter version.
- Large CLI groupbys can be capped (AI Center caps rows at 2,000). Totals summed from capped rows understate.
