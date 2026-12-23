---
name: cx-coding-agents
description: |
  Use this skill when the user asks about AI Center Coding Agents data, wants to
  reproduce or extend the Coding Agents dashboards, or asks questions about usage,
  cost, tokens, sessions, tools, code impact, users, models, spans, or logs for
  Claude Code, Codex, Cursor, Gemini CLI, or Copilot CLI used as developers' coding tools.
  Also covers Claude.ai chat usage, Cursor Bugbot (PR review findings, coverage),
  GitHub Copilot billing (net bill, seats), the team's pull requests (created, merged),
  spend and merged PRs per Jira ticket, epic or project (ROI), ChatGPT Enterprise
  workspaces (usage, credits, members), the OpenAI API Platform (usage, cost, projects,
  API keys), and the compliance (AISPM) posture of the OpenAI API Platform, Codex,
  ChatGPT and Cursor (audit logs, admin settings).
  Not for an AI application's own spans, even one whose app or subsystem is named after
  a coding tool (use cx-ai-center).
metadata:
  version: "1.0.0"
  internal: true
---

# AI Center - Code Agents

## When to use

How the organization uses AI coding assistants (Claude Code and Claude products, OpenAI Codex, Cursor, GitHub Copilot) and its OpenAI API Platform usage: cost, tokens, sessions, adoption, repositories, models, tools, work types, code impact and ROI. Not for the user's own GenAI applications (AI Center skill). Answer by querying the agents' telemetry.

Typical questions:
- **Cost**: total spend, breakdown by model, user, team/group, product, repository; spend trend; cost concentration.
- **Tokens**: input / output / cache split, by model or user, cache efficiency.
- **Adoption**: sessions, active users, seats used vs. assigned, inactive or dormant users.
- **Top N**: top users, top repositories, top models, most expensive sessions.
- **Work types**: what the agents are used for (bug fix, feature, refactor, and so on).
- **Code impact**: lines added/removed, commits, PRs, accepted vs. rejected edits, AI share of committed code.
- **Comparisons**: across agents, users, teams or time periods.
- **ROI**: spend per ticket, epic or project; top deliverers by merged PRs; high spend with low delivery; why a task, epic or developer cost so much or took so long; least efficient teams; AI vs. no-AI time to merge.

## Rules that always apply

1. Check which integrations are connected first. Integration types decide what data exists; a product that is not integrated has no data, not zero. If nothing is integrated, say Code Agents is not set up. If the question needs data the connected integrations don't provide, say so and name the integration that would provide it, instead of reporting zero.
2. Cost fidelity: say for every cost whether it is billed or an estimate. Never add different units (billed USD, list-price estimates, Codex credits, Copilot AI units).
3. Read the reference for every agent in the question before writing a query. Never guess a metric, label or field name.
4. OTel counters take increase(); vendor-API series (daily gauges and the Codex Compliance per-day counters) use the read pattern the reference gives.
5. Default to the last 7 days and say so. Vendor-API data lags about a day.
6. Filter only on labels that exist on that metric: a matcher on a missing label silently returns nothing.
7. Scope first: the agent(s), time range and filters (user, team/group, model, repository, application/subsystem). If the user names no agent, cover every integrated agent. Build each query from the reference's metrics, read pattern and definitions for an integration that exists, scoped to what was asked. An empty result for an integrated source means no activity in the window; an empty result for a source that isn't integrated means no data, not zero.
8. Answer: lead with the answer (number, ranking, trend), then break it down. State the data source, its integration, the time range and filters, and whether costs are billed or estimated. Use tables for breakdowns and rankings, and charts for trends when a visualization tool is available. Back every number with the query that produced it; never invent a field, metric or value. When data is missing, say what is available and propose the nearest supported question.

### Integration types

Each agent can be connected in one or more ways, and each way delivers different data.

| Integration type | What it is | Typical data |
|---|---|---|
| `NATIVE_OTLP` | The agent's own OpenTelemetry export, usually rolled out org-wide via MDM or the vendor's managed settings | Per-session metrics, logs or spans: tokens, sessions, tools, models, lines. Covers the machines the configuration reached |
| `CORALOGIX_HOOK` | A Coralogix hook the agent invokes as it works | Session to repository mapping, commits, PRs (Claude Code, Codex), or activity spans (Cursor) |
| `VENDOR_ANALYTICS_API`, `VENDOR_ADMIN_API`, `VENDOR_TEAM_API`, `VENDOR_ORG_API`, `VENDOR_GITHUB_APP` | The vendor's admin/analytics API, polled daily with an admin key | Org-wide, per-user, per-day usage and spend, seats and adoption. No per-session or per-repository detail |
| `VENDOR_COMPLIANCE_API` | The vendor's compliance/audit API | Identity, audit records, and for Codex per-session tokens |

Cursor's keys are the exception to "polled daily": they are polled every 15 minutes to hourly, and on Enterprise the team key carries per-conversation and per-repository detail (see cursor.md).

### Cost fidelity

Only some integrations report what the organization is actually billed. Before giving any cost figure, check which integration it comes from, and **when it is not billed spend, say explicitly that it is an estimate** and why:

| Agent | Billed cost | Estimate only | No cost |
|---|---|---|---|
| Claude Code / claude.ai | `VENDOR_ANALYTICS_API` (actual post-discount cost; Enterprise plans) | `NATIVE_OTLP`: public list price × tokens, excluding seat and plan pricing | `CORALOGIX_HOOK`; `VENDOR_ADMIN_API` and `VENDOR_COMPLIANCE_API` only prove an integration exists |
| Codex | OpenAI's cost ledger `openai_compliance_costs_usd{product="codex"}` when it exists (org-wide, per day; codex.md) | `VENDOR_ANALYTICS_API`: credits are the real usage unit; `cost_usd` is OpenAI's own list-price estimate. Per-session/repo $ from `VENDOR_COMPLIANCE_API` tokens is derived | `NATIVE_OTLP`, `CORALOGIX_HOOK` |
| Cursor | `VENDOR_TEAM_API` per-event cost (seat-based Bugbot events read $0; also the base of cost by group), and dated daily spend per member and billing group from `cursor_member_daily_spend_usd` (Enterprise); `VENDOR_ORG_API` for pooled org budget | per-repository and directory-group splits (Enterprise only) | `CORALOGIX_HOOK` (no cost and no tokens) |
| GitHub Copilot | `VENDOR_GITHUB_APP` billing (USD) | none | `NATIVE_OTLP` reports AI units / premium requests, not USD |
| OpenAI API Platform | `API_PLATFORM` (`VENDOR_ADMIN_API`): charged spend by project and line item | per-API-key and per-user cost (tokens × list price; the Costs API can't group by key) | `API_PLATFORM_COMPLIANCE` (keys and governance only) |
| Gemini CLI | none | tokens × a public list rate, computed by you | `NATIVE_OTLP` (`gemini_cli_*` metrics have no cost field) |

For example, if Claude Code has only `NATIVE_OTLP`, report its cost as "estimated at list price" and suggest connecting the Anthropic Analytics API for billed cost.

Each reference has an **Integration types** section with the exact data each type provides, and says which integration each metric, field and definition needs. Don't query data whose integration is missing. Tell the user what that integration would add.

### Signals

The data is spread over metrics, logs, spans and a custom dataset. Which ones exist depends on the integrations above:

| Signal | Used for | Query language |
|---|---|---|
| **OTel and hook metrics** (cumulative counters) | Claude Code (`claude_code_*`), repo-tracker hooks (`*_session_repo_info`, `codex_session_*`) | PromQL (instant for totals and rankings, range for trends) |
| **Vendor-API metrics** (daily gauges) | `anthropic_*`, `openai_analytics_codex_*`, `openai_compliance_*`, `openai_administration_*`, `cursor_*`, `github_copilot_*` | PromQL |
| **Logs** | Codex CLI OTel events (`service.name` `codex_cli_rs` / `codex-app-server`) | DataPrime |
| **Spans** | GitHub Copilot CLI, the Cursor hook (`cursor-agent`), Codex turn latency | DataPrime |
| **Claude Code OTel datasets** | Session events from its OTel log export: per-request cost, tokens and effort, prompts, responses (`default/ai.raw.anthropic.claude_code.logs`; events before 2026-11-10 in `ai.sessions.claude`, legacy name `ai_sessions_claude`), and spans for ROI (`default/ai.raw.anthropic.claude_code.spans`); see claude-code.md and roi.md | DataPrime |

**Counters and gauges need different PromQL.** OTel counters take `increase(...[<range>])`. Vendor-API gauges restate a daily value, so `increase` or `rate` over them gives wrong numbers. Cursor's gauges hold per-bucket values (15-minute or hourly), not a daily total. Codex Compliance `openai_compliance_*_total` series are per-day counters written in two forms. Use the read pattern the agent's reference gives (`max_over_time`, `last_over_time` or `sum_over_time`, often with `date` pinning). In a range query the point at T covers the step ending at T: key a daily or hourly row by T minus the step, or by the `date` label where the metric has one, and take a first-activity time as the first non-empty bucket inside the window.

### Cross-agent rules

- **Units differ; never add them together.** Billed USD, list-price estimates, Codex credits and Copilot AI units are different things (see Cost fidelity). Codex may hide cost entirely: a missing cost series means not exposed, not $0. Show one column per agent and unit, label each column billed or estimated, and add a total only of billed USD (see Definitions).
- **Tokens are not comparable everywhere.** The Cursor hook reports prompt length and the context size at compaction, not usage tokens; never treat either as a token count.
- **Populations can differ.** Vendor-API integrations cover every licensed seat. `NATIVE_OTLP` and `CORALOGIX_HOOK` cover the machines their configuration was distributed to, typically org-wide via MDM or the vendor's managed settings, so coverage is usually broad but can miss unmanaged machines. Don't assume a gap, but when both kinds exist and their user counts disagree, point out the difference as a possible rollout gap rather than adding or dividing across them.
- **Work types exist only for Cursor**, and only on its Enterprise plan (`cursor_user_conversation_total` dimensions `workTypes`, `intents`, `categories`, `complexity`, `guidanceLevels`). For other agents, say there is no work-type classification and offer the nearest proxy the reference names (product split, effort, tools, session content).
- **Repositories come from git hooks, span attributes, or, for Cursor, the team key's AI Code Tracking (Enterprise only)**, not every agent has them, and per-repo cost is usually apportioned (an estimate). Repository names may be raw git remote URLs; shorten them to `org/repo` for display.
- **Vendor-API data lags.** It is polled daily, and the current day is often missing or partial. Mention this when a trend drops off at the end. Cursor's current day is present but partial for most families; its conversation insights have closed days only (see cursor.md).
- **Users are keyed differently.** Most signals use email, while some `VENDOR_GITHUB_APP` metrics use the GitHub login. Match users across agents by email only when both sides carry it.

### Definitions

- **People (across agents)**: merge every agent's user rows (table below) on the trimmed, lowercased email; a user with no email (a Copilot login) is a row of its own. The count has no activity filter, so it includes Copilot seats with no activity: it is the answer to how many people used the agents, and the count of people with activity goes in one line. A multi-agent person has activity (sessions, tokens, cost, commits or lines above 0) on 2 or more agents.
- **Cost per user**: one agent's cost, in one unit, ÷ a user count from the same integration. Name the denominator: seats (licenses assigned), active users (any usage in the window; the default) or measured users (the users the cost source itself reports). Never divide one integration's cost by another integration's user count.
- **Total in USD**: billed USD is one unit, so billed amounts from different products may be added for the same window: Claude actual cost (Anthropic Analytics API), Cursor member event cost, the Codex cost ledger, GitHub Copilot billing net amount and OpenAI API Platform charged spend. Show the per-product columns next to the total and list what it leaves out. List-price estimates, Codex credits and Copilot AI units never go into it.
- **Lines**: line counts come at three stages: suggested (offered by the agent), accepted (taken into the working copy) and committed (in git). Compare agents only at the same stage and say which stage each number is. Accepted: Claude Code lines (OTel and the Analytics API), Cursor accepted lines, GitHub Copilot lines added. Suggested: Cursor suggested lines, GitHub Copilot lines suggested to add. Committed: Cursor AI Code Tracking. Codex lines (Analytics API and hook) do not state their stage: report them on their own.
- **Acceptance rate**: accepted ÷ offered, per agent. Each agent counts a different event, so never average or compare the rates as one measure: Claude Code edit-tool decisions (accept ÷ all decisions; Analytics API tool decisions: accepted ÷ (accepted + rejected)), Cursor agent diffs (accepted ÷ suggested) and tab completions (accepts ÷ suggestions), GitHub Copilot code acceptance activity ÷ code generation activity, Gemini CLI tool calls with decision `accept` or `auto_accept` ÷ all tool-call decisions.
- **Session**: one agent conversation. The id is Claude Code `session_id`, Codex `conversation.id` (the same value as the Compliance `session_id`), Cursor `conversation_id` and GitHub Copilot `gen_ai.conversation.id`. Codex Analytics threads, Anthropic Analytics sessions and Gemini CLI session counts are counts with no id. A cross-agent session total also counts claude.ai and Cowork chats in the Claude leg (table below); name the Claude Code-only figure. Compare session counts across agents only as conversations started; per-session cost and length depend on how each agent splits conversations.
- **Cache hit rate**: each agent's formula has a different denominator (some include cache writes, some count cached tokens inside input), so cache hit rates are not comparable across agents. Report each one with its agent's formula.
- **Gemini CLI cost**: Gemini CLI metrics (`gemini_cli_*`) carry no cost. Any $ is tokens × a public Gemini list rate that you compute: an estimate.

### Combining agents in one figure

Count each agent with its own definition, then add or merge the results. "API" is the vendor API; "OTel fill" is the Claude Code OTel value of users the Anthropic API does not report, never of users it does.

| Figure | Claude | Cursor | Codex | GitHub Copilot |
|---|---|---|---|---|
| User rows | API users (all products) + OTel fill users | members with activity | users with activity | every user in a per-user series, even at 0 |
| Active day | `anthropic_analytics_user_requests{product="claude_code"}` above 0, or an OTel fill session | `cursor_member_active`, events or cost above 0 | a `credits` series for that `date` | code generations or interactions above 0 that day (per `user_login`, range read at step `1d`) |
| Sessions | API `claude_code` and `cowork` sessions + chats of the other products + OTel fill sessions | `cursor_user_conversation_total{dimension="intents"}` | Analytics `threads` | `github_copilot_org_cli_session_count` |
| Actual cost | org API `actual`, all products | `cursor_event_cost_usd` without service accounts (`service_account` empty or `none`) | cost ledger per day, else list | billing net amount, one daily sample per day |
| List cost | API `list` + OTel fill cost | all `cursor_event_cost_usd` (Bugbot and API keys included) | `cost_usd` + no-user rows | billing gross amount |
| Tokens: input / output / cache | API per user: `token_type="total_tokens"` only (it is one of the types: never sum them all); + OTel fill | `cursor_event_tokens_total` by `token_type` | uncached / output / cached, + no-user rows | CLI prompt / output gauges |
| Acceptance | API tool decisions + OTel fill edit decisions | agent diffs accepted ÷ suggested | none | acceptances ÷ generations |
| Lines, commits, PRs | per user `anthropic_analytics_user_lines_added` / `_lines_removed` / `_commits` / `_pull_requests`, the OTel value where it is 0, + OTel-only users (never the ROI dataset) | accepted lines, `cursor_commits_total`, no PRs | Analytics `lines`, no commits or PRs | LoC, no commits, PRs created by Copilot |
| Language share (within the agent) | `claude_code_code_edit_tool_decision_total{decision="accept"}` by `language` (decisions, not lines) | composer lines by `file_extension`, mapped to one language name (`ts` and `tsx` are TypeScript) | none | `github_copilot_org_loc_added_sum_by_language_feature` by `language` |
| Sessions by model | distinct `session_id` on `claude_code_cost_usage_USD_total` by `model`, OTel fill users | distinct `conversation_id` per model | none (never Compliance session tokens) | span sessions by model |

- **OTel fill sessions**: every `(user_email, session_id)` series of `claude_code_token_usage_tokens_total` over the window, with no > 0 filter.
- **Daily active users**: the Copilot line is `github_copilot_org_daily_active_users` (every Copilot surface); Claude = API users with tokens above 0 that day + OTel fill session users. Daily Claude cost is the API `actual` per `date` only.
- **Models**: merge rows by canonical name (lowercase; strip `anthropic/` or `openai/`, a trailing `[...]` and a trailing `-YYYYMMDD`; keep other suffixes such as `-medium`). A Claude model row takes the model's API cost across all products. Actual cost exists only on Claude API rows; list cost adds every agent's. Rank by actual, else list, then tokens. Token share = the row's tokens ÷ all model tokens.
- **Per person**: sessions, tokens (input with cache + output) and list cost are summed over the person's agent rows (list cost: Claude API, OTel for OTel-only users; Cursor event cost; Codex estimated USD; Copilot none). Models are ranked by the tokens of the agent rows that list them.

## Which file to read

Each reference lists the exact metric, label and field names, how to read them, and the definitions and joins to build a query from.

| Agent or question | Read |
|---|---|
| Claude Code (`NATIVE_OTLP`, `CORALOGIX_HOOK`) | [claude-code.md](references/claude-code.md) |
| Claude products through the Anthropic APIs: Claude Code, claude.ai, seats, skills, connectors (for Claude questions read claude-code.md too: the two overlap; apply the dedup rules in claude-products.md) | [claude-products.md](references/claude-products.md) |
| OpenAI Codex | [codex.md](references/codex.md) |
| OpenAI API Platform (`API_PLATFORM`, `API_PLATFORM_COMPLIANCE`): the org's api.openai.com usage, cost and keys, not Codex or ChatGPT seats | [openai-api-platform.md](references/openai-api-platform.md) |
| Cursor | [cursor.md](references/cursor.md) |
| ChatGPT workspace (`CHATGPT`, `CHATGPT_COMPLIANCE`): credits, USD, tokens, models, messages, members | [chatgpt.md](references/chatgpt.md) |
| OpenAI Compliance governance (ChatGPT and Codex): raw compliance log, active users, per-person cost, apps and connectors, plugins, skills, library, devices, environments, sign-ins, source IPs | [openai-compliance.md](references/openai-compliance.md) |
| GitHub Copilot | [github-copilot.md](references/github-copilot.md) |
| ROI: cost and merged PRs by ticket, epic, project and developer (Jira/Linear, GitHub, Claude Code hook) | [roi.md](references/roi.md) |
| Gemini CLI (CLI only: `gemini_cli_*` metrics, not part of the shared Code Agents list) | [gemini-cli.md](references/gemini-cli.md) |

## Tools on this surface

### Check the integrations first

To follow rule 1, run `cx ai-center code-agents integrations -o json` first. It returns `integrations` (each product with the integration types marked in AI Center or detected from the last 10 days of metrics) and `unverified` (pairs whose check failed: unknown, not absent). It does not check the two span-only integrations or Gemini CLI: run those probes from [detect-integrations.md](references/detect-integrations.md) with `cx spans` and `cx metrics query`. If the command fails, run all the probes there instead. A probe with data means that integration is connected; a probe that fails is an integration that could not be verified. Where a reference says to check the connected integrations or read a product's entry, use these probe results.

### Commands

| Command | Use |
|---|---|
| `cx metrics query '<PromQL>'` | Instant PromQL for totals and rankings. It evaluates at now; pass `--time <RFC3339>` to evaluate at the end of a past window |
| `cx metrics query-range '<PromQL>' --start now-7d --end now --step 1h` | PromQL trends |
| `cx spans '<DataPrime>' --start now-7d --end now` | Spans: the Cursor hook, GitHub Copilot, Codex turn latency. `source spans` is added when the query has no `source` |
| `cx dataprime query '<DataPrime>' --start now-7d --end now` | Any query with its own `source`: logs, the Claude Code session datasets, the ROI datasets |
| `cx logs '<DataPrime>' --start now-7d --end now` | Logs, for example the Codex CLI events |
| `cx metrics search --name '<pattern>'`, `cx metrics get-labels <metric>` | Confirm a metric and its labels before you filter on them (rules 3 and 6) |

- **Long queries.** A ROI join, a per-session read or a query over a busy team can take several minutes. Run it in the foreground with a long command timeout and wait for the result; never move it to the background and answer before it returns. If the shell moves it to the background anyway, keep reading its output until it finishes, or split it (fewer days or users per query) and run the parts; never end with no number.
- **Time window.** `cx spans`, `cx logs`, `cx dataprime query` and `cx metrics query-range` default to the last hour. Always pass `--start` and `--end` (relative such as `now-7d`, or ISO 8601 such as `2026-11-01T00:00:00Z`) to match rule 5 or the user's period.
- **`$p.timeRange`.** `cx dataprime query` and `cx spans` set `$p.timeRange.startTime` and `$p.timeRange.endTime` from `--start` and `--end`. Run the roi.md building blocks unchanged with the question's period as `--start` and `--end`.
- **Row limits.** `cx spans` returns at most 200 rows and `cx dataprime query` at most 100 unless you pass `--limit <n>`. Raise it for full rankings, or end the query with `limit <n>`.
- **Storage tier.** Queries read the profile's default tier (archive unless set). If a dataset returns nothing and the profile reads `frequent`, retry with `--tier archive`.
- **Output.** `-o json` for exact values, `-o toon` for compact output to reason over.
- **Team.** `-p <profile>` picks the Coralogix team; repeat it to fan out across teams.
- **Shell quoting.** A PromQL query or a DataPrime query with no string literal goes in single quotes, so the shell leaves `$l`, `$d`, `$m` and `$p` alone. A DataPrime query with `'...'` literals goes in double quotes with each sigil escaped (`\$l`, `\$d`, `\$m`, `\$p`), for example `cx spans "source spans | filter \$l.serviceName == 'cursor-agent' | aggregate count() as spans" --start now-7d --end now`. For a multi-line query, pass it through a quoted heredoc:

```bash
cx dataprime query "$(cat <<'EOF'
source system/__internal__.ai.coding_agents_roi_lifecycle between now() - 60d and now()
| filter entity == 'pr'
| ...
EOF
)" --start 2026-11-01T00:00:00Z --end 2026-11-08T00:00:00Z -o json
```

- **Compile warnings.** Many queries read a field from two possible paths with `firstNonNull(...)`. A `keypath does not exist` warning on one of them is expected; an empty result with a warning on every field means the window has no data.
- **Insights.** For insights ('anything I should look at?'), run `cx ai-center insights --area code-agents -o json` (`--area compliance` for the compliance dashboards). references/insights.md in the `cx-ai-center` skill says which dashboard to use and how to read the result.
- **Query syntax.** This skill ships `references/promql-guidelines.md`, `references/metrics-querying.md`, `references/dataprime-reference.md`, `references/logs-querying.md` and `references/spans-querying.md` for PromQL and DataPrime syntax.

### Safety

All query commands (`cx metrics`, `cx logs`, `cx spans`, `cx dataprime`) are read-only. They never modify data and can be run freely without `--yes`. This skill needs no write command; pass `--read-only` in agent runs to block writes.

### Related skills

- `cx-ai-center`: the user's own GenAI applications and agents.
- `cx-telemetry-querying`: general log, span and metric investigation.
