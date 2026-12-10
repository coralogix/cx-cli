# OpenAI Codex

OpenAI API Platform (api.openai.com keys, usage, cost) is a different product; see openai-api-platform.md. Never mix its numbers with Codex.

## Integration types

Check which integrations are connected first. The integration types for the `CODEX` product decide which planes below exist. Planes can cover **different populations** (vendor APIs cover the whole workspace; OTel and hook cover the machines their configuration reached): never sum or divide a number from one plane by a number from another, and say which plane each number came from.

| Integration type | Set up by | Data it provides | Cost fidelity | Notable gaps |
|---|---|---|---|---|
| `VENDOR_ANALYTICS_API` | OpenAI Codex Analytics admin key, polled from `api.chatgpt.com` | Metrics `openai_analytics_codex_*`: credits, `cost_usd`, `cost_available`, tokens, threads, turns, lines added/removed, per-model / per-client splits, PR review funnel. Whole ChatGPT workspace, **user × day**, ~30-day retention | **Credits** = vendor-reported consumption (not gated). `cost_usd` = OpenAI's `estimated_cost_usd`, a **list-price estimate** (not the exact billed price); absent when the workspace hides cost | No session grain, no tools, no repos, no latency, no workspace name, no remaining balance |
| `VENDOR_COMPLIANCE_API` | OpenAI Compliance Logs Platform (`/logs` export, re-published by a puller). Detected by `openai_compliance_events_total{event_type=~"CODEX_LOG\|CODEX_SECURITY_LOG"}` | Metrics `openai_compliance_codex_session_tokens_total`, `openai_compliance_codex_session_turns_total`, `openai_compliance_codex_tokens_total`, `openai_compliance_codex_tool_calls_total`, `openai_compliance_user_identity`. Whole workspace, **session** grain | **None.** Tokens only, no money field. A per-session $ is an **estimate** (tokens × per-model rate taken from Analytics `cost_usd`), so it needs Analytics too | No credits, lines or review data |
| `NATIVE_OTLP` | Codex CLI / Desktop's own OTel exporter. Detected by metric `codex_turn_e2e_duration_ms_count` | Logs (`service.name` `codex_cli_rs` / `codex-app-server`): per-response tokens, `conversation.id`, model, user, tool results. Spans: `run_turn` latency. `codex_*` metrics (no tokens/credits) | **None.** Any $ from these tokens is your own estimate | Covers the machines the exporter configuration reached (usually distributed via MDM). No credits, lines, review data, seats or whole-workspace view |
| `CORALOGIX_HOOK` | Coralogix repo-tracker hook on the developer machine | Metrics `codex_session_repo_info`, `codex_session_commits` (hook ≥1.1), `codex_session_prs_opened` (≥1.1), `codex_session_lines_added` / `_removed` (≥1.2), per session × `repository_name` | None (no tokens). Repo $ = tokens joined from Compliance/OTel × Analytics rate, an estimate | No user label: join `session_id` = `conversation.id`. Covers the machines the hook was distributed to |
| `CORALOGIX_TRANSCRIPT_COLLECTOR` | Coralogix collector shipping session transcripts as logs | Session transcripts as logs | None | Detection is currently disabled, so it is never listed as connected. Schema unconfirmed: do not rely on it |

Related OpenAI products, **not Codex** and not in the Code Agents integrations list: `CHATGPT` / `CHATGPT_COMPLIANCE` (the ChatGPT workspace: credits, USD, tokens, models, messages and members; chatgpt.md). Never mix their numbers into Codex answers; the shared cost ledger's Codex rows are `product="codex"`. `CODEX_COMPLIANCE` is Codex's compliance view (identity, governance, audit records, prompts/responses via the Compliance Logs Platform): no usage or cost. Its governance figures (sign-ins, source IPs, access by country, cloud environments, remote-control devices, former members) are in openai-compliance.md.

### Answering by integration
- An integration that could not be verified because its probe failed: say the data may be missing or incomplete rather than reporting zero.
- **Only `NATIVE_OTLP`**: tokens, sessions, models, tools and turn latency for instrumented developers only. There is no cost. If the user wants dollars, give tokens, and label any $ figure you compute (tokens × a public model rate) as a rough estimate, not spend. No seats, credits, code impact, PR reviews or whole-workspace totals.
- **`VENDOR_ANALYTICS_API` present**: use it for every "how much / who / which model / cost" question. It covers every seat. Credits are the trustworthy figure. Report `cost_usd` as a list-price estimate, never as billed spend. If no `cost_usd` series exists for a workspace (`cost_available` = 0), say cost is not exposed, never $0.
- **Per-session or per-repo $**: always an estimate (Compliance or OTel tokens × Analytics per-model rate). It does not sum to the workspace total. Without Analytics there is no rate, so give tokens only.
- **Tools**: `VENDOR_COMPLIANCE_API` for the whole workspace, `NATIVE_OTLP` logs for instrumented machines (with success and MCP detail). Without either, say tool usage is not collected.
- **Repos, commits, PRs per session**: only with `CORALOGIX_HOOK`. Users/tokens per repo also need Compliance or OTel for the join.
- **Session grain for the whole workspace**: only `VENDOR_COMPLIANCE_API`. Analytics alone has no sessions; OTel alone has only instrumented sessions.

Two raw log datasets back some figures: the Analytics logs (usage with no user, below) and the Compliance logs (`default/ai.raw.openai.compliance_logs`, per-event session detail, below).

## Analytics metrics (`VENDOR_ANALYTICS_API`)

`openai_analytics_codex_<name>`, labels `user_email`, `user_id`, `workspace_id` (id only, no name label), `date` (the UTC day, `YYYY-MM-DD`):
- `credits` (credits), `cost_usd` (USD, list-price estimate), `cost_available` (0/1 flag: workspace exposes cost), `uncached_text_input_tokens`, `cached_text_input_tokens`, `text_output_tokens`, `threads`, `turns`
- `lines` (+ `change="added"|"removed"`; **no `model` label**)
- per model, + `model`, `speed` (`fast` | `standard`): `model_credits`, `model_cost_usd`, `model_uncached_text_input_tokens`, `model_cached_text_input_tokens`, `model_text_output_tokens`
- per client surface, + `client_id`: `client_credits`, `client_cost_usd`, `client_uncached_text_input_tokens`, `client_cached_text_input_tokens`, `client_text_output_tokens`
- code review (labels `workspace_id` and `date` only): `pr_reviews`, `review_comments`, `review_comments_by_priority` (`priority="p0|p1|p2"`), `review_response_pr_reviews`, `review_response_comments`, `review_replies`, `review_reactions`, `review_reactions_by_type` (`reaction="upvote|downvote|other"`), `review_comments_engaged`, `review_comments_replied`, `review_comments_reacted`, `review_comments_reacted_by_type`

They are **daily gauges with a `date` label**, and the collector republishes recent days with the current timestamp (OpenAI fills threads, turns and lines days late). Never use `increase`/`rate`, and never read a bare `[<N>d]` window: it sums every day republished inside it, not the last N days. Pin the days and take the last value, as an instant query at **now**:

```promql
sum by (<labels>) (last_over_time(openai_analytics_codex_<name>{<D>,<f>}[<L>]))
```

`<D>` = `date=~"<day>|<day>|…"` with the window's UTC days; `<L>` = from the first day to now plus about 26h (`9d` is safe for a 7-day window). Group `by (date)` for the daily series. Idle days have no series. `<f>` = optional matchers from `user_email`, `model`, `workspace_id`. Do not put `model` on `_lines`, `_threads`/`_turns` (no per-model split), or review metrics (workspace only), or the series vanish.

**Usage with no user.** The per-user series leave out usage no seat started (mostly code review on GitHub). Team totals of credits, `cost_usd` and the token families, per day, workspace, client and model × speed, add it back from the Analytics logs; per-user figures, threads, turns and lines never do. Add it only on days that have `credits` series, and skip a day and workspace that already has a `user_id=""` series. Run the query with its time range from the first day's midnight to now (copies arrive after the day ends). If the dataset does not exist or returns nothing, report the metric total and say usage with no user is not included.

```dataprime
source default/ai.raw.openai.codex.analytics_logs
| filter $d.stream == 'openai.analytics.codex_usage' && $d.data.user_id == null
| filter $d.data.start_time >= <first day, unix s> && $d.data.start_time < <last day + 1d, unix s>
| dedupeby $d.resource.attributes.workspace_id, $d.data.start_time keep 1 orderby $m.timestamp desc
```

`start_time` is the UTC day. Amounts: `$d.data.credits`, `estimated_cost_usd`, `uncached_text_input_tokens`, `cached_text_input_tokens`, `text_output_tokens`, with the same amounts per client in `$d.data.clients[]` (`client_id`) and per model in `$d.data.models[]` (`model`, `speed`; anything not `fast` is `standard`). A day is re-written as OpenAI fills it: keep only the newest copy per workspace and day.

## Compliance metrics (`VENDOR_COMPLIANCE_API`)

| Metric | Labels | Meaning |
|---|---|---|
| `openai_compliance_codex_session_tokens_total` | `session_id` (= CLI `conversation.id`), `user_id`, `workspace_id`, `model`, `token_type` (`input` \| `cached_input` \| `output` \| `reasoning_output`), `service_tier`, `reasoning_effort`, `client_id`, `date` | Tokens per session and day |
| `openai_compliance_codex_tokens_total` | the same without `session_id` | Tokens per user and day (workspace totals, tokens by type, tier or effort) |
| `openai_compliance_codex_session_turns_total` | `session_id`, `user_id`, `workspace_id`, `date` | Turns (one per prompt sent) per session and day |
| `openai_compliance_codex_tool_calls_total` | `tool_name`, `tool_type`, `status`, `user_id` (only on recent calls), `workspace_id`, `date` | Tool calls; no `model` |
| `openai_compliance_user_identity` | `user_id`, `email`, `name`, `workspace_id` | `user_id` to email. The label is `email`, not `user_email` |

`cx_application_name` and `cx_subsystem_name` on these series name the integration, not a developer's app.

**How to read.** The `*_total` series are per-day counters (the day is on `date`) that the collector writes in one of two forms per series: separate per-event points between 0s, or a running total that only grows within the day. Never use `increase` or `rate` on them. Pin `date` as for Analytics (`<D>`, `<L>`) and pick the form per series. A session that spans several days has one series per day, so sum them; never take `max` or `last_over_time` over a whole window, which keeps only one day.

Token counters (`*_tokens_total`):

```promql
sum by (<labels>) (sum_over_time(<R>) * (resets(<R>) > bool 0) + max_over_time(<R>) * (resets(<R>) == bool 0))
```

Event counters (`session_turns_total`, `tool_calls_total`, `openai_compliance_events_total`), with `<P>` = `(max_over_time(<R>) <= bool clamp_min(resets(<R>), 1))`:

```promql
sum by (<labels>) (sum_over_time(<R>) * <P> + (max_over_time(<R>) + resets(<R>)) * (1 - <P>))
```

`<R>` = `<metric>{<D>,<f>}[<L>]`. Per session, group tokens by **all** of `session_id, user_id, model, token_type, service_tier, reasoning_effort, client_id` first, then sum (a mid-session tier, effort or model change splits series). Read identity with `max by (user_id, email) (last_over_time(openai_compliance_user_identity[<N>d]))`.

**Compliance logs** (`source default/ai.raw.openai.compliance_logs | filter $d.stream == 'openai.compliance.codex'`): one record per session event. Fields under `$d.data.event_details`: `session_id`, `detail_type` (`PROMPT_SENT`, `PROMPT_RESPONSE_RECEIVED`, `TOOL_CALL_SUGGESTED`, `TOOL_CALL_COMPLETED`), `turn_id`, `model`, `tool_name`, `tool_type`, `status`, `call_id`, `token_usage.*`; plus `$d.data.event_id`, `$d.data.actor.user_id`, `$d.data.actor.user_email`, `$d.data.workspace_id`. Records can repeat: dedupe by `event_id`. Use it for one session's detail and for the threads a tool was used in.

## CLI logs and spans (`NATIVE_OTLP`)

Read every log attribute as `firstNonNull($d.logRecord.attributes['<k>'], $d.attributes['<k>'])` (two log shapes). Keys:

| Key | Meaning |
|---|---|
| `event.name` | `codex.sse_event`, `codex.tool_result`, `codex.turn_ttft` |
| `event.kind` | `response.completed` on a completed model response |
| `conversation.id` | Session id (= Compliance and hook `session_id`) |
| `user.email`, `user.account_id` | User; ChatGPT workspace id |
| `model` | Model |
| `input_token_count`, `output_token_count`, `cached_token_count` | Tokens of one response (numbers stored as strings: cast with `:number`) |
| `tool_name`, `success` (bool or string), `mcp_server` | On `codex.tool_result`; `mcp_server` is empty for built-in tools |

Base filter:

```dataprime
source logs
| filter $d.resource.attributes['service.name']:string == 'codex_cli_rs' || $d.resource.attributes['service.name']:string == 'codex-app-server'
| filter firstNonNull($d.logRecord.attributes['event.name'], $d.attributes['event.name']) == 'codex.sse_event' && firstNonNull($d.logRecord.attributes['event.kind'], $d.attributes['event.kind']) == 'response.completed'
```

The second filter keeps completed responses: use it for tokens, turns and models; drop it for tool results and active time. Coralogix labels on logs are lowercase: `$l.applicationname`, `$l.subsystemname`. Filter users case-insensitively (`firstNonNull($d.logRecord.attributes['user.email'], $d.attributes['user.email']):string.toLowerCase()`).

Spans: `source spans | filter $l.serviceName == 'codex_cli_rs' || $l.serviceName == 'codex-app-server'`, operation `run_turn` = one turn; `$m.duration` is in microseconds (÷ 1000 for ms). Span filters use `tags['user.email']`, `tags['model']`, `$l.applicationName`.

## Hook metrics (`CORALOGIX_HOOK`)

Labels `session_id`, `repository_name` (git remote). **No user label**: join to Compliance or CLI logs on `session_id` = `conversation.id`. `codex_session_repo_info` is an info series (read with `last_over_time`); `codex_session_commits`, `_prs_opened`, `_lines_added`, `_lines_removed` are cumulative per session (read with `max_over_time` per `session_id, repository_name`). A session's branches: `max by (branch_name) (last_over_time(codex_session_branch_info{session_id="<id>"}[<L>]))` at now, `<L>` reaching 30 days before the session's first event; leave out `unknown` and `HEAD`.

## Definitions

- **Credits**: the usage unit OpenAI reports. Credits × $0.04 ($40 / 1,000 credits, any model) = value consumed, not an amount billed. OpenAI exposes no remaining-balance signal.
- **Cost exposed**: decide by the presence of `cost_usd` series per workspace, not by the `cost_available` flag. Credits are reported either way.
- **Per-client split**: the `client_*` sums plus the no-user client parts. They still undercount the day total: unattributed = max(0, day total - the clients' sum).
- **Analytics tokens**: total = uncached + cached + output. Cache hit rate = cached ÷ (cached + uncached).
- **Compliance tokens**: `input` already contains `cached_input`, and `output` already contains `reasoning_output`. Total = input + output. Reasoning share = reasoning_output ÷ output.
- **Per-session $** (needs Compliance + Analytics): Σ over the session's models of (Compliance `input` + `output` tokens) × the model's rate. Rate = Σ `model_cost_usd` ÷ Σ (uncached + cached + output) of that model over the window, both speeds together, no-user model parts included. A model with no price takes the blended rate (all model cost ÷ all model tokens), never 0 and never a rate you fit yourself. These estimates do not sum to the workspace total. Most expensive sessions rank on this estimate.
- **Session (thread)**: Analytics `threads` is a count with no id, and it is the thread count of every total, per user and per day. Compliance and CLI sessions have ids (`session_id` = `conversation.id`); never count Compliance session turns or session ids as threads in a usage total. The governance view's threads of a person = distinct `event_details.session_id` in the Compliance `codex` stream over the window. Turns per thread = turns ÷ threads (Analytics, whole workspace). The threads a tool was used in = distinct `event_details.session_id` with that `tool_name` in the Compliance logs.
- **One session's detail** (Compliance logs, whole session): prompts = the first `PROMPT_SENT` of each `turn_id`; model responses = `PROMPT_RESPONSE_RECEIVED`; tool call requests = `TOOL_CALL_SUGGESTED`. Wall clock = last event - first event; active time = wall clock minus gaps longer than 10 minutes.
- **Turn**: Analytics `turns`; Compliance `session_turns_total`; in CLI logs a completed response (there is **no `turn.id`**).
- **Users** in a window: distinct `user_email` across the per-user token, `credits` and `threads`/`turns` reads, with no value filter. **Active day**: a `credits` series for that `date`. The roster is the users with Analytics rows in the retention window (about 30 days); a seat with no usage in that time is invisible. There is no seat or membership metric.
- **Active time** of a user: 10 minutes × the 10-minute steps in which their Compliance token counter grew: `sum by (user_id) (count_over_time((sum by (user_id) (sum_over_time(openai_compliance_codex_tokens_total{<D>,<f>}[10m])) > 0)[<window>:10m]))` × 600 s. Map `user_id` to email from Analytics (`user_id`, `user_email` on `credits`) first, then `openai_compliance_user_identity`. The CLI-log reading (last minus first event per conversation) is the other one.
- **Session last active** (Compliance): the timestamp of a session's last sample in a range query on its token series (step 10m).
- **Tool calls**: Compliance counts calls by `tool_name`, `tool_type` and `status` (failed = `status="failed"`, succeeded = `"completed"`; calls = every status). CLI logs add success rate (`success`) and MCP versus built-in (non-empty `mcp_server` = MCP). Only calls that ran are logged, so a block or rejection rate is **not observable**.
- **Code impact**: Analytics `lines` (no model filter). Lines per 1k credits = lines ÷ credits × 1000 (low where attribution is sparse). Hook commits, PRs and lines are per session and repo.
- **Repos**: a session touching several repos splits its tokens evenly across them, per (session, model): input + output ÷ its repo count; a repo's estimated $ = each share × its model's rate. Commits, PRs and lines are per (session, repo), not split. Sessions without the hook have no repo.
- **Billed cost** (when the series exists; it comes from OpenAI's compliance cost export, which ChatGPT shares): OpenAI's cost ledger, `sum by (date) (last_over_time(openai_compliance_costs_usd{product="codex"}[<L>]))`, read at the window end plus 3 days (never past now) with `<L>` back to the window start, keeping the window's dates. It is org-wide: no user, model or workspace. Where it has no Codex row, `cost_usd` (list) is the only figure. The Codex page shows list `cost_usd` only; the ledger is Codex's actual cost in a total across agents.
- **Code review**: workspace grain only. Engagement rate = `review_comments_engaged` ÷ `review_comments`.

## Caveats
- Prefer the Analytics plane for any "how much / who / which model" question: it covers every seat. CLI logs cover only exporter-configured developers. Say which plane a number came from.
- Only the cost ledger (Definitions, Billed cost) is billed spend. Analytics `cost_usd` is a list-price estimate, and session/repo/OTel-derived $ are token × rate estimates.
- Analytics data is daily (UTC) with ~30-day retention. Windows shorter than a day still read a whole day. Recent days are republished as OpenAI fills them, so always pin `date`. OpenAI fills threads and turns 1.5 to 2.5 days after the day ends, so the latest days read low.
- `workspace_id` is an id only. Analytics has no application/subsystem dimension.
- Threads/turns have no per-model split. Don't divide model-filtered tokens by unfiltered threads.
- A CLI log `user.email` may be absent on `codex.tool_result`, depending on exporter version.
- Large CLI groupbys can hit the query's row limit. Totals summed from capped rows understate.
