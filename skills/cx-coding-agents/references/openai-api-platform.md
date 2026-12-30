# OpenAI API Platform

This is the org's **api.openai.com** usage: apps and services calling the OpenAI API with project API keys. It is **not** Codex and not the ChatGPT workspace (codex.md, chatgpt.md). Never mix its numbers with Codex or ChatGPT numbers.

## Integration types

Check which integrations are connected first. Both products come from the same admin-key poller, so they usually appear together.

| Product / type | Set up by | Data it provides | Cost fidelity | Notable gaps |
|---|---|---|---|---|
| `API_PLATFORM` / `VENDOR_ADMIN_API` | OpenAI admin key polling the Administration APIs (Usage + Costs). Probe: `sum(last_over_time(openai_administration_cost_usd[7d])) > 0` | Daily `openai_administration_cost_*` (Costs API: USD and billed quantity per line item × project × API key × user) and `openai_administration_usage_*` (Usage API: requests, and only part of the tokens, per model × project × user × API key × service tier), spend limits and alert thresholds | **Charged spend.** `cost_usd` is OpenAI's Costs API `amount.value`: charged spend over the range, actual billed dollars. By project, line item, API key and user | No `model` label on cost (use `line_item`), no sessions, prompts, repos or developers. Images, vector stores and code interpreter usage are not published |
| `API_PLATFORM_COMPLIANCE` / `VENDOR_ADMIN_API` | Same admin key, directory/governance endpoints. Probe: `(count(last_over_time(openai_administration_project_api_key_info[7d])) > 0) or (count(last_over_time(openai_administration_admin_key_info[7d])) > 0)` | `*_info` directory series (users, projects, project API keys, service accounts, admin keys, invites, members, RBAC), rate limits, model allow-list flags, hosted-tool flags, data retention, mTLS flag, audit event counts | None (no money) | No key last-used, no creation dates, no key suffix, no revoked/disabled state, no audit records (counts only), no certificate roster, no allow-list contents, no permission counts |

### Answering by integration
- An integration that could not be verified means its probe failed: say the data may be missing, not that it is zero.
- **`API_PLATFORM` only**: cost, tokens, requests, models, projects, keys-by-usage and spend limits. Key ownership, rate limits and governance need the compliance product.
- **`API_PLATFORM_COMPLIANCE` only**: who holds which keys, projects, roles, rate limits, retention and mTLS posture. No cost or usage: say spend needs `API_PLATFORM`.
- **Both**: join usage to keys on `api_key_id`, and to projects on `project_id`.
- **Neither**: say no OpenAI API Platform data is integrated and that it needs an OpenAI admin key connected in AI Center.

The records behind these metrics (audit events, keys, roles, rate limits) are in `default/ai.raw.openai.admin_logs`, restricted by default: use it for a question about a single record, never for a total (datasets.md).

## Metrics

All series are prefixed `openai_administration_`. All are gauges with the UTC day on a `date` label (`YYYY-MM-DD`). Completions usage is written **once per minute of traffic**, each sample holding that minute's amount; everything else is written **once per day**.

| Family | Metrics (unit) | Labels |
|---|---|---|
| Cost (`API_PLATFORM`) | `cost_usd` (USD charged), `cost_quantity` (billed quantity in `unit`: **the only complete token count**) | `line_item` (e.g. `gpt-4o-2024-08-06, cached input`; format under Definitions), `project_id`, `project_name`, `api_key_id`, `user_id`, `date`; `cost_quantity` adds `unit` |
| Completions usage (`API_PLATFORM`) | `usage_requests` (requests). Only for cache hit rate and `service_tier` splits, never for a token figure, since they miss most tokens: `usage_input_tokens`, `usage_input_uncached_tokens`, `usage_input_cached_tokens`, `usage_input_cache_write_tokens`, `usage_input_{text,audio,image}_tokens`, `usage_input_cached_{text,audio,image}_tokens`, `usage_output_tokens`, `usage_output_{text,audio,image}_tokens` (tokens) | `model`, `project_id`, `user_id`, `api_key_id`, `service_tier`, `date` |
| Other usage families (`API_PLATFORM`) | `usage_embeddings_tokens` / `_model_requests`, `usage_audio_speeches_characters` / `_model_requests`, `usage_audio_transcriptions_seconds` / `_model_requests`, `usage_moderations_tokens` / `_model_requests`, `usage_web_search_requests`, `usage_web_search_model_requests`, `usage_file_search_requests` | same as completions |
| Spend limits (`API_PLATFORM`) | `spend_limit_configured` (org, flag), `project_spend_limit_configured` (flag), `project_spend_limit_enforcing` (flag), `project_spend_limit_usd` (USD), `spend_alert_threshold_usd` (USD) | `project_id` (absent on org rows), `has_recipients` |
| Directory (`*_info`, value 1) | `org_user_info`, `project_info`, `project_api_key_info`, `project_service_account_info`, `admin_key_info`, `org_invite_info`, `project_member_info` | users: `user_id`, `email`, `name`, `role`; projects: `project_id`, `name`, `status`; keys: `api_key_id`, `name`, `project_id`, `owner_type`, `owner_email`, `owner_name`; service accounts: `user_id`, `name`, `project_id`, `role`; admin keys: `admin_key_id`, `name`; invites: `invite_id`, `email`, `role`, `status` |
| Rate limits | `rate_limit_configured` (flag), `rate_limit_tokens_per_minute`, `_requests_per_minute`, `_images_per_minute`, `_batch_input_tokens_per_day` | `project_id`, `model` |
| Governance | `model_permissions_configured` (flag), `hosted_tool_enabled` (flag), `data_retention_info`, `org_mtls_enabled` (flag) | `project_id`; `tool`; retention: `scope` (`org`/project), `type` (`organization_default` = standard, else custom) |
| RBAC (`*_info`) | `org_role_info`, `project_role_info`, `user_role_info`, `project_user_role_info`, `group_role_info`, `project_group_info` | `role_id`, `name`/`role_name`, `user_id`, `group_id`, `group_name`, `project_id`, `scope` |
| Audit | `audit_events_type_total` (event count per day; a gauge despite the name) | `event_type`, `date` |

## How to read

Never `increase` or `rate`. The function depends on how often the series is written:

```promql
sum by (<labels>) (sum_over_time(openai_administration_<completions usage metric>{<matchers>}[<N>d]))
sum by (<labels>) (last_over_time(openai_administration_<cost or other usage family metric>{date=~"<days>",<matchers>}[<L>h]))
sum by (<labels>) (last_over_time(openai_administration_<any other metric>{<matchers>}[<N>d]))
```

- **Completions usage** (requests, `service_tier` and cache hit rate only; for tokens read `cost_quantity`): `sum_over_time`, an instant query at the window end with `<N>` in whole days (minimum 1). `last_over_time` keeps only the last minute of each day.
- **Cost and the other usage families** (embeddings, audio, moderations, web and file search): a day can arrive days late, so pin the asked `date` values and run at now, with `<L>` = the hours from the first asked day to now plus 48, computed in code. The pinned days already limit the read, so too long is harmless, while too short silently drops the first days: check that every asked day came back before you say a day has no data. Leave out today (still open) when the range has other days.
- **Everything else**: `last_over_time` at the window end, no `date` matcher.
- Per day: add `date` to the `by`. The period before: the same read over its own days.

Group by only labels the metric has: cost has `line_item`, project, `api_key_id` and `user_id`, usage has `model`, `api_key_id`, `user_id` and `service_tier`. Flags, limits and `*_info` series are read the same way, without `sum` when you need the per-row values.

## Definitions

- **Spend**: `cost_usd`, charged dollars. A `line_item` is `[<mode> | ]<model>[, <kind>]`: a speed prefix such as `fast mode | ` is optional, and some items have no kind (embeddings). Model = the text before the first `, `, with any `<mode> | ` prefix kept: `fast mode | <model>` is a row of its own, never merged into `<model>`. Sum by it for cost per model and its share. Filter one model with `line_item=~"<model>(, .*)?"`; in a model with a mode, escape the pipe: `line_item=~"fast mode \\| <model>(, .*)?"`. Tool line items (`web search tool calls`) have no model.
- **Per-key or per-user dollars**: billed, `cost_usd` by `api_key_id` or `user_id`. Rows without the label are spend OpenAI ties to no key or user: show them as unattributed.
- **Tokens** (total, per day, model, key or project): the billed count, `cost_quantity{unit="tokens"}` read like cost, by `line_item`. The kind after the first `, ` decides (a `, long context` suffix changes nothing). **Input tokens = `input` + `cached input` + every `cache writes` kind** (the `input` kind alone is only the uncached part, often under 1%); cached input = `cached input`, a part of that input; output = `output`; a model with no kind (embeddings) is all input; other kinds are left out. So are tool line items: `web search tool calls` carries `unit="tokens"` but counts calls. Usage is read before OpenAI finishes counting each minute, so its token sums come out several times too low, and a model or key can be billed with no usage at all: never answer tokens from it, also when the question says "usage" or asks for tokens and requests together (tokens from billing, requests from usage, joined by model or key), and never add the two.
- **Requests** (total, per model or per key): `usage_requests` plus the `*_model_requests` of embeddings, moderations, audio speeches and audio transcriptions, with two different functions: `sum_over_time` for `usage_requests`, `last_over_time` with pinned days, like cost, for every `*_model_requests` (written once per day: summing the samples counts a day twice, and an unpinned window adds the day before it). Web search and file search are tool calls inside a request: never add them. The count is a minimum, so say so; a model or key that is billed but has no usage has an unknown count, not 0.
- **List cost** (only when asked for list prices): billed tokens per `line_item` × OpenAI's list price for that model, mode and kind **on the day of the traffic**. Prices change, and today's price page does not hold for a past window: always read the billed rate per `line_item` and `date` first (`cost_usd` ÷ `cost_quantity`), and on days where it differs from today's price use the billed rate and call it that, not the list price (a discount makes them differ too). Web search is priced per call. A model whose price you cannot confirm is unpriced, not $0.
- **Feature usage** (one row per family, window total, read as above): requests = the family's `*_model_requests`; amount = `usage_embeddings_tokens` and `usage_moderations_tokens` (tokens), `usage_audio_speeches_characters`, `usage_audio_transcriptions_seconds`. Web search and file search calls = `usage_web_search_requests` and `usage_file_search_requests`. Images has no metric. A 0 or missing family is no data, not zero use.
- **Cache hit rate**: `usage_input_cached_tokens` ÷ `usage_input_tokens` (cached is a subset of input).
- **Keys used in the window**: keys with a billed quantity above 0 (`cost_quantity` by `api_key_id`, read like cost) or any usage metric above 0 in the window: usage alone misses keys. "Active" and "sent at least one request" are this same count: a billed key did send requests, so lead with it. Names and owners come from `project_api_key_info`. Neither means no traffic seen in the window; there is no last-used timestamp, so never call a key "idle", "never used" or revoked.
- **Key owner**: `owner_type` is `user` (owner shown by `owner_email`) or `service_account` (shown by `owner_name`). Admin keys are org-wide with no owner or project. Resolve users from `org_user_info` on `user_id`.
- **Spend limit**: per project, `project_spend_limit_configured`, `project_spend_limit_usd` and `project_spend_limit_enforcing`; the org has only `spend_limit_configured` (no amount, no enforcing flag). Unconfigured = no ceiling, never $0.
- **Rate limit**: one row per `(project_id, model)`. `rate_limit_configured = 0` means the platform default (never set). A value of `2147483647` (int32 max) is OpenAI's "unlimited" sentinel: report it as unset, not as a cap.
- **Model access**: `model_permissions_configured = 0` means no allow-list: the project can call any model. The allowed models themselves are not published. `hosted_tool_enabled{tool=...}` is per project.
- **mTLS**: `org_mtls_enabled` with no sample = not reported, not "off".
- **Audit**: counts by `event_type` only; who did what is not available.

## Caveats
- Never present dollars computed from tokens as billed.
- Data is daily (UTC, `date` label). A window shorter than a day still reads a whole day.
- Cost has no `model` or `service_tier` label (filter models via `line_item`); `service_tier` exists only on usage. Never add `cost_quantity` across different `unit` values.
- Org-scope rows (org spend limit, org retention, admin keys) carry no `project_id`, so a project filter hides them.
- Directory series have no creation, last-used or revocation data; a revoked key is indistinguishable from an unused one.
- No developers, sessions, prompts, responses, repos or code impact: this plane only sees API traffic by key, project and org user.
- Rate-limit axes not configured are absent; `audio_megabytes_per_minute` and `requests_per_day` are not published.
