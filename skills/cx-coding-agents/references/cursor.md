# Cursor

What data exists depends on **how the customer integrated Cursor** and on **their Cursor plan**. Check which integrations are connected first and read the `CURSOR` entry. The API-key integrations feed **PromQL metrics** (`cursor_*`), which the Coralogix collector writes from Cursor's Admin, Analytics, AI Code Tracking and organization APIs. The Coralogix hook feeds **spans**. AI Center reads Cursor cost and usage from the metrics, for Cursor alone and across agents.

## Plans and keys

Read the plan from `cursor_integration_info{plan}` (`team` or `enterprise`); the plan is per team. `cursor_plan_team` and `cursor_plan_enterprise` carry the plan in the metric name and have no `plan` label. Treat the account as a Team plan only when every team's latest plan is `team`.

- **Team plan**: exactly one team key and never an org key. It gets members, member spend, daily usage, usage events, audit logs and team directory groups. It has **no** Analytics API (`cursor_user_*`, conversations, DAU, models, MCP, client versions), no AI Code Tracking (commits, repositories), no Bugbot, no `/teams/groups` (daily spend, billing groups, billing cycle), no model access and no repo blocklist. Team series carry no `team_name` or `organization`.
- **Enterprise plan**: one or more team keys (one per team) plus a required org key. It gets everything above plus the Enterprise-only families, when Cursor serves them to the key; a refused family has no series, which means not available, not zero. The org key adds the organization APIs: `/organizations/pooled-usage` (pooled budget), `/organizations/spend` (contract spend per member), `/organizations/members` (members, roles and team membership) and `/organizations/groups` (organization directory groups). An Enterprise integration with no org key was saved before the org key became required; it still gets every team-key family.

Most recipes below are **Enterprise only**; each section says so. With several teams, every team series has `team_id` (and `team_name` when the org key resolves it): sum across teams for the organization, or group `by (team_id, team_name)` per team.

## Integration types

| Type | Set up by | Data it provides | Cost fidelity | Notable gaps |
|---|---|---|---|---|
| `VENDOR_TEAM_API`, Team plan | One Cursor team admin key | Usage events (cost, tokens, models, conversations), member spend and limits for the cycle, roster, daily usage (activity flag, requests, accepted lines, tab), audit counters, team directory groups | **Billed**: `cursor_event_cost_usd` per event, cycle-to-date gross spend and overage | No analytics, work types, DAU, commits, repositories, Bugbot, billing groups, daily spend, model access or org budget; per-repo cost is impossible |
| `VENDOR_TEAM_API`, Enterprise plan | One Cursor team admin key per team | Everything on the Team plan, plus analytics (messages per model, agent and tab lines, MCP, skills, commands, Plan and Ask mode, conversation insights and work types, DAU, client versions), AI Code Tracking (commits, committed lines by AI surface, per repository and branch), Bugbot, billing groups and daily spend, model access, repo blocklist | **Billed**: the same, `cursor_event_cost_usd` per event (`cursor_member_daily_spend_usd` is only a cross-check). **Estimated**: per-repository and directory-group splits | No pooled org budget without the org key; no conversation-to-repository link |
| `VENDOR_ORG_API` (Enterprise only) | Cursor organization admin key, covering all teams | Pooled usage (and limit and remaining when a pool exists), per-team budget limits (when set), contract dates, contract spend per member, organization members and roles, team membership, organization directory groups. It also adds `organization` and `team_name` to every team series | **Billed**: `cursor_org_pooled_usage_usd` (contract-period running total), `cursor_org_member_contract_spend_usd` | Contract-level only, ignores the time window; no per-event, per-model or activity data of its own |
| `CORALOGIX_HOOK` (any plan) | Coralogix Cursor hook on developer machines | Spans (`$l.serviceName == 'cursor-agent'`): prompts and responses, tool, shell and MCP calls, file reads and edits, subagents, sessions, compaction, errors (fields under Hook recipes) | **None**: no cost and no usage tokens | No spend, usage tokens, Bugbot, seats or commits; covers only machines with the hook; marked automatically when `cursor-agent` spans arrive |

A type that could not be verified because its probe failed: treat it as unknown and still try its queries.

### Answering by integration

- **Hook only**: say plainly that Cursor cost and token data are not available; offer sessions, users, models, tools and lines from spans. Never report `cursor.prompt_length` as tokens.
- **Team plan**: answer cost, users, models, tokens, sessions, daily activity and limits (see "Team plan recipes"). Say that analytics, work types, commits, repositories, Bugbot and billing groups need Cursor Enterprise.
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
| Hook | `source spans \| filter $l.serviceName == 'cursor-agent'` | Prompts and responses, tool, shell and MCP calls, file reads and edits, subagents, sessions, compaction, errors (DataPrime) |

Read metrics with PromQL instant or range queries. The APIs have no per-conversation `cwd` or `git_branch`; the hook can carry `cursor.cwd` on shell spans and `cursor.git_branch` on subagent spans, but only when Cursor sends them (often missing).

### Probes (for a type that could not be verified)

```promql
count(last_over_time(cursor_events_total[30d]) or last_over_time(cursor_member_spend_gross_usd[30d]) or last_over_time(cursor_requests_total[30d]) or last_over_time(cursor_ai_code_lines_total[30d]))
```

Team-key data exists if this is greater than 0. Integration probes: `count(max_over_time(cursor_member_info[10d]))` (team key, every plan), `count(max_over_time(cursor_org_members[10d]))` (org key, with or without a pool). Hook:

```dataprime
source spans | filter $l.serviceName == 'cursor-agent' | aggregate count() as spans
```

## Metric rules (read before querying)

- Every metric is a **gauge, never a cumulative counter**, even when its name ends in `_total`: it holds a per-bucket or per-day value, or a current level. Use `sum_over_time`, `last_over_time` or `max_over_time` (see the grains below). **Never** use `rate()` or `increase()`.
- Read each metric according to its grain:
  - **Event metrics** (`cursor_event_*`, `cursor_events_total`, audit counters): `sum(sum_over_time(M{<f>}[<window>]))`, run as an instant query at the window end. A bare `[7d]` is a rolling window ending now; for calendar days, pin the event's UTC day with `sum(sum_over_time(M{date=~"<D>",<f>}[<L>]))`.
  - **Snapshot / level metrics** (`cursor_member_spend_*`, `cursor_member_*_limit_usd`, `cursor_member_*_percent_used`, `cursor_member_fast_premium_requests_total`, `cursor_member_info`, `cursor_group_members`, `cursor_group_member_info`, `cursor_billing_cycle_*`, `cursor_org_*`): `sum(last_over_time(M{<f>}[26h]))`. These are current state (cycle-to-date or contract-to-date), not windowed.
  - **Date-labeled daily metrics**: almost every daily metric carries a `date="YYYY-MM-DD"` label, and Cursor re-reads days. **Do not sum over time.** Pin the days and take the last value:
    `sum(last_over_time(M{date=~"2026-10-14|2026-10-15|…",<f>}[<lookback>]))`, run as an instant query at **now**. Set `<lookback>` from the first day to now plus about 26h; for a 7-day window, `9d` is safe. Summing over time double-counts.
    The conversation-insights metrics (`cursor_*conversation*`) carry `date` too, but each date is written once, so `sum_over_time` over the window also works for them. `cursor_bugbot_repos` has no `date` label.
- Common labels: `team_id` and, with an org key, `team_name` and `organization`. `cx_application_name` and `cx_subsystem_name` exist only when the integration set them. Org-wide series (`cursor_org_pool_*`, `cursor_org_contract_*`, `cursor_org_members`, organization-scope directory groups) have no `team_id`. Per-team org series (`cursor_org_pooled_usage_usd`, `cursor_org_team_budget_limit_usd`, `cursor_org_member_contract_spend_usd`, `cursor_org_team_membership_info`) have `team_id`.
- To scope to an application or subsystem, add the `cx_application_name` / `cx_subsystem_name` matchers and take the roster from `cursor_member_info` with the same matchers, as AI Center does.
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
| `cursor_user_mcp_usage_total` / `cursor_user_skill_usage_total` / `cursor_user_command_usage_total` | `email` + `tool_name, mcp_server_name` / `skill_name` / `command_name` | Invocations (Enterprise) |
| `cursor_user_plan_usage_total` / `cursor_user_ask_mode_usage_total` | `email, model` | Plan mode / Ask mode usage (Enterprise) |
| `cursor_active_users_total`, `_cli`, `_cloud_agent`, `_bugbot` | (date only) | Team DAU (Enterprise) |
| `cursor_model_distinct_users` / `cursor_client_version_users` | `model` / `client_version` | Distinct users per model / per client version, per day (Enterprise; never sum days) |
| `cursor_bugbot_reviews_total`, `cursor_bugbot_issues_total`, `cursor_bugbot_review_findings_total`, `cursor_bugbot_review_cost_usd` | `repo_name, dry_run, publication_status` / `repo_name, severity, state` / `repo_name, dry_run, severity, resolution_status` / `repo_name, dry_run, publication_status` | Bugbot (Enterprise; cost only when Cursor reports it) |
| `cursor_group_member_info` | `group_id, group_name, directory_group_id, is_unassigned, user_id, name, email` (no `date`) | Billing-group membership, current members only (Enterprise) |
| `cursor_directory_group_member_info` / `cursor_directory_group_members` | `group_scope` (`team` or `organization`), `group_id, group_name, user_id, email` / count per group | SSO directory groups. Team scope on every plan, organization scope with the org key |
| `cursor_model_access_enabled` / `cursor_model_access_new_default` | `provider, provider_name, model, provider_enabled` / `scope` (`provider` or `model`), `state` | Model access policy, 1 or 0 per model (Enterprise). No series means access is unrestricted |
| `cursor_org_team_membership_info` / `cursor_org_members` | `team_id, team_role, team_name` / `organization_role` (a count) | A 1 flag per team and team role, with no user labels, so it can't count or list members / members per organization role (org key). Count members with `cursor_org_members` |

Also available: team-level `cursor_agent_*` (no `email`), `cursor_bugbot_prs_reviewed` / `cursor_bugbot_pr_reviews_total` / `cursor_bugbot_issues_snapshot` (the Bugbot summary series), and `cursor_repo_blocklist_rules{repo_url}`.

`dimension` values for the conversation metrics: `intents` (Ask, Plan, Task Automation, Write Code), `complexity` (trivial/low/medium/high), `categories` (Bug Fixing & Debugging, New Features, Code Refactoring, Testing, …), `guidanceLevels` (low/medium/high), `workTypes` (`bug`, `ktlo`, `new_feature`).

**Audit counters** (every plan, hourly; labels `user_email, ip_address, date`, except `cursor_member_added_total`, which has no `user_email`, and `cursor_mcp_config_events_total`, which has no `ip_address`): `cursor_audit_events_total{event_type}` (all events), `cursor_login_attempts_total{success, login_type}`, `cursor_logout_total`, `cursor_member_added_total`, `cursor_member_removed_total`, `cursor_role_changes_total{old_role, new_role}`, `cursor_team_api_key_events_total`, `cursor_user_api_key_events_total`, `cursor_service_account_key_events_total`, `cursor_service_account_events_total`, `cursor_org_api_key_events_total`, `cursor_spend_limit_changes_total`, `cursor_privacy_mode_changes_total`, `cursor_team_settings_changes_total{setting_name}`, `cursor_team_rule_events_total`, `cursor_team_hook_events_total`, `cursor_team_command_events_total`, `cursor_mcp_config_events_total`, `cursor_cloud_agent_setting_changes_total`.

## Query recipes (metrics, PromQL)

`<f>` stands for optional matchers such as `email="a@b.com"`. `<D>` stands for the window's dates, for example `date=~"2026-10-14|…|2026-10-20"`. Date-labeled reads run at now with lookback `<L>`, for example `9d`.

### Cost and spend (every plan unless tagged)

```promql
sum(sum_over_time(cursor_event_cost_usd{service_account=~"|none",<f>}[7d]))
```

Member spend in the window: AI Center's headline Cursor cost. Group by `email` for top spenders. On Enterprise, `sum(last_over_time(cursor_member_daily_spend_usd{<D>,<f>}[<L>]))` is the billed daily spend (group by `group_name` for billing groups); it runs a few percent above event cost.

```promql
sum by (model) (sum_over_time(cursor_event_cost_usd{<f>}[7d]))
sum by (service_account) (sum_over_time(cursor_event_cost_usd[7d]))
```

Event cost by model. Swap `model` for `email`, `kind`, `max_mode` or `conversation_id`. The second row is service-account spend; human events carry no `service_account` label, so drop the row with no label.

```promql
sum(last_over_time(cursor_member_spend_gross_usd[26h]))
sum(last_over_time(cursor_member_spend_overage_usd[26h]))
sum(last_over_time(cursor_member_effective_limit_usd[26h]))
```

Cycle-to-date gross spend, overage and limit. Add `by (email)` for per-member values. The cycle start is `cursor_billing_cycle_start_seconds` (Enterprise, with `cursor_billing_cycle_end_seconds`), otherwise `cursor_subscription_cycle_start_seconds` (epoch seconds). When a member has no limit (usual on Team plans), report `cursor_member_total_percent_used` (and `_auto_` / `_api_`, 0-100) instead.

**Cost by group**: for billing groups (Enterprise) use `cursor_member_daily_spend_usd` by `group_name`; it is dated, so members who moved or left are attributed to the group they were in that day (`is_former="true"`). Joining `cursor_event_cost_usd` to `cursor_group_member_info` or `cursor_directory_group_member_info` by `email` uses **current** membership: a member who moved is counted entirely in their current group, members who left or are in no group drop out, and a member in several groups counts in each. Label such splits as based on current membership. Directory groups are SSO groups with their own ids; the email join is the only way to cost them.

**Org pooled budget (org key)**: `cursor_org_pool_enabled`; when it is 1, also `cursor_org_pool_limit_usd` and `cursor_org_pool_remaining_usd`. `cursor_org_pooled_usage_usd` (a running total for the contract period, by `team_id`), `cursor_org_team_budget_limit_usd` (only when a team budget is set), `cursor_org_contract_start_seconds` and `cursor_org_contract_end_seconds`. Per-member contract spend: `cursor_org_member_contract_spend_usd` by `email, team_id`. Read each with `sum(last_over_time(M[26h]))` at now; they ignore the time window.

**Cost per repository** (Enterprise) is an *estimate* (label it "Estimated, not metered"): billing events carry no repo. For each member, take window `cursor_event_cost_usd` by `email` and split it across repos in proportion to that member's `cursor_ai_code_total_lines_added_total` by `email, repo_name`. Members with no committed lines are left out. A Team plan has no per-repository cost at all.

**Bugbot cost** (Enterprise): Bugbot events carry `service_account="bugbot"` and no `email`. Usage-based Bugbot is billed as token-based events (`billing_mode="true"`) with real cost in `cursor_event_cost_usd`; seat-based Bugbot events read $0 and the cost is in `cursor_bugbot_review_cost_usd`. Per UTC day, use the events if any `cursor_events_total{service_account="bugbot",billing_mode="true"}` exists that day, otherwise `cursor_bugbot_review_cost_usd`. Never add both.

### Tokens (every plan)

```promql
sum by (token_type) (sum_over_time(cursor_event_tokens_total{<f>}[7d]))
sum by (model, token_type) (sum_over_time(cursor_event_tokens_total{<f>}[7d]))
sum by (email) (sum_over_time(cursor_event_tokens_total{<f>}[7d]))
```

Use `sum(sum_over_time(...[1h]))` as a range query (step `1h`) for trends.

### Team plan recipes

On a Team plan only usage events, spend, members, daily usage, audit and team directory groups exist. Use:

- Cost, models, users per model, tokens, sessions: `cursor_event_*` and `cursor_events_total` by `model`, `email` or `conversation_id` (the cost, token, model row 2 and session recipes work as written).
- Messages: `cursor_requests_total` by `surface`, labelled as requests.
- Accepted agent lines: `cursor_accepted_lines_added_total` + `cursor_accepted_lines_deleted_total`.
- Agent acceptance rate: `cursor_accepts_total / cursor_applies_total`. Tab acceptance rate: `cursor_tab_accepts_total / cursor_tab_suggestions_total`.
- Client versions: `count by (client_version) (max by (email, client_version) (last_over_time(cursor_member_active{<D>}[<L>])) > 0)`.
- Limits and cycle: `cursor_member_*_percent_used`, `cursor_subscription_cycle_start_seconds`.

### Work types, intents, and modes (Enterprise)

```promql
sum by (value) (sum_over_time(cursor_user_conversation_total{dimension="workTypes",<f>}[7d]))
```

Work Type Mix: bug, KTLO or new feature. Use `dimension="intents"`, `"categories"`, `"complexity"` or `"guidanceLevels"` for the other breakdowns. **Always pin `dimension`**: values such as `low` and `high` appear in several dimensions.

```promql
sum(sum_over_time(cursor_user_conversation_total{dimension="intents"}[7d]))
```

Total conversations. Each conversation is counted once per dimension, so scope to `intents` to avoid counting it several times. The dimensions cover different subsets (for example `workTypes` classifies far fewer conversations than `intents`), so compute each dimension's shares against its own total. The per-user metrics cover current members only; with no user or group filter, `cursor_conversation_total{dimension, value}` (no `email`) covers everyone.

```promql
sum by (subcategory) (sum_over_time(cursor_user_conversation_subcategory_snapshot[7d]))
sum by (model) (last_over_time(cursor_user_plan_usage_total{<D>}[<L>]))
sum by (model) (last_over_time(cursor_user_ask_mode_usage_total{<D>}[<L>]))
```

Subcategories, Plan mode usage and Ask mode usage.

**Work nature from branches**: `sum by (branch_name) (last_over_time(cursor_commits_total{<D>}[<L>]))`. Bucket each branch by its prefix before the first `/`: `feat`/`feature` → feat; `fix`/`bugfix`/`bug` → fix; `hotfix`; `chore`; `refactor`; anything else → other.

### Top users

```promql
topk(10, sum by (email) (sum_over_time(cursor_event_cost_usd{service_account=~"|none"}[7d])))
topk(10, sum by (email) (last_over_time(cursor_member_daily_spend_usd{<D>}[<L>])))
sum by (email) (last_over_time(cursor_commits_total{<D>}[<L>]))
sum by (email) (last_over_time(cursor_user_lines_total{source="agent",outcome="accepted",<D>}[<L>]))
```

The rows are member cost (AI Center's member cost, every plan), billed daily spend, commits and accepted agent lines (rows 2-4 Enterprise). A missing `email` bucket is Bugbot or service-account usage, not a person. Get names and roles from `last_over_time(cursor_member_info[26h])`.

### Top repositories (Enterprise)

```promql
topk(10, sum by (repo_name) (last_over_time(cursor_ai_code_total_lines_added_total{<D>}[<L>])))
sum by (repo_name) (last_over_time(cursor_commits_total{<D>}[<L>]))
sum by (repo_name) (last_over_time(cursor_ai_code_lines_total{direction="added",surface=~"tab|composer",<D>}[<L>]))
```

The rows are lines added, commits and AI-authored lines per repo.

### Models

```promql
sum by (model) (last_over_time(cursor_user_model_messages_total{<D>,<f>}[<L>]))
count by (model) ((sum by (model, email) (sum_over_time(cursor_events_total[7d]))) > 0)
```

Messages per model (Enterprise), then distinct users per model (every plan). Model cost, tokens and requests are covered by the `cursor_event_*` metrics grouped `by (model)`. Committed AI lines per model (Enterprise): `sum by (model) (last_over_time(cursor_ai_code_commit_range_lines_total{<D>}[<L>]))`.

### Sessions (conversations, every plan)

```promql
topk(20, sum by (conversation_id, email) (sum_over_time(cursor_event_cost_usd[7d])))
```

Most expensive conversations. Join the same shape on `cursor_event_tokens_total`, `cursor_event_request_units_total` and `cursor_events_total`, and use `count by (conversation_id, model)` to list the models in each conversation. Ignore `conversation_id="null"` (and an empty id): it is one bucket of events not tied to a chat, such as Bugbot reviews, not a conversation.

### Tools, MCP, skills, and commands (Enterprise)

```promql
sum by (mcp_server_name) (last_over_time(cursor_user_mcp_usage_total{<D>}[<L>]))
sum by (tool_name) (last_over_time(cursor_user_mcp_usage_total{<D>}[<L>]))
sum by (skill_name) (last_over_time(cursor_user_skill_usage_total{<D>}[<L>]))
sum by (command_name) (last_over_time(cursor_user_command_usage_total{<D>}[<L>]))
```

Hook usage has no metric; only audit config events exist.

### Code impact

```promql
sum by (surface) (last_over_time(cursor_ai_code_lines_total{<D>}[<L>]))
```

Enterprise. AI share of committed lines = (`tab` + `composer`) / all surfaces, with added and deleted lines both counted (as AI Center and Cursor do; add `direction="added"` for added lines only). Keep `unattributed` in the denominator; never count it as AI, and never compute AI as total minus `non_ai`.

```promql
sum(last_over_time(cursor_user_lines_total{source="agent",outcome="accepted",<D>}[<L>]))
sum(last_over_time(cursor_tab_accepts_total{<D>}[<L>])) / sum(last_over_time(cursor_tab_suggestions_total{<D>}[<L>]))
sum(last_over_time(cursor_accepted_lines_added_total{<D>}[<L>]))
sum(last_over_time(cursor_commits_total{<D>}[<L>]))
```

The rows are accepted agent lines (Enterprise), tab acceptance rate (every plan), accepted lines added (every plan) and commits (Enterprise). For the agent diff acceptance rate, divide `cursor_user_agent_diffs_accepted_total` by `cursor_user_agent_diffs_suggested_total` (Enterprise); on a Team plan see "Team plan recipes".

```promql
sum by (file_extension) (last_over_time(cursor_ai_change_file_lines_added_total{change_source=~"composer|COMPOSER",<D>}[<L>]))
```

Agent lines by language (Enterprise).

### Adoption and active users

```promql
max(sum by (date) (last_over_time(cursor_active_users_total{<D>}[<L>])))
```

Peak DAU in the window (Enterprise). Never sum days. Also available: `_cli`, `_bugbot` and `_cloud_agent`.

```promql
count((max by (email) (last_over_time(cursor_member_active{<D>}[<L>]))) > 0)
```

Active members in the window, from Cursor's daily-usage flag (every plan). AI Center's Cursor active members and idle seats count this. For a cross-agent active-user count, count a member as active if the flag is set **or** they have any usage events **or** member cost above 0, as AI Center does. Idle seats = roster members (`cursor_member_info`, `is_removed!="true"`) with no `cursor_member_active > 0` over 30 days.

```promql
count by (client_version) (max by (email, client_version) (last_over_time(cursor_member_active{<D>}[<L>])) > 0)
```

Distinct members per client version in the window (every plan), as AI Center counts them. `cursor_client_version_users` is users per version per day (Enterprise): read one day at a time and never sum days.

### Bugbot (Enterprise)

Reviews: `cursor_bugbot_reviews_total` (where `dry_run="true"` means unpublished). Issues: `cursor_bugbot_issues_total{state="found"|"resolved"}` by `severity` or `repo_name`. All are date-labeled. AI Center's Bugbot summary reads `cursor_bugbot_prs_reviewed`, `cursor_bugbot_pr_reviews_total` and `cursor_bugbot_issues_snapshot{state}`. For cost see "Bugbot cost" above.

### Key insights (AI Center thresholds)

Cost-per-request, concentration and model insights use the selected window. `membersLimited` and `overageRunning` read cycle-to-date snapshots. `dailySpendSpike` uses member event cost per UTC day over the 7 complete days ending yesterday; `agentRequestsSpike` uses 7 days ending at the window end. KTLO, bug, feature and emerging-topic checks compare two date-labeled weeks ending yesterday. Idle seats use 30 days. Both spikes are per member: the latest day against that member's mean over the other days.

On a Team plan these 15 do not apply: autonomousComplexWork, ktloShareRising, unmanagedRepoSpend, bugbotReviewsUnpublished, bugWorkDominant, bugShareRising, featureWorkSqueezed, workMixSplitByGroup, simpleWorkDominant, heavilyGuidedWork, testingUnderRepresented, emergingTopic, infraToilHeavy, manualCodeReviewLoad, askModeOnPremium. There, rejectionChurn uses `cursor_accepts_total / cursor_applies_total`, and singleModelDependency and modelMixByGroup use `cursor_events_total`.

| Insight | Rule (from code) |
|---|---|
| membersLimited | A member's gross spend has reached their effective limit |
| overageRunning | Total overage is at least $10 |
| dailySpendSpike | A member's latest day of event cost is at least 3× their mean over the earlier days and at least $10 (critical at 9×) |
| agentRequestsSpike | `cursor_requests_total{surface="agent"}` is at least 5× and at least 50/day (critical at 15×) |
| costPerRequestJump | Cost per request unit is at least 3× the previous window, with at least 20 units in both windows and at least $20 now (critical at 6×) |
| costConcentration | A member's event cost is at least 10× the average spender's |
| expensiveModelConcentration | Expensive models carry at least 50% of cost |
| maxModePremium | The `max_mode="true"` share of cost is at least 2.5× its share of events |
| cacheUnderUsed | `cache_read` / (`input` + `cache_read` + `cache_write`) is below 60% (needs an input side of at least 100k tokens) |
| heavyConversations | A conversation costs at least 10× the average and at least $100 |
| idleSeats | More than 30% of seats are idle over 30 days |
| staleClients | At least 30% of active members are 2 or more releases behind |
| rejectionChurn | Agent diffs accepted are below 50% of suggested (needs at least 200 suggested) |
| autonomousComplexWork | `complexity=high` is at least 40%, and `guidanceLevels=low` is at least 50% (from `cursor_user_conversation_snapshot`) |
| ktloShareRising | KTLO share is at least 40% and above the previous week |
| bugbotReviewsUnpublished | Dry-run reviews are at least 30% of all reviews |
| unmanagedRepoSpend | Estimated cost on unmanaged repos is at least 10% (needs repo prefixes configured) |
| bugWorkDominant | Bug share is at least 60%, with at least 500 conversations and a window of at least 7 days |
| bugShareRising | This week's bug share is at least 40% and up at least 15 points; each week needs at least 300 conversations |
| featureWorkSqueezed | `new_feature` share is at most 15% and down at least 10 points |
| workMixSplitByGroup | A group's KTLO share is at least 25 points above the rest; the group needs at least 8 active members and 200 conversations, the org at least 500 |
| simpleWorkDominant | `trivial` + `low` complexity is at least 70% |
| heavilyGuidedWork | `guidanceLevels=high` is at least 60% |
| testingUnderRepresented | Bug Fixing is at least 25% while Testing is at most 5% |
| emergingTopic | A category grows at least 4× week over week, with at least 100 now, 25 before, and a 10% share |
| infraToilHeavy | Configuration + DevOps categories are at least 30% |
| manualCodeReviewLoad | Code Review is at least 15% while Bugbot reviewed at most 10 PRs |
| unwatchedAutomationSpend | Cloud-agent + headless + non-Bugbot service-account cost is at least 25%, with at least $1,000 total |
| singleModelDependency | One chosen model is at least 90% of usage, with at least 5,000 uses (routers and bots excluded) |
| modelMixByGroup | A group's premium-model share is at least 25 points above the rest; the group needs at least 8 members and $1,000 |
| askModeOnPremium | At least 60% of Ask-mode uses are on premium models and at least 15 points above the org's premium share, with at least 1,000 uses |

## Hook recipes (spans, DataPrime; `CORALOGIX_HOOK`)

Every query starts with `source spans | filter $l.serviceName == 'cursor-agent'`. Each hook event is one span, named `cursor.<event>` in `$l.operationName`. Fields on every span: `tags['cursor.conversation_id']` (session), `tags['cursor.generation_id']`, `tags['cursor.user_email']`, `tags['cursor.cursor_version']`, `tags['gen_ai.request.model']` (skip `'unknown'`), `$l.applicationName`, `$l.subsystemName`. Per event:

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

```dataprime
source spans | filter $l.serviceName == 'cursor-agent' | filter tags['cursor.conversation_id'] != null
| aggregate distinct_count(tags['cursor.conversation_id']) as totalSessions, distinct_count(tags['cursor.user_email']) as uniqueUsers
```

```dataprime
source spans | filter $l.serviceName == 'cursor-agent' | filter $l.operationName == 'cursor.afterFileEdit'
| create user from tags['cursor.user_email'] | create linesAdded from tags['cursor.lines_added']:number
| create linesDeleted from tags['cursor.lines_deleted']:number
| groupby user aggregate sum(linesAdded) as totalLinesAdded, sum(linesDeleted) as totalLinesRemoved
| sort by totalLinesAdded desc | limit 10
```

```dataprime
source spans | filter $l.serviceName == 'cursor-agent' | filter tags['gen_ai.request.model'] != null && tags['gen_ai.request.model'] != 'unknown'
| create model from tags['gen_ai.request.model']
| groupby model aggregate count() as spanCount, distinct_count(tags['cursor.conversation_id']) as sessions | sort by spanCount desc
```

```dataprime
source spans | filter $l.serviceName == 'cursor-agent' | filter tags['gen_ai.tool.name'] != null
| groupby tags['gen_ai.tool.name'] as toolName aggregate count() as callCount | sort by callCount desc | limit 10
```

Pre-tool, post-tool and the MCP before/after spans all carry `gen_ai.tool.name`, so `callCount` overcounts: about 2x, more with MCP, and `CURSOR_OMIT_PRE_TOOL_USE_SPANS=true` drops only the pre-tool spans. For real counts, filter to `$l.operationName` in `cursor.postToolUse` and `cursor.postToolUseFailure` before the `groupby`. One MCP call gives 4 named spans: `preToolUse` and `postToolUse` as `MCP:<tool>`, and `beforeMCPExecution` and `afterMCPExecution` as `<tool>`.

```dataprime
source spans | filter $l.serviceName == 'cursor-agent' | filter tags['cursor.conversation_id'] != null
| groupby tags['cursor.conversation_id'] as conversationId aggregate min($m.timestamp) as firstTs, max($m.timestamp) as lastTs
| create durationMs from (lastTs - firstTs):number / 1000000 | aggregate sum(durationMs) as totalRuntimeMs
```

Total runtime is the time from the first to the last span of each conversation inside the window. It is wall-clock time and includes idle gaps (one conversation can span days), so say so when you report it. To scope to one user, add `| filter tags['cursor.user_email'] == '<email>'` right after the first filter, before any `groupby` or `aggregate`.

## Caveats

- **Billed spend** comes from the team key (`cursor_event_cost_usd` for a window on every plan, `cursor_member_daily_spend_usd` on Enterprise, `cursor_member_spend_gross_usd` for the cycle) or the org key (`cursor_org_pooled_usage_usd`, `cursor_org_member_contract_spend_usd`). Answer "how much did we spend" from these.
- `cursor_event_cost_usd` is what Cursor charged per event (actually billed cost, not a list-price estimate). `billing_mode` says whether the call was token-based; events that are not token-based still carry their charge, and only seat-based Bugbot reads $0. `cursor_event_list_price_usd` is list price, not a charge.
- Gross versus overage: `cursor_member_spend_gross_usd` is all cycle-to-date spend; `_overage_usd` is the part past the member's included amount. Both come from `/teams/spend`, are always cycle-to-date and ignore the time range.
- Per-repo cost is an allocation, not metered data. Conversation-insight splits per user and group are also estimated, and commit types from branch prefixes are approximate. Say so when you report them.
- Hook spans have **no cost and no usage tokens**. `cursor.prompt_length` is prompt text length; never report it as tokens or add it to cross-agent token totals.
- Service-account usage (Bugbot, API keys; events with a `service_account` label) is not a person's usage: report it separately, as service accounts.
- Requests (`cursor_requests_total`) and messages (`cursor_user_model_messages_total`) are different quantities. Don't mix them.
- Privacy mode can block `cursor_events_total` and other event metrics while other team-key families still have data.
