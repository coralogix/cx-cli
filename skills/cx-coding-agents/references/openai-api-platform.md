# OpenAI API Platform

This is the org's **api.openai.com** usage: apps and services calling the OpenAI API with project API keys. It is **not** Codex and not ChatGPT seats (see codex.md). Never mix its numbers with Codex or ChatGPT numbers.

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

## Data sources and key labels

All series are prefixed `openai_administration_`. The collector writes **one sample per day** and stamps the day on a `date` label (`YYYY-MM-DD`, UTC). Always read with `last_over_time(...[<N>d])` and `sum`, never `increase`/`rate`: summing the date-labelled series is the range total, and grouping `by (date)` is the daily series. Run an instant query at the window end with `<N>` in whole days (minimum 1). Previous period: the same selector with `[<N>d] offset <N>d`.

| Family | Metrics | Labels |
|---|---|---|
| Cost | `cost_usd`, `cost_quantity` | `line_item` ("<model>, <kind>", e.g. `gpt-4o-2024-08-06, cached input`; tool items like `file search tool calls` have no model), `project_id`, `project_name`, `date`; `cost_quantity` adds `unit` |
| Completions usage | `usage_input_tokens`, `usage_input_uncached_tokens`, `usage_input_cached_tokens`, `usage_input_cache_write_tokens`, `usage_input_{text,audio,image}_tokens`, `usage_input_cached_{text,audio,image}_tokens`, `usage_output_tokens`, `usage_output_{text,audio,image}_tokens`, `usage_requests` | `model`, `project_id`, `user_id`, `api_key_id`, `service_tier`, `date` |
| Other usage families | `usage_embeddings_tokens` / `_model_requests`, `usage_audio_speeches_characters` / `_model_requests`, `usage_audio_transcriptions_seconds` / `_model_requests`, `usage_moderations_tokens` / `_model_requests`, `usage_web_search_requests`, `usage_web_search_model_requests`, `usage_file_search_requests` | same as completions |
| Spend limits | `spend_limit_configured` (org, flag), `project_spend_limit_configured`, `project_spend_limit_enforcing`, `project_spend_limit_usd`, `spend_alert_threshold_usd` | `project_id` (absent on org rows), `has_recipients` |
| Directory (`*_info`, value 1) | `org_user_info`, `project_info`, `project_api_key_info`, `project_service_account_info`, `admin_key_info`, `org_invite_info`, `project_member_info` | users: `user_id`, `email`, `name`, `role`; projects: `project_id`, `name`, `status`; keys: `api_key_id`, `name`, `project_id`, `owner_type`, `owner_email`, `owner_name`; service accounts: `user_id`, `name`, `project_id`, `role`; admin keys: `admin_key_id`, `name`; invites: `invite_id`, `email`, `role`, `status` |
| Rate limits | `rate_limit_configured`, `rate_limit_tokens_per_minute`, `_requests_per_minute`, `_images_per_minute`, `_batch_input_tokens_per_day` | `project_id`, `model` |
| Governance | `model_permissions_configured` (flag), `hosted_tool_enabled`, `data_retention_info`, `org_mtls_enabled` | `project_id`; `tool`; retention: `scope` (`org`/project), `type` (`organization_default` = standard, else custom) |
| RBAC (`*_info`) | `org_role_info`, `project_role_info`, `user_role_info`, `project_user_role_info`, `group_role_info`, `project_group_info` | `role_id`, `name`/`role_name`, `user_id`, `group_id`, `group_name`, `project_id`, `scope` |
| Audit | `audit_events_type_total` (counts) | `event_type`, `date` |

Audit and RBAC series are queryable, but AI Center does not show them today.

## Query recipes

### Cost breakdown (needs API_PLATFORM)
```promql
sum by (line_item, project_id, project_name, date) (last_over_time(openai_administration_cost_usd[<N>d]))
```
One cost read; fold it into total, per-day (`by (date)`), per-project (`by (project_id, project_name)`) and per-line-item. To get cost per model, strip the `, <kind>` suffix from `line_item` and sum (as AI Center does). Filter a model with `line_item=~"(<model>), .*"`.

```promql
sum by (line_item, project_id, project_name, date, unit) (last_over_time(openai_administration_cost_quantity[<N>d]))
```
Billed quantity and `unit` per line item (keyed by line item, so no per-project quantity).

There is **no cost by API key or user**: the Costs API has no `api_key_id` grain. AI Center's per-key "List cost" is the key's per-model tokens priced at published OpenAI list rates: an estimate that will not reconcile with Cost. If you compute one, label it the same way.

### Tokens and requests (needs API_PLATFORM)
```promql
sum by (model, api_key_id, date) (last_over_time(openai_administration_usage_input_tokens[<N>d]))
```
Run this once per usage metric (swap `_output_tokens`, `_input_cached_tokens`, `_requests`, …) and folds totals, per-model, per-key and per-day from it. Swap the `by` clause for `project_id`, `user_id` or `service_tier` (service tier exists only on usage). Cached is a subset of input: cache hit rate = cached / input.

```promql
sum(last_over_time(openai_administration_usage_embeddings_tokens[<N>d]))
count by (api_key_id) (last_over_time(openai_administration_usage_web_search_requests[<N>d]))
```
Platform features: per-family totals (embeddings, speech, transcription, moderation, web/file search), and which keys drove a family.

### Top projects / keys / users (needs API_PLATFORM; owners need API_PLATFORM_COMPLIANCE)
```promql
topk(10, sum by (project_id, project_name) (last_over_time(openai_administration_cost_usd[<N>d])))
topk(10, sum by (api_key_id) (last_over_time(openai_administration_usage_input_tokens[<N>d])))
```
Rank projects by dollars, keys and users (`by (user_id)`) by tokens or requests only. Resolve key names/owners with `project_api_key_info` and users with `org_user_info`.

### Budget and spend limits (needs API_PLATFORM)
```promql
last_over_time(openai_administration_project_spend_limit_configured[<N>d])
last_over_time(openai_administration_project_spend_limit_usd[<N>d])
last_over_time(openai_administration_spend_alert_threshold_usd[<N>d])
```
Per-project limit flag, amount (USD) and enforcing flag (`project_spend_limit_enforcing`); org-level only has `spend_limit_configured` (no amount, no enforcing flag). Unconfigured = no ceiling, never $0. Compare against per-project cost.

### Rate limits and model access (needs API_PLATFORM_COMPLIANCE)
```promql
last_over_time(openai_administration_rate_limit_configured[<N>d])
last_over_time(openai_administration_rate_limit_tokens_per_minute[<N>d])
```
One row per `(project_id, model)`. `configured = 0` means the platform default (never set). A value of `2147483647` (int32 max) is OpenAI's "unlimited" sentinel: report it as unset, not as a cap. `model_permissions_configured = 0` means no allow-list ("Unrestricted": the project can call any model); the allowed models themselves are not published. `hosted_tool_enabled{tool=...}` per project.

### Keys and governance (needs API_PLATFORM_COMPLIANCE)
```promql
last_over_time(openai_administration_project_api_key_info[<N>d])
last_over_time(openai_administration_admin_key_info[<N>d])
last_over_time(openai_administration_data_retention_info[<N>d])
last_over_time(openai_administration_org_mtls_enabled[<N>d])
```
Key inventory per project with owner (`owner_type` user / service_account; owner shown by email, service account by name), admin keys (org-wide, no owner or project), retention posture per scope, and the org mTLS flag (no sample = not reported, not "off"). Keys used in the window: join `project_api_key_info` with `count by (api_key_id)` of usage; a key with no usage in the window had no traffic in it, but there is no last-used timestamp, so never call a key "idle", "never used" or revoked.

```promql
sum by (event_type) (last_over_time(openai_administration_audit_events_type_total[<N>d]))
```
Audit event counts by type only; who did what is not available.

### Insights (AI Center rules)
API Platform (from cost, usage and spend reads):
- **Nearing the organization spend limit**: cost ≥ 80% of the org limit. In practice silent, because the org limit amount is not published.
- **Spend is climbing week over week**: last 7 daily cost points ≥ 1.3× the previous 7, with previous week ≥ $100. The follow-up shows per-key usage (not dollars) for that week.
- **Projects have no spend limit**: any project with `project_spend_limit_configured = 0` ("N of M projects").
- **<model> drives most of the spend**: one model (line items summed per model alias, ≥ 2 models) ≥ 60% of cost, and only when that model is on AI Center's "expensive" tier list, which suggests a cheaper alternative.
- **Context is re-sent, not cached**: cached / input < 70% with ≥ 100,000 input tokens.

Compliance (from retention, rate-limit/permission and directory reads):
- **Mutual TLS is not enforced**: no `org_mtls_enabled` sample > 0.
- **Projects can call any model**: projects with `model_permissions_configured = 0` ("N of M measured projects" when the sample covers fewer projects than `project_info`).
- **Rate limits were never configured**: `(project, model)` pairs with `rate_limit_configured = 0`, and how many projects they span.
- Client-certificate expiry and idle API keys rules exist but never fire: certificates and key last-used are not published.

## Caveats
- Dollars are charged spend at project / line-item grain only. Never present a per-key, per-user or per-model-from-tokens dollar figure as billed.
- Data is daily (UTC, `date` label). A window shorter than a day still reads a whole day.
- Cost has no `model` or `service_tier` label (filter models via `line_item`), and the Costs API has no `api_key_id` or user grain.
- Org-scope rows (org spend limit, org retention, admin keys) carry no `project_id`, so a project filter hides them.
- Directory series have no creation, last-used or revocation data; a revoked key is indistinguishable from an unused one.
- No developers, sessions, prompts, responses, repos or code impact: this plane only sees API traffic by key, project and org user.
- Rate-limit axes not configured are absent; `audio_megabytes_per_minute` and `requests_per_day` are not published.
