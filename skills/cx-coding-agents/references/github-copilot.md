# GitHub Copilot

A team can have one or both integration types below. Check which integrations are connected first and read the `GITHUB_COPILOT` entry: its integration types tell you which data exists. Treat an integration that could not be verified as unknown and probe it (the `VENDOR_GITHUB_APP` probe is `count(max_over_time(github_copilot_org_daily_active_users[10d]))`). `NATIVE_OTLP` is marked automatically when spans arrive with `service.name` `github-copilot`. Spans exported under a renamed service (`OTEL_SERVICE_NAME`) are not marked, so only when the user says Copilot telemetry uses a custom service name, run a count over the span base filter below to check.

## Integration types

| Type | Setup | Data it provides | Cost fidelity | Notable gaps |
|---|---|---|---|---|
| `NATIVE_OTLP` | Copilot CLI's own OTLP export to Coralogix | Spans (`invoke_agent`, `chat`, `execute_tool`): sessions, tokens, models, tools, repos/org, per-user email, transcripts | **Non-USD units only**: `github.copilot.nano_aiu` (AI Units) and `github.copilot.cost` (premium-request count, usually 0) | No USD, no seats/teams, no DAU/WAU/MAU, no IDE/feature/language, no LoC or PRs. CLI only, no IDE usage |
| `VENDOR_GITHUB_APP` | GitHub App / collector polling GitHub's org, user and billing APIs | Daily `github_copilot_*` gauges: billing (net/gross/discount by SKU), seats/teams, active users, interactions by feature/IDE/language/model, LoC, PRs, CLI token/session counts | **Billed USD** from `github_copilot_billing_*` only (net = post-discount) | No repos, no per-session detail, no tool calls, no transcripts. Daily granularity with API lag. Tokens/sessions are CLI-only totals |

When `VENDOR_GITHUB_APP` is connected, cost and usage come from its metrics (net cost, in USD) and spans only supplement per-user, repo and session data. Without it, everything comes from spans and cost is premium requests or AI Units, not dollars.

**Answering by integration:**
- **Both**: take USD, seats, adoption, IDE/feature/language, LoC and PRs from the GitHub App metrics; take repos, sessions, tools, transcripts and per-user tokens from spans. Join users on email.
- **`NATIVE_OTLP` only**: report cost as AI Units or premium requests and say so. Do not convert to dollars; if the user asks for USD, say billed USD needs the GitHub App integration. Seat or adoption questions cannot be answered; offer active span users (distinct `user.email`) as a proxy and label it as such.
- **`VENDOR_GITHUB_APP` only**: cost answers are real billed USD. Repo, session, tool and transcript questions cannot be answered; say they need the Copilot CLI OTLP export. Per-user detail is limited to `user_login`/`user_email` labels.
- **Neither**: say no GitHub Copilot data is integrated and that GitHub Copilot can be connected in AI Center.

## Data sources

| Signal | Identifier | What it holds |
|---|---|---|
| Spans (`NATIVE_OTLP`) | `source spans \| union (source default/ai.raw.github.copilot.cli.spans) \| filter $l.serviceName == 'github-copilot' \|\| tags['otel.scope.name'] == 'github.copilot'` | Matches either identifier because each one can be overridden separately (`OTEL_SERVICE_NAME`, `COPILOT_OTEL_SOURCE_NAME`) |
| ↳ `invoke_agent` span | `tags['gen_ai.operation.name'] == 'invoke_agent'` | Root span per user turn. Holds rolled-up tokens, cost units, session, repo, org, user, and prompt/answer messages. **Use it for all sums.** |
| ↳ `chat` span | `tags['gen_ai.operation.name'] == 'chat'` | One per LLM API call. Holds duration, `gen_ai.response.model`, and message count per session |
| ↳ `execute_tool` span | `tags['gen_ai.operation.name'] == 'execute_tool'` | One per tool call (`gen_ai.tool.name`) |
| Metrics (`VENDOR_GITHUB_APP`) | `github_copilot_org_*`, `github_copilot_user_*`, `github_copilot_billing_*` | Daily gauges from the GitHub API: billing USD, seats/teams, DAU/WAU/MAU, interactions, LoC, PRs |
| Metrics (`NATIVE_OTLP`, CLI metric export) | `gen_ai_client_token_usage__token__sum`, `gen_ai_client_operation_duration_s_{sum,count}`, `github_copilot_tool_call_count__call__total` (`service_name="github-copilot"`) | Each CLI process starts a new stream, so `increase()` can undercount. Use spans instead. |

CLI spans that carry the source marker are in `default/ai.raw.github.copilot.cli.spans`, the others in `spans`. The dataset is restricted by default and is often missing: when the union fails with `source does not exist`, run the query on `source spans` alone and follow datasets.md. No figure here uses logs. The old `copilot_cli_session_repo_info` gauge and `copilot_cli.*` prompt logs have been replaced by native span attributes.

## GitHub App metrics (`VENDOR_GITHUB_APP`)

Labels: `organization`, `user_login`, `user_email`, `user_name`, `sku`, `unit_type`, `ide`, `feature`, `language`, `model`, `phase`, `team_slug`. Only the `*_by_model_feature` metrics carry `model`, so adding a `model` matcher to other metrics returns no series. Add `{organization="<org>"}` only when the user asks for one org.

| Family | Metrics | Read with |
|---|---|---|
| Billing (USD, by `sku`, `unit_type`) | `github_copilot_billing_net_amount` (post-discount, billed), `_gross_amount`, `_discount_amount`; quantities `_net_quantity`, `_gross_quantity`, `_discount_quantity`; `_price_per_unit` (a price, never summed) | `sum_over_time` (amounts and quantities) |
| Interactions (org and per user) | `github_copilot_{org,user}_user_initiated_interaction_count`, with `_by_feature`, `_by_ide`, `_by_model_feature` variants | `sum_over_time` |
| Code generation and acceptance | `github_copilot_{org,user}_code_generation_activity_count`, `_code_acceptance_activity_count`, with `_by_feature`, `_by_ide`, `_by_language_feature` (and generation `_by_model_feature`) variants | `sum_over_time` |
| Lines of code | `github_copilot_{org,user}_loc_added_sum`, `_loc_deleted_sum`, `_loc_suggested_to_add_sum`, `_loc_suggested_to_delete_sum`, with `_by_feature`, `_by_ide`, `_by_language_feature` variants (`_loc_added_sum` also `_by_model_feature`) | `sum_over_time` |
| Pull requests (org) | `github_copilot_org_pull_requests_created`, `_reviewed`, `_merged`, `_created_by_copilot`, `_reviewed_by_copilot`, `_merged_created_by_copilot`, `_merged_reviewed_by_copilot`, `_copilot_suggestions`, `_copilot_applied_suggestions` | `sum_over_time` |
| PR merge time (org) | `github_copilot_org_pull_requests_median_minutes_to_merge` (and `_copilot_reviewed`): a daily median per organization, minutes | `max_over_time`, per org |
| CLI (org and per user) | `github_copilot_{org,user}_cli_session_count`, `_cli_request_count`, `_cli_prompt_count`, `_cli_prompt_tokens_sum`, `_cli_output_tokens_sum`; `_cli_avg_tokens_per_request` (an average) | `sum_over_time` (counts), never sum the average |
| Active users (org) | `github_copilot_org_daily_active_users`, `_weekly_active_users`, `_monthly_active_users`, `_daily_active_cli_users`, `_daily_active_copilot_cloud_agent_users`, `_daily_active_copilot_code_review_users`, `_monthly_active_chat_users`, `_monthly_active_agent_users` | `max_over_time` (point-in-time gauges) |
| Seats | `github_copilot_user_team_membership` (roster: `team_slug` × `user_login`) | `max_over_time` |

**Query shape.** These are daily gauges: one sample per UTC day, written at the end of that day. `sum_over_time` in the table above means the window total below. Never use `increase()` on them. Window total, as an instant query at the window end (`<range>` = the window, minimum `1d`); `last_over_time` keeps one value per day, so a day with two samples is not counted twice:

```promql
sum by (<labels>) (sum_over_time(last_over_time(github_copilot_<metric>{<matchers>}[1d])[<range>:1d]))
```

Per day, as a range query at step `1d` from the window start: `sum by (<labels>) (last_over_time(github_copilot_<metric>{<matchers>}[1d] offset -1d)) or vector(0)`. The point at the start of day D then holds day D, and a day with no sample reads 0. Without the offset, the point at D holds day D - 1. Never add up the points of a range query yourself: one sample can show on two points. The product's daily charts also draw a point at the window end (the day after the window); leave it out and say so when asked to match the chart.

## Spans (`NATIVE_OTLP`)

Base filter for sums (`BASE`):
```
source spans
| union (source default/ai.raw.github.copilot.cli.spans)
| filter $l.serviceName == 'github-copilot' || tags['otel.scope.name'] == 'github.copilot'
| filter tags['gen_ai.operation.name'] == 'invoke_agent'
```
For tools use `execute_tool` and for LLM calls `chat` in the second filter. Fields (all on `invoke_agent` unless noted; numbers are stored as strings, cast with `:number`):
- User: `$d.process.tags['user.email']`, the real email resource attribute, present on every span. Do **not** use `tags['enduser.pseudo.id']`. It is a per-install hash, so several people on one machine collapse into one ID.
- Session: `tags['gen_ai.conversation.id']`
- Model: `tags['gen_ai.response.model']` on `chat` spans gives a session's models; `tags['gen_ai.request.model']` on `invoke_agent` is the requested model and can be empty
- Tokens: `tags['gen_ai.usage.input_tokens']`, `tags['gen_ai.usage.output_tokens']`, `tags['gen_ai.usage.cache_read.input_tokens']` (no cache-creation attribute is emitted)
- Cost units: `tags['github.copilot.cost']` (a premium-request count, not USD, and 0 on current CLI builds) and `tags['github.copilot.nano_aiu']` (divide by 1e9 to get AI Units)
- Repo/org: `tags['github.copilot.git.repository']`, `tags['github.copilot.github.org']`
- Transcript: `tags['gen_ai.input.messages']`, `tags['gen_ai.output.messages']` (only present when `OTEL_INSTRUMENTATION_GENAI_CAPTURE_MESSAGE_CONTENT=true`)
- Tool: `tags['gen_ai.tool.name']` (execute_tool). Do not filter `execute_tool` spans by `user.email` unless a sample shows the attribute is present.
- Duration: `$m.duration` is in µs, so divide by 1000 for ms. `$m.timestamp` is in ns.
- Filters: `$l.applicationName`, `$l.subsystemName`

## Definitions

- **Billed cost**: `github_copilot_billing_net_amount` (USD, post-discount), the only source of dollars; by `sku` for the split. Gross and discount are the pre-discount amount and the discount.
- **Span cost**: AI Units = sum of `github.copilot.nano_aiu` ÷ 1e9 over `invoke_agent`. Premium requests = sum of `github.copilot.cost`. Two separate units, neither is USD.
- **Tokens** (spans): input, output and cache read summed over `invoke_agent`; total tokens = input + output. Cache hit rate = cacheRead ÷ (cacheRead + input). GitHub App tokens (`_cli_prompt_tokens_sum`, `_cli_output_tokens_sum`) cover the CLI only.
- **Session**: one `gen_ai.conversation.id`. Message count, models (`gen_ai.response.model`) and start time (the earliest `chat` span) of a session come from its `chat` spans; its tokens, cost, repo and user (the first non-empty `user.email`) from its `invoke_agent` spans. A session list ranks by AI Units, then tokens. Time in LLM calls = the `chat` span durations. GitHub App `_cli_session_count` is a CLI count with no id.
- **Repository**: per-repo tokens come straight from `invoke_agent` spans by repo. Per-repo AI Units split each session's AIU evenly across the repos it touched. A repo's users count only sessions with `user.email`; a user's share = their AIU ÷ the AIU of all identified users in that repo, not ÷ the repo total.
- **Acceptance rate** = `code_acceptance_activity_count` ÷ `code_generation_activity_count`, org-wide from the `github_copilot_org_` pair; the `github_copilot_user_` pair only per user or under a user filter (summed over users it can fall short of the org series). PR suggestion apply rate = `pull_requests_copilot_applied_suggestions` ÷ `pull_requests_copilot_suggestions`.
- **Lines**: `loc_added_sum` are lines accepted into the editor; `loc_suggested_to_add_sum` are lines suggested. By language (`_by_language_feature` by `language`): rank every `language` value as GitHub reports it, markup, data and config formats included, even when the question says programming language; never drop a value you judge is not a programming language.
- **Requests** of a user or an IDE = `user_initiated_interaction_count` (`_by_ide` for IDEs). `_cli_request_count` counts CLI requests only.
- **Pull requests** (org): PRs created = `pull_requests_created_by_copilot` (the coding agent's PRs); PRs merged = `pull_requests_merged`, every merged PR in the org. All PRs created and merged in the GitHub organization in a period (no agent, ticket or cost in the question) = the window totals of `github_copilot_org_pull_requests_created` and `_merged` (`sum(sum_over_time(last_over_time(<metric>[1d])[<window>:1d]))` at the window end); their merge ratio = merged total ÷ created total, a ratio of two window totals, not a per-PR cohort.
- **Zero rows and ties**: per-user, per-IDE and per-model series exist for every seat or label even at 0, and the product's lists and top-N keep them: a top 5 can end in zero rows, the top IDE can be one at 0, a user's models are every `model` series they have. A chart whose values are all 0 shows nothing. When the right series are all 0, the answer is 0: never switch to another metric. A top-N cut inside a tie is arbitrary in the product (`topk`): list the tied rows.
- **Median minutes to merge**: a daily median per organization. `max_over_time` gives each org's slowest day; for the trend run it as a range query per `organization`. Medians cannot be summed or averaged across orgs or days; report them per org.
- **Active users**: the org gauges, aggregated with `max_over_time`, give each org's peak day in the window, summed across orgs. Call it peak daily (or weekly/monthly) active users, never distinct users in the window. Distinct users in the window, also when the question says active or actively used, = the Copilot user rows of cross-agent.md (every login with a per-user series in the window, even at 0; a count above 0 is at most a side note). Only a per-agent people count across agents uses cross-agent.md People's activity rule instead.
- **Seats and idle seats**: the roster is `github_copilot_user_team_membership`. Idle seats = roster logins with no interactions in the window; a login missing from the activity data counts as 0. Seat price = `net_amount` ÷ `net_quantity` over the seat SKUs (`sku` matching `seat|licen|business|enterprise`). Idle seats × seat price is an estimate of unused spend.
- **Users**: show each GitHub App user as `user_email` when that label is set, otherwise as `<user_login> (<user_name>)`.
- **The team** in a question is the Coralogix team whose data you query: use all of it. `team_slug` is only the seat roster; filter by a GitHub team only when the user names one as a GitHub team.
- **Work type**: no classification. The nearest proxies are interactions by `feature` (chat, completions, agent mode, the CLI), by `ide`, lines by `language`, and for span-only teams the tool distribution.

## Caveats

- **Do not mix currencies.** `github_copilot_billing_*` (GitHub App) values are billed USD. Span `nano_aiu` is AI Units and span `github.copilot.cost` is a premium-request count. Neither span value is USD, so never add them to billing amounts or present them as dollars. A dollar figure derived from spans alone (for example AIU × a list price) is an estimate at best; label it so, or decline. Report AIU as AI Units, never $. Premium requests (`github.copilot.cost`) are a separate unit: never add them to AIU.
- **User identity differs by source.** Spans use `user.email`. GitHub App metrics use `user_login` and sometimes `user_email`. Join the two on email when possible. Spans without `user.email` are unattributed, so do not fall back to `enduser.pseudo.id`. Teams with only `VENDOR_GITHUB_APP` plus partial spans may have no `user.email` on spans at all, which leaves per-user span queries empty while repo and session queries still work.
- Sum tokens and cost from `invoke_agent` only. Summing `chat` spans double-counts retries.
- GitHub App metrics are daily and lag GitHub's API. For windows under 1d, use spans or say the data is daily.
- GitHub App token and session metrics cover the **CLI only**. IDE use appears only in the interaction, LoC, and feature metrics.
- If content capture is off, `gen_ai.input.messages` and `gen_ai.output.messages` are absent, so no transcript is available.
