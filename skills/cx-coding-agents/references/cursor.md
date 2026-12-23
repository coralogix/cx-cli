# Cursor

What data exists depends on **how the customer integrated Cursor** and on **their Cursor plan**. Check which integrations are connected first and read the `CURSOR` entry. The API-key integrations feed **PromQL metrics** (`cursor_*`), which the Coralogix collector writes from Cursor's Admin, Analytics, AI Code Tracking and organization APIs. The Coralogix hook feeds **spans**.

## Plans and keys

Read the plan from `cursor_integration_info{plan}` (`team` or `enterprise`); the plan is per team. `cursor_plan_team` and `cursor_plan_enterprise` carry the plan in the metric name and have no `plan` label. Treat the account as a Team plan only when every team's latest plan is `team`.

- **Team plan**: exactly one team key and never an org key. It gets members, member spend, daily usage, usage events, audit logs and team directory groups. It has **no** Analytics API (`cursor_user_*`, conversations, DAU, models, MCP, client versions), no AI Code Tracking (commits, repositories), no Bugbot, no `/teams/groups` (daily spend, billing groups, billing cycle), no model access and no repo blocklist. Team series carry no `team_name` or `organization`.
- **Enterprise plan**: one or more team keys (one per team) plus a required org key. It gets everything above plus the Enterprise-only families, when Cursor serves them to the key; a refused family has no series, which means not available, not zero. The org key adds the organization APIs: `/organizations/pooled-usage` (pooled budget), `/organizations/spend` (contract spend per member), `/organizations/members` (members, roles and team membership) and `/organizations/groups` (organization directory groups). An Enterprise integration with no org key was saved before the org key became required; it still gets every team-key family.

Most families below are **Enterprise only**; each one says so. With several teams, every team series has `team_id` (and `team_name` when the org key resolves it): sum across teams for the organization, or group `by (team_id, team_name)` per team.

## Integration types

| Type | Set up by | Data it provides | Cost fidelity | Notable gaps |
|---|---|---|---|---|
| `VENDOR_TEAM_API`, Team plan | One Cursor team admin key | Usage events (cost, tokens, models, conversations), member spend and limits for the cycle, roster, daily usage (activity flag, requests, accepted lines, tab), audit counters, team directory groups | **Billed**: `cursor_event_cost_usd` per event, cycle-to-date gross spend and overage | No analytics, work types, DAU, commits, repositories, Bugbot, billing groups, daily spend, model access or org budget; per-repo cost is impossible |
| `VENDOR_TEAM_API`, Enterprise plan | One Cursor team admin key per team | Everything on the Team plan, plus analytics (messages per model, agent and tab lines, MCP, skills, commands, Plan and Ask mode, conversation insights and work types, DAU, client versions), AI Code Tracking (commits, committed lines by AI surface, per repository and branch), Bugbot, billing groups and daily spend, model access, repo blocklist | **Billed**: the same, `cursor_event_cost_usd` per event (`cursor_member_daily_spend_usd` is only a cross-check). **Estimated**: per-repository and directory-group splits | No pooled org budget without the org key; no conversation-to-repository link |
| `VENDOR_ORG_API` (Enterprise only) | Cursor organization admin key, covering all teams | Pooled usage (and limit and remaining when a pool exists), per-team budget limits (when set), contract dates, contract spend per member, organization members and roles, team membership, organization directory groups. It also adds `organization` and `team_name` to every team series | **Billed**: `cursor_org_pooled_usage_usd` (contract-period running total), `cursor_org_member_contract_spend_usd` | Contract-level only, ignores the time window; no per-event, per-model or activity data of its own |
| `CORALOGIX_HOOK` (any plan) | Coralogix Cursor hook on developer machines | Spans (`$l.serviceName == 'cursor-agent'`): prompts and responses, tool, shell and MCP calls, file reads and edits, subagents, sessions, compaction, errors (fields under Hook spans) | **None**: no cost and no usage tokens | No spend, usage tokens, Bugbot, seats or commits; covers only machines with the hook; marked automatically when `cursor-agent` spans arrive |

A type that could not be verified because its probe failed: treat it as unknown and still try its queries.

### Answering by integration

- **Hook only**: say plainly that Cursor cost and token data are not available; offer sessions, users, models, tools and lines from spans. Never report `cursor.prompt_length` as tokens.
- **Team plan**: answer cost, users, models, tokens, sessions, daily activity and limits (see "Team plan"). Say that analytics, work types, commits, repositories, Bugbot and billing groups need Cursor Enterprise.
- **Enterprise, team keys only (legacy)**: spend is for the keyed team(s) only, split by `team_id`. There is no pooled or contract budget; suggest integrating a Cursor organization admin key.
- **Enterprise with the org key**: full picture. Use `cursor_event_cost_usd` for a window and `cursor_org_*` for the contract budget.
- **Cloud agents** (Enterprise): DAU is `cursor_active_users_cloud_agent`. For cloud agent cost, filter the team key's events on `is_cloud_agent="true"` (every plan).
- **Nothing listed**: Cursor is not connected (the hook is marked automatically as soon as its spans arrive, so it is listed too). Say so instead of reporting zero. If the integrations check comes with warnings, the marks could not be read and the hook has no probe, so run the `cursor-agent` spans probe (under Probes) before saying Cursor is not connected.

## Data sources

| Integration | Identifier | Holds |
|---|---|---|
| Team key, every plan | `cursor_event_*`, `cursor_events_total` (`/teams/filtered-usage-events`) | Event cost, list price, token fee, tokens by `token_type`, request units, per `model` / `email` / `conversation_id` / `max_mode` / `kind` / `service_account` |
| Team key, every plan | `cursor_member_spend_*`, `cursor_member_*_limit_usd`, `cursor_member_*_percent_used`, `cursor_member_fast_premium_requests_total`, `cursor_subscription_cycle_start_seconds` (`/teams/spend`); `cursor_member_info`, `cursor_integration_info`, `cursor_plan_*` (`/teams/members`) | Cycle-to-date spend and limits, roster, plan |
| Team key, every plan | `cursor_requests_total`, `cursor_requests_by_class_total`, `cursor_lines_*`, `cursor_accepted_lines_*`, `cursor_accepts_total`, `cursor_applies_total`, `cursor_rejects_total`, `cursor_tab_*`, `cursor_member_active` (`/teams/daily-usage-data`) | Per-user per-day activity |
| Team key, every plan | Audit counters (`/teams/audit-logs`); `cursor_directory_group_*{group_scope="team"}` | Audit events; SSO directory groups |
| Team key, Enterprise | `cursor_member_daily_spend_usd`, `cursor_group_members`, `cursor_group_member_info`, `cursor_billing_cycle_*` (`/teams/groups`) | Daily spend per member and billing group, billing cycle |
| Team key, Enterprise | `cursor_user_*` (`/analytics/by-user/*`), `cursor_*conversation*`, `cursor_active_users_*`, `cursor_model_distinct_users`, `cursor_client_version_users`, team-level `cursor_agent_*` (`/analytics/team/*`) | Messages per model, agent and tab lines, MCP / skills / commands, Plan and Ask mode, conversation insights and work types, DAU |
| Team key, Enterprise | `cursor_ai_code_*`, `cursor_commits_total`, `cursor_ai_change_*` (`/analytics/ai-code/*`) | Committed lines by AI surface and model, commits per `repo_name` / `branch_name` |
| Team key, Enterprise | `cursor_bugbot_*` (`/analytics/team/bugbot`, `/analytics/team/bugbot-reviews`, `/bugbot/repos`) | Bugbot reviews, issues and cost |
| Team key, Enterprise | `cursor_model_access_*`, `cursor_repo_blocklist_rules` | Model access policy, repo blocklist |
| Org key | `cursor_org_*` (`/organizations/pooled-usage`, `/spend`, `/members`), `cursor_directory_group_*{group_scope="organization"}` (`/organizations/groups`) | Pooled budget, contract dates and spend, organization and team membership, organization directory groups |
| Hook | `source spans \| union (source default/ai.raw.anysphere.cursor.spans) \| filter $l.serviceName == 'cursor-agent'` | Prompts and responses, tool, shell and MCP calls, file reads and edits, subagents, sessions, compaction, errors (DataPrime) |

Read metrics with PromQL instant or range queries. The APIs have no per-conversation `cwd` or `git_branch`; the hook can carry `cursor.cwd` on shell spans and `cursor.git_branch` on subagent spans, but only when Cursor sends them (often missing).

### Probes (for a type that could not be verified)

```promql
count(last_over_time(cursor_events_total[30d]) or last_over_time(cursor_member_spend_gross_usd[30d]) or last_over_time(cursor_requests_total[30d]) or last_over_time(cursor_ai_code_lines_total[30d]))
```

Team-key data exists if this is greater than 0. Integration probes: `count(max_over_time(cursor_member_info[10d]))` (team key, every plan), `count(max_over_time(cursor_org_members[10d]))` (org key, with or without a pool). Hook:

```dataprime
source spans | union (source default/ai.raw.anysphere.cursor.spans) | filter $l.serviceName == 'cursor-agent' | aggregate count() as spans
```

## Metric rules (read before querying)

- Every metric is a **gauge, never a cumulative counter**, even when its name ends in `_total` or a metric search describes it as a counter: it holds a per-bucket or per-day value, or a current level. Use `sum_over_time`, `last_over_time` or `max_over_time` (see the grains below). **Never** use `rate()` or `increase()`.
- Read each metric according to its grain:
  - **Event metrics** (`cursor_event_*`, `cursor_events_total`, audit counters): `sum(sum_over_time(M{<f>}[<window>]))`, run as an instant query at the window end. A bare `[7d]` is a rolling window ending now; for calendar days, pin the event's UTC day with `sum(sum_over_time(M{date=~"<D>",<f>}[<L>]))`. Their `date` label is the event's UTC day: a per-day split is the same `sum_over_time` read `by (date)`, never `last_over_time`.
  - **Snapshot / level metrics** (`cursor_member_spend_*`, `cursor_member_*_limit_usd`, `cursor_member_*_percent_used`, `cursor_member_fast_premium_requests_total`, `cursor_member_info`, `cursor_group_members`, `cursor_group_member_info`, `cursor_billing_cycle_*`, `cursor_org_*`): `sum(last_over_time(M{<f>}[26h]))`. These are current state (cycle-to-date or contract-to-date), not windowed.
  - **Date-labeled daily metrics**: almost every daily metric carries a `date="YYYY-MM-DD"` label, and Cursor re-reads days. **Do not sum over time.** Pin the days and take the last value:
    `sum(last_over_time(M{date=~"2026-10-14|2026-10-15|…",<f>}[<lookback>]))`, run as an instant query at **now**. Set `<lookback>` to reach from now back past the first pinned day, plus about 26h: for a window that ended 7 days ago, a 7-day window needs about `16d`. A lookback that stops short of the first day silently drops those days. Summing over time double-counts.
    The conversation-insights metrics (`cursor_*conversation*`) carry `date` too, but each date is written once, so `sum_over_time` over the window also works for them. `cursor_bugbot_repos` has no `date` label.
- Common labels: `team_id` and, with an org key, `team_name` and `organization`. `cx_application_name` and `cx_subsystem_name` exist only when the integration set them. Org-wide series (`cursor_org_pool_*`, `cursor_org_contract_*`, `cursor_org_members`, organization-scope directory groups) have no `team_id`. Per-team org series (`cursor_org_pooled_usage_usd`, `cursor_org_team_budget_limit_usd`, `cursor_org_member_contract_spend_usd`, `cursor_org_team_membership_info`) have `team_id`.
- To scope to an application or subsystem, add the `cx_application_name` / `cx_subsystem_name` matchers and take the roster from `cursor_member_info` with the same matchers.
- User label: `email` (audit metrics use `user_email`). Model label: `model`. Don't add a matcher for a label the metric lacks, because the result goes empty.
- **Freshness** (today is present but partial for most families; leave it out of closed-day comparisons):
  - Usage events: read in 15-minute windows after a 2-hour settle and re-read at +6h and +22h, so the last ~2 hours are missing and the last day can still grow.
  - Audit counters and daily usage: hourly.
  - Member spend: every 15 minutes. Members, billing groups, daily spend, org spend and org pooled usage: hourly.
  - Analytics and Bugbot: today every 15 minutes, a final read after the day closes, corrected 18 hours later.
  - AI Code Tracking: commits and changes, yesterday and today re-read every 15 minutes; committed lines per model, hourly.
  - Conversation insights: closed days only, after 01:00 UTC, so today is missing, which is not the same as zero.
  - Model access, directory groups, repo blocklist, Bugbot repos and org members: once a day.
- Cursor rate-limits each key, so large teams can lag behind these times, most of all per-user conversation insights (one call per member per day).
- Never run 30-day per-email breakdowns of `cursor_events_total`; they fail. For 30-day activity use `cursor_member_active` and `cursor_event_cost_usd` by `email`.

## Key metrics and labels

| Metric | Labels (besides the common ones) | Meaning |
|---|---|---|
| `cursor_event_cost_usd` | `model, kind, is_headless, max_mode, billing_mode, service_account, is_chargeable, conversation_id, email, is_cloud_agent, automation_id, discount_pct, date` | Charged cost per event (USD) |
| `cursor_events_total` | the same labels as cost | Event count |
| `cursor_event_tokens_total` | base labels (without `is_cloud_agent`, `automation_id`, `discount_pct`) + `token_type` (`input`, `output`, `cache_read`, `cache_write`) | Tokens |
| `cursor_event_request_units_total` / `cursor_event_list_price_usd` / `cursor_event_token_fee_usd` | base labels (without `is_cloud_agent`, `automation_id`, `discount_pct`) | Request units, list price, token fee |
| `cursor_member_daily_spend_usd` | `user_id, name, email, group_id, group_name, directory_group_id, is_unassigned, is_former, date` | Daily billed spend per member and billing group (Enterprise). `is_unassigned="true"`: the member is in no billing group. `is_former="true"`: spend of a member who has since left that group |
| `cursor_member_spend_gross_usd`, `cursor_member_spend_overage_usd`, `cursor_member_spend_overall_usd`, `cursor_member_spend_included_usd` | `user_id, name, email, role` (snapshot) | Cycle-to-date spend. Gross = overall on pooled teams, otherwise included + overage. Overage = the part past the included amount. Each exists only when Cursor sends it |
| `cursor_member_monthly_limit_usd`, `cursor_member_hard_limit_usd`, `cursor_member_effective_limit_usd` | `user_id, name, email, role` (snapshot) | Spend limits |
| `cursor_member_total_percent_used`, `cursor_member_auto_percent_used`, `cursor_member_api_percent_used` | `user_id, name, email, role` (snapshot, 0-100) | Share of the included usage used; written when Cursor sends it, typically on Team plans whose members have no spend limit. Report it instead of a budget then |
| `cursor_member_info` | `user_id, email, name, role, is_removed` | Roster (ignore `is_removed="true"`) |
| `cursor_integration_info` | `plan` | The plan per team; `cursor_plan_team` / `cursor_plan_enterprise` (no `plan` label) name it in the metric |
| `cursor_requests_total` | `surface` (`agent`, `chat`, `composer`, `cmdk`, `bugbot`), `email`, `user_id` | Requests per day |
| `cursor_requests_by_class_total` | `billing_class` (`subscription_included`, `usage_based`, `api_key`), `email, user_id` | Requests by billing class |
| `cursor_member_active` | `email, user_id, client_version` (a 0/1 flag, reduce with `max`) | Active member per day, with the client version used (every plan) |
| `cursor_member_fast_premium_requests_total` | `email, user_id, name, role` (snapshot, no `date`) | Fast premium requests in the current billing cycle, per member; written only when Cursor sends it |
| `cursor_tab_suggestions_total`, `cursor_tab_accepts_total`, `cursor_accepted_lines_added_total`, `cursor_accepted_lines_deleted_total`, `cursor_accepts_total`, `cursor_applies_total` | `email, user_id` | Daily-usage activity (every plan) |
| `cursor_user_model_messages_total` | `email, model` | Messages per model (Enterprise) |
| `cursor_user_lines_total` | `email, source` (`agent`/`tab`), `colour`, `outcome` (`suggested`/`accepted`/`rejected`) | Agent and tab lines (Enterprise) |
| `cursor_user_agent_diffs_{suggested,accepted,rejected}_total`, `cursor_user_tab_{suggestions,accepts,rejects}_total` | `email` | Agent diffs and tab completions per user (Enterprise) |
| `cursor_user_extension_{accepts,rejects,files,lines_suggested,lines_accepted,lines_rejected}_total` | `email, file_extension` | Per-user activity per file extension (Enterprise) |
| `cursor_ai_code_lines_total` | `surface` (`tab`, `composer`, `non_ai`, `unattributed`), `direction` (`added`/`deleted`), `repo_name, branch_name, email, commit_source, is_primary_branch, user_id` | Committed lines by authorship (Enterprise). `unattributed` = total minus tab, composer and non_ai; `is_primary_branch` can be `unknown` |
| `cursor_commits_total`, `cursor_ai_code_total_lines_added_total`, `cursor_ai_code_total_lines_deleted_total` | `repo_name, branch_name, email, commit_source, is_primary_branch, user_id` | Commits and total committed lines (Enterprise) |
| `cursor_ai_code_commit_range_lines_total` | `model, operation_type, repo_name, branch_name, email, commit_source` | Committed AI lines per model (Enterprise; `model="unattributed"` when Cursor gives none) |
| `cursor_ai_change_file_lines_added_total` | `file_extension, change_source` (`COMPOSER`, `TAB`), `email, user_id`, `model` (always `unattributed`) | AI lines per file extension (Enterprise) |
| `cursor_user_conversation_total` / `_snapshot` | `dimension, value, email` | Conversation insights per user (Enterprise; current members only) |
| `cursor_conversation_total` / `_snapshot` | `dimension, value` | Team-wide conversation insights, including members who left (Enterprise) |
| `cursor_user_conversation_subcategory_snapshot` | `mode` (`askMode`, `planMode`, `writeCode`), `subcategory, email` | Conversation subcategories (Enterprise) |
| `cursor_user_mcp_usage_total` / `cursor_user_skill_usage_total` / `cursor_user_command_usage_total` | `email` + `tool_name, mcp_server_name` / `skill_name` / `command_name` | Invocations per day (Enterprise); date-labeled daily metrics: pin `date` and take `last_over_time` |
| `cursor_user_plan_usage_total` / `cursor_user_ask_mode_usage_total` | `email, model` | Plan mode / Ask mode usage (Enterprise) |
| `cursor_active_users_total`, `_cli`, `_cloud_agent`, `_bugbot` | (date only) | Team DAU (Enterprise) |
| `cursor_model_distinct_users` / `cursor_client_version_users` | `model` / `client_version` | Distinct users per model / per client version, per day (Enterprise; never sum days) |
| `cursor_bugbot_reviews_total`, `cursor_bugbot_issues_total`, `cursor_bugbot_review_findings_total`, `cursor_bugbot_review_cost_usd` | `repo_name, dry_run, publication_status` / `repo_name, severity, state` / `repo_name, dry_run, severity, resolution_status` / `repo_name, dry_run, publication_status` | Bugbot (Enterprise; cost only when Cursor reports it) |
| `cursor_group_member_info` | `group_id, group_name, directory_group_id, is_unassigned, user_id, name, email` (no `date`) | Billing-group membership, current members only (Enterprise) |
| `cursor_directory_group_member_info` / `cursor_directory_group_members` | `group_scope` (`team` or `organization`), `group_id, group_name, user_id, email` / count per group | SSO directory groups. Team scope on every plan, organization scope with the org key |
| `cursor_model_access_enabled` / `cursor_model_access_new_default` | `provider, provider_name, model, provider_enabled` / `scope` (`provider` or `model`), `state` | Model access policy, 1 or 0 per model (Enterprise). No series means access is unrestricted. A model's provider = `provider`, else `provider_name`, from the newest snapshot (`[2d]`) |
| `cursor_org_team_membership_info` / `cursor_org_members` | `team_id, team_role, team_name` / `organization_role` (a count) | A 1 flag per team and team role, with no user labels, so it can't count or list members / members per organization role (org key). Count members with `cursor_org_members` |

Also available: team-level `cursor_agent_*` (no `email`), `cursor_bugbot_prs_reviewed` / `cursor_bugbot_pr_reviews_total` / `cursor_bugbot_issues_snapshot` (the Bugbot summary series), and `cursor_repo_blocklist_rules{repo_url}`.

`dimension` values for the conversation metrics: `intents` (Ask, Plan, Task Automation, Write Code), `complexity` (trivial/low/medium/high), `categories` (Bug Fixing & Debugging, New Features, Code Refactoring, Testing, …), `guidanceLevels` (low/medium/high), `workTypes` (`bug`, `ktlo`, `new_feature`).

**Audit counters** (every plan, hourly; labels `user_email, ip_address, date`, except `cursor_member_added_total`, which has no `user_email`, and `cursor_mcp_config_events_total`, which has no `ip_address` and adds `server_name, server_type, action`): `cursor_audit_events_total{event_type}` (all events), `cursor_login_attempts_total{success, login_type}`, `cursor_logout_total`, `cursor_member_added_total`, `cursor_member_removed_total`, `cursor_role_changes_total{old_role, new_role}`, `cursor_team_api_key_events_total`, `cursor_user_api_key_events_total`, `cursor_service_account_key_events_total`, `cursor_service_account_events_total`, `cursor_org_api_key_events_total`, `cursor_spend_limit_changes_total`, `cursor_privacy_mode_changes_total`, `cursor_team_settings_changes_total{setting_name}`, `cursor_team_rule_events_total`, `cursor_team_hook_events_total`, `cursor_team_command_events_total`, `cursor_mcp_config_events_total`, `cursor_cloud_agent_setting_changes_total`.

**Audit and posture** (the compliance view of the counters above):
- **Admin audit events**: `sum by (event_type, user_email, ip_address) (sum_over_time(cursor_audit_events_total{event_type!~"self_hosted_worker|session_exchange|user_id"}[<window>]))` at the window end; the excluded types are worker and session chatter. With `date` pinned, the lookback must reach the oldest pinned day from the read time.
- **Category** of an `event_type` (lowercased, first match): Agents and automation `^(grok_bot_|origin_repository_)|automation|^slack_account_link$`; Credentials `api_key|service_account|credentials_revoked|access_token|secret`; Sign-ins `^(login|logout|sso_login|session_)|^mcp_authentication$`; Access `add_user|remove_user|update_user_role|role_change|member_(added|removed)|invite|directory_group|organization_identity_provider|domain_join|team_membership|scim`; Policies `team_(rule|hook|command|settings|repo|marketplace)|privacy_mode|mcp_(server_)?config|spend_limit|bugbot|cloud_agent|customer_telemetry|model_access|repo_blocklist|allowed_`; else Other.
- **Source IPs**: distinct `ip_address`, dropping empty and `unknown`.
- **Actor type** from `user_email` (the actor): `Bot: ...` bot, `Api Key: ...` API key, `SCIM`, `System`, an address with `@` human; empty, `unknown` or anything else unattributed. Non-human share = (bot + API key + SCIM + system) ÷ (all events - unattributed).
- **MCP servers configured**: `sum by (server_name, server_type) (sum_over_time(cursor_mcp_config_events_total{action="create"}[<window>]))` at the window end (never `increase`). Merge spellings: lowercase, strip a `user-`/`project-`/`extension-`/`team-` prefix, `_` and `.` to `-`; type STDIO if any spelling is STDIO. The merge only matches configured servers to called ones: called servers (`cursor_user_mcp_usage_total` by `mcp_server_name`) stay one row per spelling, and configured but not called = merged keys with no called spelling under that key.

**Audit log records** (who changed what, item, state, subject, key ids; the counters have none of these): `source default/ai.raw.anysphere.cursor.team_admin_logs | filter $d.stream == 'cursor.audit'`. Fields under `$d.data`: `event_id` (dedupe key), `event_type`, `timestamp` (ISO string, the event time; bound rows on `parseTimestamp($d.data.timestamp:string)` and widen the log query by a day, since ingest time lags), `user_email` (the actor), `ip_address`, `client_type`, `client_os`, `client_version`, `actor_api_key_name`, `actor_api_key_id`, `team_id` (number), `agent_session` (bool), and `event_data` per type: `action` (`create`, `update`, `delete`, `remove_account`, ...), `user_email` (the subject), `api_key_id`, `api_key_name`, `service_token_public_id`, `service_account_name`, `server_name`, `server_type`, `scope`, `rule_name`, `setting_name`, `repo_name`, `new_value`, `is_active`. Drop the noise types as above. The log can start later than the counters: before its first record only counts exist, say so.
- **A person's records**: actor `$d.data.user_email` or subject `$d.data.event_data.user_email`.
- **Policy changes** by area (each record once, newest first): settings `team_settings`; rules `team_rule`; hooks `team_hook`; commands `team_command`; privacy `privacy_mode`; repositories `team_repo`; mcp `mcp_server_config` (a question about MCP server settings or config is this area only: `event_type == 'mcp_server_config'`, never `event_type.contains('mcp')`; `mcp_authentication` is a sign-in, not a settings change); bugbot `bugbot_*`; directory groups `*directory_group*`; cloud agent `cloud_agent_user_settings`; cost limits `user_spend_limit`; telemetry export `customer_telemetry_*`; marketplace `team_marketplace`; integrations `slack_account_link`. Item = `scope` for privacy, else the first of `rule_name`, `script_name`, `command_name`, `server_name`, `setting_name`, `scope`, `repo_name`, `repo_url`, `name`. Areas count log records, not counter events.
- **Control state**: the controls are only these event types: `privacy_mode`, `team_settings`, `mcp_server_config`, `team_rule`, `team_hook`, `team_command`, `customer_telemetry_destination`, `customer_telemetry_content_opt_in`, `bugbot_installation` (the one Bugbot control; other `bugbot_*` types are policy changes, not controls), `team_repo`, `cloud_agent_user_settings`. Per `event_type` + item, the newest record over 90 days: delete/remove/uninstall/revoke = deleted, disable = disabled, disconnect = disconnected, connect = connected, else `is_active` or the `new_value`/`enabled`/`opt_in` toggle, else create/add/install/enable/update/set = active. **Changed, no record**: only `privacy_mode`, the two `customer_telemetry_*` types and `bugbot_installation`, when the log has no record of that type in the 90 days but `sum by (event_type) (sum_over_time(cursor_audit_events_total[90d]))` at the window end counts it above 0; no time or actor.
- **API keys**: credential types (`user_api_key`, `team_api_key`, `org_api_key`, `organization_api_key`, `service_account`, `api_key`, `service_account_key`, `cloud_agent_sub_token`) over 180 days, oldest first, per key id (`event_data.api_key_id`, `service_token_public_id` for service tokens). The first create gives created and created by; a later delete, revoke or archive makes it revoked. Owner = `event_data.user_email` for a user key, else the actor; service-account keys show `service_account_name`.
- **Connections** (Slack link, MCP sign-in, Bugbot install): per `slack_team_id`, `server_name` or `installation_id`, the newest state-setting action: unlink/disconnect/remove/delete/uninstall/revoke = disconnected, link/connect/add/create/install or none = connected.

## Definitions and building blocks

`<f>` stands for optional matchers such as `email="a@b.com"`. `<D>` stands for the window's dates, for example `date=~"2026-10-14|…|2026-10-20"`; date-labeled reads run at now with lookback `<L>` from now back past the first day plus about 26h. Every metric is read by its grain (see Metric rules):

```promql
sum by (<labels>) (sum_over_time(cursor_event_cost_usd{<f>}[<window>]))
sum by (<labels>) (last_over_time(<date-labeled metric>{<D>,<f>}[<L>]))
```

### Cost and spend (every plan unless tagged)

- **Window cost** (the default): `cursor_event_cost_usd{service_account=~"|none"}`, member spend with service accounts excluded. Human events carry no `service_account` label. Group by `email`, `kind`, `max_mode` or `conversation_id` for those splits.
- **Per model, org-wide** (no user or group in the question: cost, tokens, share of cost, cost per 1M tokens, cache hit rate): every event, service accounts included, since a model row is not a person; a share's denominator is the cost of all rows. Per model for a user or group keeps the member pin.
- **Cost per request** (members): window cost ÷ `cursor_requests_total` (every `surface`, date-labeled read) over the same days, by `date` for a daily figure; never the event count (`cursor_events_total`), which counts usage events, not requests.
- **Service-account spend**: `cursor_event_cost_usd` by `service_account`, dropping the row with no label (that row is people). Report it separately, never as a person's usage. A service account's requests = its event count (`cursor_events_total`), not request units.
- **Billed daily spend** (Enterprise): `cursor_member_daily_spend_usd`, date-labeled. It runs a few percent above event cost. Use it only when billed daily spend is asked for by name; members' cost per day or per group is window cost by `date` (Member cost by group).
- **Cycle-to-date**: `cursor_member_spend_gross_usd`, `_overage_usd` and `cursor_member_effective_limit_usd` (snapshots, `sum(last_over_time(M[26h]))`; add `by (email)` per member). The cycle start is `cursor_billing_cycle_start_seconds` (Enterprise, with `cursor_billing_cycle_end_seconds`), otherwise `cursor_subscription_cycle_start_seconds` (epoch seconds). When a member has no limit (usual on Team plans), report `cursor_member_total_percent_used` (and `_auto_` / `_api_`, 0-100) instead.
- **Member cost by group** (billing or directory groups): window cost (`service_account=~"|none"`) by `email`, and by `date` for days, added to every group the member is in **now** (`cursor_group_member_info` for billing groups, `cursor_directory_group_member_info` for directory groups). Members in no group today, including those who left, form one Unassigned row; a member who moved counts entirely in the current group; a member in several groups counts in each.
- **Org pooled budget (org key)**: `cursor_org_pool_enabled`; when it is 1, also `cursor_org_pool_limit_usd` and `cursor_org_pool_remaining_usd`. `cursor_org_pooled_usage_usd` (a running total for the contract period, by `team_id`), `cursor_org_team_budget_limit_usd` (only when a team budget is set), `cursor_org_contract_start_seconds` and `cursor_org_contract_end_seconds`. Per-member contract spend: `cursor_org_member_contract_spend_usd` by `email, team_id`. Read each with `sum(last_over_time(M[26h]))` at now; they ignore the time window.
- **Cost per repository** (Enterprise) is an *estimate*, an allocation, not metered: billing events carry no repo. For each member, take window cost (`service_account=~"|none"`) by `email` and split it across repos in proportion to that member's `cursor_ai_code_total_lines_added_total` by `email, repo_name` (all committed lines added, every surface, even when the question says AI lines; never `cursor_ai_code_lines_total`). Read the lines by `date, email, repo_name` for the window's dates at now: lines with no `repo_name` (or no `email`) on the window's first and last date are dropped, while on every date between they count as one `unknown` repo, which gets its share like any repo and is kept and ranked in the result (never `repo_name!=""`). Members with no committed lines are left out. **Tokens per repository** is the same estimate: each member's window `cursor_event_tokens_total{token_type=~"input|output"}` (no cache tokens, no member pin), split by the same line shares (the same boundary-date rule, so the `unknown` repo gets tokens too and is ranked like any repo, never filtered out), summed per repo and rounded to whole tokens. Across agents, add it to the other agents' per-repo tokens. A Team plan has no per-repository cost at all. To split one repository's estimated cost across its members by AI lines added: round the repository cost to cents first, then each member = round(repository cost × member's AI lines added ÷ all members' AI lines added in that repository, 2 decimals). Compute each product in full precision, never from a rounded share or percent; the rows may then miss the repository total by a cent, and the total shown stays the rounded repository cost.
- **Bugbot cost** (Enterprise): Bugbot events carry `service_account="bugbot"` and no `email`. Usage-based Bugbot is billed as token-based events (`billing_mode="true"`) with real cost in `cursor_event_cost_usd`; seat-based Bugbot events read $0 and the cost is in `cursor_bugbot_review_cost_usd`. Per UTC day, use the events if any `cursor_events_total{service_account="bugbot",billing_mode="true"}` exists that day, otherwise `cursor_bugbot_review_cost_usd`. Never add both.

### Tokens (every plan)

`cursor_event_tokens_total` by `token_type` (`input`, `output`, `cache_read`, `cache_write`), `model` or `email` (by `email`, only rows with `service_account=~"|none"`); for trends a range query of `sum(sum_over_time(...[1h]))` at step `1h`, where the point at T covers the hour ending at T, so label it T - 1h. Total tokens = all four types (`input` + `output` + `cache_read` + `cache_write`). Cache hit rate = `cache_read` ÷ (`input` + `cache_read` + `cache_write`).

### Team plan

On a Team plan only usage events, spend, members, daily usage, audit and team directory groups exist. Use:

- Cost, models, users per model, tokens, sessions: `cursor_event_*` and `cursor_events_total` by `model`, `email` or `conversation_id` (people: rows with `service_account=~"|none"`).
- Messages: `cursor_requests_total` by `surface`; call them requests.
- Accepted agent lines: `cursor_accepted_lines_added_total` + `cursor_accepted_lines_deleted_total`.
- Agent acceptance rate: `cursor_accepts_total / cursor_applies_total`. Tab acceptance rate: `cursor_tab_accepts_total / cursor_tab_suggestions_total`.
- Client versions and limits: `cursor_member_active` (`client_version`), `cursor_member_*_percent_used`, `cursor_subscription_cycle_start_seconds`.

### Work types, intents, and modes (Enterprise)

- `cursor_user_conversation_total{dimension="workTypes"}` by `value` is the work-type split (bug, KTLO or new feature). Use `dimension="intents"`, `"categories"`, `"complexity"` or `"guidanceLevels"` for the other breakdowns. **Always pin `dimension`**: values such as `low` and `high` appear in several dimensions.
- **Total conversations** = the sum over `dimension="intents"`. Each conversation is counted once per dimension, so never sum across dimensions. The dimensions cover different subsets (for example `workTypes` classifies far fewer conversations than `intents`), so compute each dimension's shares against its own total.
- **Conversation counts and splits** = the per-user series summed over members: `cursor_user_conversation_total` (and `cursor_user_conversation_snapshot` for the `categories` mix), read with the date-labeled pattern above and summed by `value`. They cover current members only. Never use the team-wide `cursor_conversation_total` / `_snapshot` (no `email`) for these counts.
- Subcategories: `cursor_user_conversation_subcategory_snapshot` by `subcategory` (per `mode`). Plan mode and Ask mode usage: `cursor_user_plan_usage_total`, `cursor_user_ask_mode_usage_total` by `model`.
- **Work nature from branches**: `cursor_commits_total` by `branch_name`. Bucket each branch by its prefix before the first `/`: `feat`/`feature` → feat; `fix`/`bugfix`/`bug` → fix; `hotfix`; `chore`; `refactor`; anything else → other.

### Users, models and sessions

- **Users**: a person is an `email` on rows with `service_account=~"|none"`. A row with a `service_account` label (Bugbot included) is never a person, even with an `email`, and a missing `email` bucket is not a person either. Get names and roles from `last_over_time(cursor_member_info[26h])`.
- **Distinct users per model** (every plan): models with event count above 0 per `(model, email)` (rows with `service_account=~"|none"`), counted per model. Messages per model (Enterprise): `cursor_user_model_messages_total`. Committed AI lines per model (Enterprise): `cursor_ai_code_commit_range_lines_total`.
- **Session count** (Enterprise): the sum over `dimension="intents"` of `cursor_user_conversation_total` (Total conversations above); on a Team plan, distinct `conversation_id` on the event metrics. Per-session values (cost, models, start) key on `conversation_id`.
- **Cost by provider** (Enterprise): usage by `model` (`cursor_event_cost_usd`, `cursor_event_tokens_total`, no member filter) mapped to the providers of the model-access snapshot: exact name (lowercased, letters and digits only), then the longest model prefix (also with `cursor-` removed), then family (`claude-` Anthropic, `gpt-` / `o1` / `o3` / `o4` OpenAI, `gemini-` Google, `grok-` except `grok-bot-` and `composer-` Cursor, `glm-` Z.ai, `kimi-` Moonshot, `deepseek-` DeepSeek, `muse-` Meta), a family counting only when that provider is in the snapshot. Unmapped: `default` = Auto, `grok-bot-*` = Grok Bot, `github_bugbot` = Bugbot, the rest Other (a display name such as `Claude ... (Auto Balanced)` with spaces matches no step and is Other, while `claude-...-high (Auto Balanced)` maps by prefix or family). Share = cost ÷ all rows' cost. Never guess a provider from the name alone.
- **Conversation (session)**: one `conversation_id` on the event metrics (every plan), for per-session values only; a session count (and cost per session) on Enterprise uses Session count above, never a distinct `conversation_id` count. Ignore `conversation_id="null"` (and an empty id): it is one bucket of events not tied to a chat, such as Bugbot reviews, not a conversation. Its models = every model with events, zero-cost ones included: `count by (conversation_id, model)` on `cursor_events_total`. Its start in a window = the first hour inside the window with events: a range read of `sum_over_time(...[1h])` at step `1h` from the window start, each point labelled T - 1h.
- **MCP, skills, commands** (Enterprise): `cursor_user_mcp_usage_total` by `mcp_server_name` or `tool_name`, `cursor_user_skill_usage_total` by `skill_name`, `cursor_user_command_usage_total` by `command_name`. Hook usage has no metric; only audit config events exist.
- **Usage-pattern tags** (per member): members = the roster (`cursor_member_info` at now, `is_removed!="true"`). Per member over the window: requests (`cursor_requests_total`), days (days with `cursor_member_active` > 0), spend (member window cost), max-mode share (`cursor_events_total{max_mode="true"}` ÷ all `cursor_events_total`), context (`cursor_event_tokens_total{token_type="cache_read"}` ÷ requests), accept rate (`cursor_accepts_total` ÷ `cursor_applies_total`). Quantile q = sorted ascending, element at floor(n × q). Team values: P90 = q 0.9 of requests ÷ days over members with requests ≥ 10 and days > 0. Over members with requests ≥ 30 (judgeable): R80 = q 0.8 of requests, and the median context (context > 0). Over judgeable members with spend > 0: the median spend and the median cost per request (spend ÷ requests). At most one tag per dimension:
  - Usage shape: requests < 10 Low Usage; else max-mode share > 0.5 Deep Thinker; else requests ÷ days ≥ P90 (P90 > 0) Power User; else Balanced.
  - Cost shape (judgeable, spend > 0): spend > 5 × median spend and > $10 Cost Outlier; else max-mode share > 0.5 and cost per request > 3 × median Premium Model; else requests ≥ R80 and cost per request ≤ 0.5 × median Cost Efficient; else none.
  - Context weight (judgeable, context > 0): > 2 × median Long Sessions; ≤ 0.5 × median Short Sessions; else none.
  - Adoption tier (requests ≥ 10, days > 0): score = accept rate × 40 + min(requests ÷ days ÷ P90, 1) × 40 + min(days ÷ days in window, 1) × 20; ≥ 80 AI-Native, ≥ 55 High Adoption, ≥ 30 Moderate Adoption, ≥ 10 Low Adoption, else Manual Coder.

### Code impact

- **AI share of committed lines** (Enterprise): (`tab` + `composer`) ÷ all `surface` values of `cursor_ai_code_lines_total`, with added and deleted lines both counted (Cursor's own definition; add `direction="added"` for added lines only). Keep `unattributed` in the denominator; never count it as AI, and never compute AI as total minus `non_ai`.
- **Accepted agent lines** (added + deleted): `cursor_user_lines_total{source="agent",outcome="accepted"}` (Enterprise); on a Team plan `cursor_accepted_lines_added_total` + `cursor_accepted_lines_deleted_total`. Never answer accepted lines with lines added alone. Lines added in a figure across agents (Code Impact) use `cursor_accepted_lines_added_total` only, never `cursor_user_lines_total` and never tab lines.
- **Acceptance**: tab = `cursor_tab_accepts_total` ÷ `cursor_tab_suggestions_total` (every plan). Agent diffs = `cursor_user_agent_diffs_accepted_total` ÷ `cursor_user_agent_diffs_suggested_total` (Enterprise); on a Team plan see "Team plan". Rejected (shown but not accepted) = max(0, suggestions - accepts) per day; never use the `_rejects_total` counters for it (explicit rejects only).
- **Commits**: `cursor_commits_total` (Enterprise), by `email`, `repo_name` or `branch_name`. Lines added per repo: `cursor_ai_code_total_lines_added_total`; AI-authored lines per repo: `cursor_ai_code_lines_total{direction="added",surface=~"tab|composer"}`. In a per-repo list, keep the series with no `repo_name` as one `unknown` row (lines or commits without a repo label) and rank it like any repo; never filter it out with `repo_name!=""`.
- **Agent lines by language** (Enterprise): `cursor_ai_change_file_lines_added_total{change_source=~"composer|COMPOSER"}` by `file_extension`. Map extensions to one language: `ts`/`tsx` TypeScript, `js`/`jsx` JavaScript, `yaml`/`yml` YAML, and `py`, `go`, `rs`, `java`, `css`, `html`, `md`, `json` to their language. Any other extension keeps its raw name (`sh` stays `sh`). The raw `other` extension is a row named Other that ranks by its own total like a language. For top N plus Other, keep the N largest rows (Other included when it ranks), then add every row past N into Other, so Other appears once.

### Adoption and active users

- **Main feature of a person on a day**: people = emails with `cursor_member_active` above 0 that day (the flag alone, never the three-leg query below; not only current members); each counts once, in the first that applies: cloud agents (`cursor_events_total{is_cloud_agent="true"}` above 0), agent (`cursor_requests_total{surface="agent"}`), Tab (`cursor_tab_accepts_total`, accepts, not suggestions), chat and Cmd+K (`surface=~"chat|composer|cmdk"`), Bugbot (`surface="bugbot"`), else no AI requests.
- **Peak DAU** (Enterprise): the max over days of `cursor_active_users_total` summed by `date`. Never sum days. Also `_cli`, `_bugbot` and `_cloud_agent`.
- **Active members** of Cursor alone, in the window or per day (every plan, any Cursor-only question): members whose `cursor_member_active` flag, reduced with `max by (email)`, is above 0; usage events or cost do not add members, so never use the three-leg query below for it:
  ```promql
  count(max by (email) (last_over_time(cursor_member_active{<D>}[<L>])) > 0)
  ```
  For per day, `count by (date)` over `max by (date, email)`.
- **Cursor leg of a count across agents only** (cross-agent.md, Daily active users; never a Cursor-only count): a member is active on a day when the flag, `cursor_events_total` or event cost is above 0 that day. All three legs, per `date`:
  ```promql
  count by (date) (
    (sum by (date, email) (last_over_time(cursor_member_active{<D>}[<L>])) > 0)
    or (sum by (date, email) (sum_over_time(cursor_events_total{email!="",service_account=~"|none",<D>}[<L>])) > 0)
    or (sum by (date, email) (sum_over_time(cursor_event_cost_usd{email!="",service_account=~"|none",<D>}[<L>])) > 0))
  ```
- **Active members per day for a user or group** (Enterprise): the team DAU has no `email`, so count the members whose `cursor_user_lines_total{source="agent",outcome="suggested"}` or `cursor_user_tab_suggestions_total` is above 0 that day (`by (date, email)`).
- **Idle seats** = roster members (`cursor_member_info`, `is_removed!="true"`) with no `cursor_member_active > 0` over 30 days.
- **Client versions**: which people ran a version on a day, and how many, come from the per-user log stream, never from `cursor_member_active`: `source default/ai.raw.anysphere.cursor.team_analytics_logs | filter $d.stream == 'cursor.user_client_version' && $d.data.event_date == '<YYYY-MM-DD>'`, fields `email`, `client_version`; per trimmed, lowercased `email` keep the newest `$m.timestamp`'s version, then keep the people on the asked version (read from the day before to 2 days after). Users per version per day: `cursor_client_version_users` (Enterprise), one day at a time, never summed over days. A restated day keeps the series of versions that dropped out, so keep only series written in each day's latest restatement (within 2 h of that day's newest sample), read at now; day total = sum over versions: `sum by (date, client_version) ((max without (team_name) (last_over_time(cursor_client_version_users{<D>}[<L>]))) and on (date, client_version) (max without (team_name) (last_over_time(timestamp(cursor_client_version_users{<D>})[<L>:5m])) >= on (date) group_left () (max by (date) (max without (team_name) (last_over_time(timestamp(cursor_client_version_users{<D>})[<L>:5m]))) - 7200)))`. Without that stream (non-Enterprise) there is no per-person version data; the `client_version` label of `cursor_member_active` is only a proxy: say so if you use it.

### Bugbot (Enterprise)

Repository coverage: `cursor_bugbot_repos{enabled, manual_only}` holds a count of repositories (no `repo_name`, snapshot); sum its values by `enabled`, never count its series. Reviews: `cursor_bugbot_reviews_total` (where `dry_run="true"` means unpublished). Issues: `cursor_bugbot_issues_total{state="found"|"resolved"}` by `severity` or `repo_name`. All are date-labeled. PR-level Bugbot totals: `cursor_bugbot_prs_reviewed`, `cursor_bugbot_pr_reviews_total` and `cursor_bugbot_issues_snapshot{state}`. For cost see "Bugbot cost" above.

## Hook spans (DataPrime; `CORALOGIX_HOOK`)

Every query starts with `source spans | union (source default/ai.raw.anysphere.cursor.spans) | filter $l.serviceName == 'cursor-agent'`: spans that carry the source marker are in the dataset, the others in `spans`. The dataset is restricted by default and is often missing: when the union fails with `source does not exist`, run the query on `source spans` alone and follow datasets.md. Each hook event is one span, named `cursor.<event>` in `$l.operationName`. Fields on every span: `tags['cursor.conversation_id']` (session), `tags['cursor.generation_id']`, `tags['cursor.user_email']`, `tags['cursor.cursor_version']`, `tags['gen_ai.request.model']` (skip `'unknown'`), `$l.applicationName`, `$l.subsystemName`. Per event:

| Span (`$l.operationName`) | Fields |
|---|---|
| `cursor.beforeSubmitPrompt` | `cursor.prompt`, `cursor.prompt_length` (characters, always the real length) |
| `cursor.afterAgentResponse`, `cursor.afterAgentThought` | `cursor.text`, `cursor.response_lines`, `cursor.duration_ms`; `afterAgentResponse` only adds `cursor.thinking_ms` (prompt to response) |
| `cursor.preToolUse` | `gen_ai.tool.name`, `cursor.tool_use_id`, `cursor.tool_input`, `cursor.agent_message` |
| `cursor.postToolUse`, `cursor.postToolUseFailure` | `gen_ai.tool.name`, `cursor.tool_use_id`, `cursor.tool_input`, `cursor.duration_ms`; success adds `cursor.tool_output`; failure adds `cursor.error`, `cursor.failure_type`, `cursor.is_interrupt`, `error.type="tool_failure"` |
| `cursor.beforeShellExecution`, `cursor.afterShellExecution` | `cursor.shell_command`, `cursor.cwd`, `cursor.exit_code`, `cursor.shell_output`, `cursor.sandbox`, `cursor.duration_ms`; non-zero exits add `error.type="shell_failure"` |
| `cursor.beforeMCPExecution`, `cursor.afterMCPExecution` | `gen_ai.tool.name`, `peer.service` (MCP server or URL), `cursor.tool_input`, `cursor.result_json`, `cursor.duration_ms` |
| `cursor.beforeReadFile`, `cursor.afterFileEdit` | `cursor.file_path`; edits add `cursor.edit_count`, `cursor.lines_added`, `cursor.lines_deleted`, `cursor.lines_net` |
| `cursor.subagentStart`, `cursor.subagentStop` | Both: `cursor.subagent_type`, `cursor.task`. Start adds `cursor.subagent_id`, `cursor.subagent_model`, `cursor.parent_conversation_id`, `cursor.git_branch`, `cursor.is_parallel_worker`. Stop has no subagent id, so start and stop spans can't be paired; stop adds `cursor.status`, `cursor.description`, `cursor.summary`, `cursor.message_count`, `cursor.tool_call_count`, `cursor.loop_count`, `cursor.modified_file_count`, `cursor.duration_ms`, `error.type="subagent_error"` on failure |
| `cursor.sessionStart`, `cursor.sessionEnd` | Both: `cursor.session_id`, `cursor.is_background_agent`. Start adds `cursor.composer_mode`; end adds `cursor.reason`, `cursor.final_status`, `cursor.duration_ms`, `cursor.error` and `error.type="session_error"` on failure |
| `cursor.preCompact` | `cursor.context_tokens`, `cursor.context_window_size`, `cursor.context_usage_pct`, `cursor.compact_trigger`, `cursor.message_count`, `cursor.messages_to_compact`, `cursor.is_first_compaction` |
| `cursor.stop` | `cursor.status`, `cursor.loop_count`, `cursor.agent_runaway` (set when `loop_count` > 20), `cursor.session_duration_ms` (time since the hook first saw the conversation) |

`cursor.prompt` and `cursor.text` are `[MASKED]` by default; the hook sends the text (up to 4,000 characters) only when `CURSOR_MASK_PROMPTS=false`. A field is present only when Cursor sends it: `cursor.cwd`, `cursor.git_branch` and `cursor.thinking_ms` are often missing, so check with `count(tags['<field>'])` before relying on one. There are no cost fields. The only token field is `gen_ai.usage.input_tokens` on `cursor.preCompact`, which is the context size at compaction, not usage.

- **Session** = a distinct `cursor.conversation_id`; **user** = `cursor.user_email`; **model** = `gen_ai.request.model` without `'unknown'`.
- **Lines** = `cursor.lines_added` and `cursor.lines_deleted` (cast `:number`) on `cursor.afterFileEdit` spans.
- **Tool calls**: pre-tool, post-tool and the MCP before/after spans all carry `gen_ai.tool.name`, so counting every span with a tool name overcounts: about 2x, more with MCP, and `CURSOR_OMIT_PRE_TOOL_USE_SPANS=true` drops only the pre-tool spans. Count only `$l.operationName` in `cursor.postToolUse` and `cursor.postToolUseFailure`. One MCP call gives 4 named spans: `preToolUse` and `postToolUse` as `MCP:<tool>`, and `beforeMCPExecution` and `afterMCPExecution` as `<tool>`.
- **Runtime** = per conversation, the last minus the first span timestamp inside the window (`$m.timestamp` in ns), summed. It is wall-clock time and includes idle gaps (one conversation can span days), so say so when you report it. Scope a user with a filter on `tags['cursor.user_email']` before any `groupby` or `aggregate`.

## Caveats

- **Billed spend** comes from the team key (`cursor_event_cost_usd` for a window on every plan, `cursor_member_daily_spend_usd` on Enterprise, `cursor_member_spend_gross_usd` for the cycle) or the org key (`cursor_org_pooled_usage_usd`, `cursor_org_member_contract_spend_usd`). Answer "how much did we spend" from these.
- `cursor_event_cost_usd` is what Cursor charged per event (actually billed cost, not a list-price estimate). `billing_mode` says whether the call was token-based; events that are not token-based still carry their charge, and only seat-based Bugbot reads $0. `cursor_event_list_price_usd` is list price, not a charge.
- Gross versus overage: `cursor_member_spend_gross_usd` is all cycle-to-date spend; `_overage_usd` is the part past the member's included amount. Both come from `/teams/spend`, are always cycle-to-date and ignore the time range.
- Per-repo cost is an allocation, not metered data. Conversation-insight splits per user and group are also estimated, and commit types from branch prefixes are approximate. Say so when you report them.
- Hook spans have **no cost and no usage tokens**. `cursor.prompt_length` is prompt text length; never report it as tokens or add it to cross-agent token totals.
- Service-account usage (Bugbot and service accounts; events with a `service_account` label) is not a person's usage, even when the row also carries an `email` (Cursor sends the service account's own address): report it separately, as service accounts. Usage made with a personal API key (`kind="User API Key"`, no `service_account` label) carries the key owner's `email` and counts as that person's usage.
- Requests (`cursor_requests_total`) and messages (`cursor_user_model_messages_total`) are different quantities. Don't mix them.
- Privacy mode can block `cursor_events_total` and other event metrics while other team-key families still have data.
