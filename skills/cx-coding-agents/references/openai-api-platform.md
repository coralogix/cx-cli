# OpenAI API Platform

This is the org's **api.openai.com** usage: apps and services calling the OpenAI API with project API keys. It is **not** Codex and not the ChatGPT workspace (codex.md, chatgpt.md). Never mix its numbers with Codex or ChatGPT numbers.

## Integration types

Check which integrations are connected first. Both products come from the same admin-key poller, so they usually appear together.

| Product / type | Set up by | Data it provides | Cost fidelity | Notable gaps |
|---|---|---|---|---|
| `API_PLATFORM` / `VENDOR_ADMIN_API` | OpenAI admin key polling the Administration APIs (Usage + Costs). Probe: `sum(last_over_time(openai_administration_cost_usd[7d])) > 0` | Daily `openai_administration_cost_*` (Costs API: USD per line item × project) and `openai_administration_usage_*` (Usage API: tokens/requests per model × project × user × API key × service tier), spend limits and alert thresholds | **Charged spend.** `cost_usd` is OpenAI's Costs API `amount.value`: charged spend over the range, actual billed dollars. Only at **project / line-item** grain | No `model` label on cost (use `line_item`), no per-API-key or per-user dollars, no sessions, prompts, repos or developers. Images, vector stores and code interpreter usage are not published |
| `API_PLATFORM_COMPLIANCE` / `VENDOR_ADMIN_API` | Same admin key, directory/governance endpoints. Probe: `(count(last_over_time(openai_administration_project_api_key_info[7d])) > 0) or (count(last_over_time(openai_administration_admin_key_info[7d])) > 0)` | `*_info` directory series (users, projects, project API keys, service accounts, admin keys, invites, members, RBAC), rate limits, model allow-list flags, hosted-tool flags, data retention, mTLS flag, audit event counts | None (no money) | No key last-used, no creation dates, no key suffix, no revoked/disabled state, no audit records (counts only), no certificate roster, no allow-list contents, no permission counts |

### Answering by integration
- An integration that could not be verified means its probe failed: say the data may be missing, not that it is zero.
- **`API_PLATFORM` only**: cost, tokens, requests, models, projects, keys-by-usage and spend limits. Key ownership, rate limits and governance need the compliance product.
- **`API_PLATFORM_COMPLIANCE` only**: who holds which keys, projects, roles, rate limits, retention and mTLS posture. No cost or usage: say spend needs `API_PLATFORM`.
- **Both**: join usage to keys on `api_key_id`, and to projects on `project_id`.
- **Neither**: say no OpenAI API Platform data is integrated and that it needs an OpenAI admin key connected in AI Center.

## Metrics

All series are prefixed `openai_administration_`. Every one is a gauge written **once per day** with the UTC day on a `date` label (`YYYY-MM-DD`).

| Family | Metrics (unit) | Labels |
|---|---|---|
| Cost (`API_PLATFORM`) | `cost_usd` (USD charged), `cost_quantity` (billed quantity in `unit`) | `line_item` (e.g. `gpt-4o-2024-08-06, cached input`; format under Definitions), `project_id`, `project_name`, `date`; `cost_quantity` adds `unit` |
| Completions usage (`API_PLATFORM`) | `usage_input_tokens`, `usage_input_uncached_tokens`, `usage_input_cached_tokens`, `usage_input_cache_write_tokens`, `usage_input_{text,audio,image}_tokens`, `usage_input_cached_{text,audio,image}_tokens`, `usage_output_tokens`, `usage_output_{text,audio,image}_tokens` (tokens), `usage_requests` (requests) | `model`, `project_id`, `user_id`, `api_key_id`, `service_tier`, `date` |
| Other usage families (`API_PLATFORM`) | `usage_embeddings_tokens` / `_model_requests`, `usage_audio_speeches_characters` / `_model_requests`, `usage_audio_transcriptions_seconds` / `_model_requests`, `usage_moderations_tokens` / `_model_requests`, `usage_web_search_requests`, `usage_web_search_model_requests`, `usage_file_search_requests` | same as completions |
| Spend limits (`API_PLATFORM`) | `spend_limit_configured` (org, flag), `project_spend_limit_configured` (flag), `project_spend_limit_enforcing` (flag), `project_spend_limit_usd` (USD), `spend_alert_threshold_usd` (USD) | `project_id` (absent on org rows), `has_recipients` |
| Directory (`*_info`, value 1) | `org_user_info`, `project_info`, `project_api_key_info`, `project_service_account_info`, `admin_key_info`, `org_invite_info`, `project_member_info` | users: `user_id`, `email`, `name`, `role`; projects: `project_id`, `name`, `status`; keys: `api_key_id`, `name`, `project_id`, `owner_type`, `owner_email`, `owner_name`; service accounts: `user_id`, `name`, `project_id`, `role`; admin keys: `admin_key_id`, `name`; invites: `invite_id`, `email`, `role`, `status` |
| Rate limits | `rate_limit_configured` (flag), `rate_limit_tokens_per_minute`, `_requests_per_minute`, `_images_per_minute`, `_batch_input_tokens_per_day` | `project_id`, `model` |
| Governance | `model_permissions_configured` (flag), `hosted_tool_enabled` (flag), `data_retention_info`, `org_mtls_enabled` (flag) | `project_id`; `tool`; retention: `scope` (`org`/project), `type` (`organization_default` = standard, else custom) |
| RBAC (`*_info`) | `org_role_info`, `project_role_info`, `user_role_info`, `project_user_role_info`, `group_role_info`, `project_group_info` | `role_id`, `name`/`role_name`, `user_id`, `group_id`, `group_name`, `project_id`, `scope` |
| Audit | `audit_events_type_total` (event count per day; a gauge despite the name) | `event_type`, `date` |

## How to read

Read every series with `last_over_time` and `sum`, never `increase`/`rate`. Summing the date-labelled series over the lookback is the range total. Never pin `date` here (unlike the Codex Analytics and ChatGPT ledger reads): a day's series counts when it has a sample in the lookback, so a late flush after the window end is out and an earlier day flushed inside it is in; group `by (date)` for the daily series. The result can carry dates just outside the asked days and miss a day flushed after the end: that is the answer for totals, per-project and per-day figures; never drop those dates, add a `date` matcher, or re-read at now. Run an instant query at the window end with `<N>` in whole days (minimum 1); for the previous period use the same selector with `[<N>d] offset <N>d`.

```promql
sum by (<labels>) (last_over_time(openai_administration_<metric>{<matchers>}[<N>d]))
```

Group by only labels the metric has: cost has `line_item` and project labels, usage has `model`, `api_key_id`, `user_id` and `service_tier`. Flags, limits and `*_info` series are read the same way, without `sum` when you need the per-row values.

## Definitions

- **Spend**: `cost_usd`, charged dollars at project and line-item grain. A `line_item` is `[<mode> | ]<model>[, <kind>]`: a speed prefix such as `fast mode | ` is optional, and some items have no kind (embeddings). Model = the text before the first `, `, with any `<mode> | ` prefix kept: `fast mode | <model>` is a row of its own, never merged into `<model>`. Sum by it for cost per model and its share. Filter one model with `line_item=~"<model>, .*"`. Tool line items (`web search tool calls`) have no model.
- **Per-key or per-user dollars**: not available. The Costs API has no `api_key_id` or user grain. A per-key $ (list cost) = Σ over the key's models of ((input - cached) × input rate + cached × cached rate + output × output rate) ÷ 1e6, from `usage_input_tokens`, `usage_input_cached_tokens` and `usage_output_tokens` by (`api_key_id`, `model`): an estimate that will not reconcile with spend; label it so. Rates in USD per 1M tokens (input / cached / output): `gpt-5.5` 5 / 0.5 / 30, `gpt-6-astra` 10 / 1 / 50, `gpt-5.6-sol` 4 / 0.4 / 20, `gpt-5.6-luna` 0.2 / 0.02 / 1.2, `gpt-5.4` 2.5 / 0.25 / 15, `gpt-5.4-mini` 0.75 / 0.075 / 4.5, `gpt-5-mini` 0.25 / 0.025 / 2, `gpt-4.1` 2 / 0.5 / 8, `gpt-4.1-mini` 0.4 / 0.1 / 1.6, `gpt-4o` 2.5 / 1.25 / 10, `gpt-4o-mini` 0.15 / 0.075 / 0.6, `o3` 2 / 0.5 / 8. Look a model up by exact id, then with a `-YYYY-MM-DD` suffix stripped. A model with no tokens is skipped; if any model with tokens has no rate, the key's list cost is unknown (never a blended rate, unlike Codex per-session $). Rank keys and users by tokens or requests, projects by dollars.
- **Feature usage** (one row per family, window total, each `sum(last_over_time(...))` read as above): requests = the family's `*_model_requests`; amount = `usage_embeddings_tokens` and `usage_moderations_tokens` (tokens), `usage_audio_speeches_characters`, `usage_audio_transcriptions_seconds`. Web search and file search calls = `usage_web_search_requests` and `usage_file_search_requests`. Images has no metric. A 0 or missing family is no data, not zero use.
- **Cache hit rate**: `usage_input_cached_tokens` ÷ `usage_input_tokens` (cached is a subset of input).
- **Keys used in the window**: keys in `project_api_key_info` with usage in the window (`count by (api_key_id)` of a usage metric). No usage in the window means no traffic in it; there is no last-used timestamp, so never call a key "idle", "never used" or revoked.
- **Key owner**: `owner_type` is `user` (owner shown by `owner_email`) or `service_account` (shown by `owner_name`). Admin keys are org-wide with no owner or project. Resolve users from `org_user_info` on `user_id`.
- **Spend limit**: per project, `project_spend_limit_configured`, `project_spend_limit_usd` and `project_spend_limit_enforcing`; the org has only `spend_limit_configured` (no amount, no enforcing flag). Unconfigured = no ceiling, never $0.
- **Rate limit**: one row per `(project_id, model)`. `rate_limit_configured = 0` means the platform default (never set). A value of `2147483647` (int32 max) is OpenAI's "unlimited" sentinel: report it as unset, not as a cap.
- **Model access**: `model_permissions_configured = 0` means no allow-list: the project can call any model. The allowed models themselves are not published. `hosted_tool_enabled{tool=...}` is per project.
- **mTLS**: `org_mtls_enabled` with no sample = not reported, not "off".
- **Audit**: counts by `event_type` only; who did what is not available.

## Caveats
- Dollars are charged spend at project / line-item grain only. Never present a per-key, per-user or per-model-from-tokens dollar figure as billed.
- Data is daily (UTC, `date` label). A window shorter than a day still reads a whole day.
- Cost has no `model` or `service_tier` label (filter models via `line_item`); `service_tier` exists only on usage. Never add `cost_quantity` across different `unit` values.
- Org-scope rows (org spend limit, org retention, admin keys) carry no `project_id`, so a project filter hides them.
- Directory series have no creation, last-used or revocation data; a revoked key is indistinguishable from an unused one.
- No developers, sessions, prompts, responses, repos or code impact: this plane only sees API traffic by key, project and org user.
- Rate-limit axes not configured are absent; `audio_megabytes_per_minute` and `requests_per_day` are not published.
