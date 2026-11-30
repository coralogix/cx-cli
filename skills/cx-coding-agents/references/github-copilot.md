# GitHub Copilot

A team can have one or both integration types below. Check which integrations are connected first and read the `GITHUB_COPILOT` entry: its integration types tell you which data exists. Treat an integration that could not be verified as unknown and probe it (the `VENDOR_GITHUB_APP` probe is `count(max_over_time(github_copilot_org_daily_active_users[10d]))`). `NATIVE_OTLP` is marked automatically when spans arrive with `service.name` `github-copilot`. Spans exported under a renamed service (`OTEL_SERVICE_NAME`) are not marked, so only when the user says Copilot telemetry uses a custom service name, run the span `BASE` query below to check.

## Integration types

| Type | Setup | Data it provides | Cost fidelity | Notable gaps |
|---|---|---|---|---|
| `NATIVE_OTLP` | Copilot CLI's own OTLP export to Coralogix | Spans (`invoke_agent`, `chat`, `execute_tool`): sessions, tokens, models, tools, repos/org, per-user email, transcripts | **Non-USD units only**: `github.copilot.nano_aiu` (AI Units) and `github.copilot.cost` (premium-request count, usually 0) | No USD, no seats/teams, no DAU/WAU/MAU, no IDE/feature/language, no LoC or PRs. CLI only, no IDE usage |
| `VENDOR_GITHUB_APP` | GitHub App / collector polling GitHub's org, user and billing APIs | Daily `github_copilot_*` gauges: billing (net/gross/discount by SKU), seats/teams, active users, interactions by feature/IDE/language/model, LoC, PRs, CLI token/session counts | **Billed USD** from `github_copilot_billing_*` only (net = post-discount) | No repos, no per-session detail, no tool calls, no transcripts. Daily granularity with API lag. Tokens/sessions are CLI-only totals |

When `VENDOR_GITHUB_APP` is connected, cost, usage and insights come from its metrics (net cost, in USD) and spans only supplement per-user, repo and session data. Without it, everything comes from spans and cost is premium requests or AI Units, not dollars.

**Answering by integration:**
- **Both**: take USD, seats, adoption, IDE/feature/language, LoC and PRs from the GitHub App metrics; take repos, sessions, tools, transcripts and per-user tokens from spans. Join users on email.
- **`NATIVE_OTLP` only**: report cost as AI Units or premium requests and say so. Do not convert to dollars; if the user asks for USD, say billed USD needs the GitHub App integration. Seat or adoption questions cannot be answered; offer active span users (distinct `user.email`) as a proxy and label it as such.
- **`VENDOR_GITHUB_APP` only**: cost answers are real billed USD. Repo, session, tool and transcript questions cannot be answered; say they need the Copilot CLI OTLP export. Per-user detail is limited to `user_login`/`user_email` labels.
- **Neither**: say no GitHub Copilot data is integrated and that GitHub Copilot can be connected in AI Center.

## Data sources

| Signal | Identifier | What it holds |
|---|---|---|
| Spans (`NATIVE_OTLP`) | `source spans \| filter $l.serviceName == 'github-copilot' \|\| tags['otel.scope.name'] == 'github.copilot'` | Matches either identifier because each one can be overridden separately (`OTEL_SERVICE_NAME`, `COPILOT_OTEL_SOURCE_NAME`) |
| ↳ `invoke_agent` span | `tags['gen_ai.operation.name'] == 'invoke_agent'` | Root span per user turn. Holds rolled-up tokens, cost units, session, repo, org, user, and prompt/answer messages. **Use it for all sums.** |
| ↳ `chat` span | `tags['gen_ai.operation.name'] == 'chat'` | One per LLM API call. Holds duration, `gen_ai.response.model`, and message count per session |
| ↳ `execute_tool` span | `tags['gen_ai.operation.name'] == 'execute_tool'` | One per tool call (`gen_ai.tool.name`) |
| Metrics (`VENDOR_GITHUB_APP`) | `github_copilot_org_*`, `github_copilot_user_*`, `github_copilot_billing_*` | Daily gauges from the GitHub API: billing USD, seats/teams, DAU/WAU/MAU, interactions, LoC, PRs |
| Metrics (`NATIVE_OTLP`, CLI metric export) | `gen_ai_client_token_usage__token__sum`, `gen_ai_client_operation_duration_s_{sum,count}`, `github_copilot_tool_call_count__call__total` (`service_name="github-copilot"`) | Defined in code but **not used by AI Center**. Each CLI process starts a new stream, so `increase()` can undercount. Use spans instead. |

No logs and no custom DataPrime datasets are used. The old `copilot_cli_session_repo_info` gauge and `copilot_cli.*` prompt logs have been replaced by native span attributes.

## Key fields and labels

**Span fields** (all on `invoke_agent` unless noted):
- User: `$d.process.tags['user.email']`, the real email resource attribute, present on every span. Do **not** use `tags['enduser.pseudo.id']`. It is a per-install hash, so several people on one machine collapse into one ID.
- Session: `tags['gen_ai.conversation.id']`
- Model: `tags['gen_ai.request.model']` (invoke_agent), `tags['gen_ai.response.model']` (chat)
- Tokens: `tags['gen_ai.usage.input_tokens']`, `tags['gen_ai.usage.output_tokens']`, `tags['gen_ai.usage.cache_read.input_tokens']` (no cache-creation attribute is emitted)
- Cost units: `tags['github.copilot.cost']` (a premium-request count, not USD, and 0 on current CLI builds) and `tags['github.copilot.nano_aiu']` (divide by 1e9 to get AI Units)
- Repo/org: `tags['github.copilot.git.repository']`, `tags['github.copilot.github.org']`
- Transcript: `tags['gen_ai.input.messages']`, `tags['gen_ai.output.messages']` (only present when `OTEL_INSTRUMENTATION_GENAI_CAPTURE_MESSAGE_CONTENT=true`)
- Tool: `tags['gen_ai.tool.name']` (execute_tool)
- Duration: `$m.duration` is in µs, so divide by 1000 for ms. `$m.timestamp` is in ns.
- Filters: `$l.applicationName`, `$l.subsystemName`

**GitHub App metric labels (`VENDOR_GITHUB_APP`):** `organization`, `user_login`, `user_email`, `user_name`, `sku`, `unit_type`, `ide`, `feature`, `language`, `model`, `phase`, `team_slug`. Only the `*_by_model_feature` metrics carry `model`, so adding a `model` matcher to other metrics returns no series. Add `{organization="<org>"}` only when the user asks for one org.

**GitHub App query shape:** these are daily gauges. Use `sum_over_time(m[<range>])` for counts and amounts, and `max_over_time(m[<range>])` for point-in-time gauges such as active users and median minutes to merge. Never use `increase()` on them. Run totals as an instant query with the whole window as the range (minimum `1d`). For trends, run the plain gauge as a range query at a step of at least `1d`.

## Query recipes

The span recipes are DataPrime. `BASE` stands for:
```
source spans
| filter $l.serviceName == 'github-copilot' || tags['otel.scope.name'] == 'github.copilot'
| filter tags['gen_ai.operation.name'] == 'invoke_agent'
```
To filter a user, add `| filter $d.process.tags['user.email'] == '<email>'`. To filter a model, use `tags['gen_ai.request.model']`.

### Cost / billing breakdown
Billed USD (needs `VENDOR_GITHUB_APP`): this is the only source of dollars. Run each of these as an instant query:
```promql
sum(sum_over_time(github_copilot_billing_net_amount[30d]))
sum(sum_over_time(github_copilot_billing_gross_amount[30d]))
sum(sum_over_time(github_copilot_billing_discount_amount[30d]))
sum by (sku) (sum_over_time(github_copilot_billing_net_amount[30d]))
sum by (sku) (sum_over_time(github_copilot_billing_net_quantity[30d]))
```
For a trend, run `sum(github_copilot_billing_net_amount) or vector(0)` as a range query with a step of at least 1d.

Span cost (needs `NATIVE_OTLP`) is in AI Units (AIU), not USD. Here it is by model:
```
BASE
| create model from tags['gen_ai.request.model']
| filter model != null
| create cost from tags['github.copilot.nano_aiu']:number / 1000000000
| groupby model aggregate sum(cost) as totalAiu
| sort by totalAiu desc
```
The legacy span cost uses the same query with `create cost from tags['github.copilot.cost']:number`. It counts premium requests and usually reads 0. For the over-time version, use `groupby roundTime($m.timestamp, 1d) as Time aggregate sum(cost) as cost`.

### Tokens breakdown (needs `NATIVE_OTLP`)
```
BASE
| create input from tags['gen_ai.usage.input_tokens']:number
| create output from tags['gen_ai.usage.output_tokens']:number
| create cacheRead from tags['gen_ai.usage.cache_read.input_tokens']:number
| aggregate sum(input) as inputTokens, sum(output) as outputTokens, sum(cacheRead) as cacheReadTokens
| create totalTokens from inputTokens + outputTokens
```
Cache hit rate is `cacheRead / (cacheRead + input)`. For a time series, group by `roundTime($m.timestamp, 1d)`. `VENDOR_GITHUB_APP` equivalent (CLI only):
```promql
sum(sum_over_time(github_copilot_org_cli_prompt_tokens_sum[30d]))
sum(sum_over_time(github_copilot_org_cli_output_tokens_sum[30d]))
```

### Work-type / activity distribution (needs `VENDOR_GITHUB_APP`)
```promql
topk(8, sum by (feature) (sum_over_time(github_copilot_org_user_initiated_interaction_count_by_feature[30d])))
topk(8, sum by (ide) (sum_over_time(github_copilot_org_user_initiated_interaction_count_by_ide[30d])))
topk(8, sum by (language) (sum_over_time(github_copilot_org_loc_added_sum_by_language_feature[30d])))
sum(sum_over_time(github_copilot_org_user_initiated_interaction_count[30d]))
sum(sum_over_time(github_copilot_org_cli_request_count[30d]))
```
These count feature use (for example chat, completions, agent mode, or the CLI), IDE use, and language. For span-only tenants, use the tool distribution below.

### Top users
From spans (needs `NATIVE_OTLP`), keyed by email:
```
BASE
| create user from $d.process.tags['user.email']
| filter user != null
| create cost from tags['github.copilot.nano_aiu']:number / 1000000000
| create input from tags['gen_ai.usage.input_tokens']:number
| create output from tags['gen_ai.usage.output_tokens']:number
| create conversation_id from tags['gen_ai.conversation.id']
| groupby user aggregate sum(cost) as aiu, sum(input) as inputTokens, sum(output) as outputTokens, approx_count_distinct(conversation_id) as sessions
| create totalTokens from inputTokens + outputTokens
| sort by totalTokens desc | limit 10
```
From the GitHub App metrics (needs `VENDOR_GITHUB_APP`), keyed by `user_login`. Here are interactions per user:
```promql
topk(10, sum by (user_login, user_email, user_name) (sum_over_time(github_copilot_user_user_initiated_interaction_count[30d])))
```
Other per-user metrics work the same way: `github_copilot_user_cli_session_count`, `github_copilot_user_cli_prompt_tokens_sum`, `github_copilot_user_cli_output_tokens_sum`, `github_copilot_user_loc_added_sum`, `github_copilot_user_code_acceptance_activity_count`, and `github_copilot_user_code_generation_activity_count`. Show each user as `user_email` when that label is set, otherwise as `<user_login> (<user_name>)`.

### Top repositories (needs `NATIVE_OTLP`)
```
BASE
| create repo from tags['github.copilot.git.repository']
| create inp from tags['gen_ai.usage.input_tokens']:number
| create out from tags['gen_ai.usage.output_tokens']:number
| filter repo != null
| groupby repo aggregate sum(inp) as inputTokens, sum(out) as outputTokens
| create tokens from inputTokens + outputTokens
| sort by tokens desc
```
To rank repos by cost, add `create cost from tags['github.copilot.nano_aiu']:number / 1000000000` and `sum(cost)`. Each span carries both its repo and its usage, so no apportioning is needed. `tags['github.copilot.github.org']` gives the GitHub org.

### Models (spans need `NATIVE_OTLP`)
```
BASE
| create model from tags['gen_ai.request.model']
| create conversation_id from tags['gen_ai.conversation.id']
| create input from tags['gen_ai.usage.input_tokens']:number
| create output from tags['gen_ai.usage.output_tokens']:number
| filter model != null
| groupby model aggregate sum(input) as totalInput, sum(output) as totalOutput, approx_count_distinct(conversation_id) as sessions
| create totalTokens from totalInput + totalOutput
| sort by totalTokens desc
```
`VENDOR_GITHUB_APP`, by interactions (the only GitHub App metric with a `model` label):
```promql
topk(10, sum by (model) (sum_over_time(github_copilot_org_user_initiated_interaction_count_by_model_feature[30d])))
```

### Sessions (needs `NATIVE_OTLP`)
Count:
```
BASE
| create conversation_id from tags['gen_ai.conversation.id']
| filter conversation_id != null
| aggregate approx_count_distinct(conversation_id) as totalSessions
```
For a CLI session count from `VENDOR_GITHUB_APP`, use `sum(sum_over_time(github_copilot_org_cli_session_count[30d]))`. For session detail (message count, models, start), use `chat` spans:
```
source spans
| filter $l.serviceName == 'github-copilot' || tags['otel.scope.name'] == 'github.copilot'
| filter tags['gen_ai.operation.name'] == 'chat'
| create sessionId from tags['gen_ai.conversation.id']
| create model from tags['gen_ai.response.model']
| create ts_ms from $m.timestamp:number / 1000000
| filter sessionId != null
| groupby sessionId aggregate count() as messageCount, collect(model) as models, min(ts_ms) as startTimeMs
```
Join this to tokens, cost, repo, and user per session by grouping `BASE` on `tags['gen_ai.conversation.id']`. For the transcript of one session, use `BASE | filter tags['gen_ai.conversation.id'] == '<id>' | create input from tags['gen_ai.input.messages'] | create output from tags['gen_ai.output.messages'] | create ts from $m.timestamp:number / 1000 | sort by ts asc | choose input, output, ts`. For time spent in LLM calls, use `chat` spans: `create dur_ms from $m.duration:number / 1000 | aggregate sum(dur_ms), avg(dur_ms), count()`.

### Tools (needs `NATIVE_OTLP`)
```
source spans
| filter $l.serviceName == 'github-copilot' || tags['otel.scope.name'] == 'github.copilot'
| filter tags['gen_ai.operation.name'] == 'execute_tool'
| create tool_name from tags['gen_ai.tool.name']
| filter tool_name != null
| countby tool_name into tool_count desc
| limit 10
```
Do not filter `execute_tool` spans by `user.email` unless a sample shows the attribute is present.

### Code impact (needs `VENDOR_GITHUB_APP`)
```promql
sum(sum_over_time(github_copilot_org_loc_added_sum_by_language_feature[30d]))
sum(sum_over_time(github_copilot_org_loc_deleted_sum_by_language_feature[30d]))
sum(sum_over_time(github_copilot_org_loc_suggested_to_add_sum[30d]))
sum(sum_over_time(github_copilot_org_code_generation_activity_count[30d]))
sum(sum_over_time(github_copilot_org_code_acceptance_activity_count[30d]))
sum(sum_over_time(github_copilot_org_pull_requests_created[30d]))          # also _reviewed, _merged,
sum(sum_over_time(github_copilot_org_pull_requests_created_by_copilot[30d])) # _reviewed_by_copilot
sum(sum_over_time(github_copilot_org_pull_requests_copilot_applied_suggestions[30d]))
  / sum(sum_over_time(github_copilot_org_pull_requests_copilot_suggestions[30d]))
sum(max_over_time(github_copilot_org_pull_requests_median_minutes_to_merge[30d]))
```

### Seats / adoption insights (needs `VENDOR_GITHUB_APP`)
Active users are point-in-time gauges, so aggregate them with `max_over_time`. This gives each org's peak day in the window, summed across orgs. Call it peak daily (or weekly/monthly) active users, never distinct users in the window:
```promql
sum(max_over_time(github_copilot_org_daily_active_users[30d]))   # also _weekly_, _monthly_active_users
sum(max_over_time(github_copilot_org_daily_active_cli_users[30d]))
sum(max_over_time(github_copilot_org_daily_active_copilot_cloud_agent_users[30d]))
sum(max_over_time(github_copilot_org_daily_active_copilot_code_review_users[30d]))
```
Distinct users active in the window (any interaction, per user, across orgs):
```promql
count(sum by (user_login) (sum_over_time(github_copilot_user_user_initiated_interaction_count[30d])) > 0)
```
Seat roster and activity:
```promql
max_over_time(github_copilot_user_team_membership[30d])                 # roster: team_slug × user_login
sum by (user_login) (sum_over_time(github_copilot_user_user_initiated_interaction_count[7d]))
max by (user_login, user_email) (max_over_time(github_copilot_user_user_initiated_interaction_count{user_email!=""}[30d]))
```
AI Center derives these insights with these thresholds.
- **Unused seats**: more than 30% of roster logins have fewer than 10 interactions in 7d. A login missing from the activity data counts as 0. Savings = idle count × seat price, where seat price = `net_amount / net_quantity` over SKUs matching `seat|licen|business|enterprise`, falling back to $19 if the result is outside $1–200. Present it as an estimate ("could save approximately").
- **Dormant teams**: more than 70% of a team's members have fewer than 10 interactions.
- **Expensive model concentration**: premium models (`fable|opus|sonnet|codex|gpt-5|gemini.*pro`, excluding `nano|mini|haiku|flash|gpt-4.1|gpt-4o|auto`) make up more than 50% of interactions by model.
- **Code reviewer ROI**: the applied/suggestions ratio is below 20%, with at least 20 suggestions.
- **Low discount**: discount/gross is below 5% while gross is above $50.
- **Token burn concentration**: users whose tokens are at least 10× the per-user average.
- **Heavy session**: sessions whose tokens are more than 10× the per-session average (spans).
- **Unmanaged repo spend** (`NATIVE_OTLP`): more than 10% of span AIU comes from repos outside the configured org repos.

## Caveats

- **Do not mix currencies.** `github_copilot_billing_*` (GitHub App) values are billed USD. Span `nano_aiu` is AI Units and span `github.copilot.cost` is a premium-request count. Neither span value is USD, so never add them to billing amounts or present them as dollars. A dollar figure derived from spans alone (for example AIU × a list price) is an estimate at best; label it so, or decline. Call AIU "Copilot AIU (Premium Requests)"; keep the unit name, not a $ sign.
- **User identity differs by source.** Spans use `user.email`. GitHub App metrics use `user_login` and sometimes `user_email`. Join the two on email when possible. Spans without `user.email` are unattributed, so do not fall back to `enduser.pseudo.id`. Teams with only `VENDOR_GITHUB_APP` plus partial spans may have no `user.email` on spans at all, which leaves per-user span queries empty while repo and session queries still work.
- Sum tokens and cost from `invoke_agent` only. Summing `chat` spans double-counts retries.
- GitHub App metrics are daily and lag GitHub's API. For windows under 1d, use spans or say the data is daily.
- GitHub App token and session metrics cover the **CLI only**. IDE use appears only in the interaction, LoC, and feature metrics.
- If content capture is off, `gen_ai.input.messages` and `gen_ai.output.messages` are absent, so no transcript is available.
