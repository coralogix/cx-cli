---
name: cx-coding-agents
description: |
  Analyzes the organization's AI coding agents and AI vendor accounts with the cx CLI
  (Claude Code and other Claude products like claude.ai chat, OpenAI Codex, Cursor,
  GitHub Copilot, Kiro, Gemini CLI, ChatGPT Enterprise, OpenAI API Platform). Load it
  before querying whenever a question names one of these products, even about their
  logs, metrics, OTel or hook telemetry, since it holds their read rules. Covers
  adoption, usage, cost, bills, credits, tokens, seats, members, active users, sessions,
  models, top users, repos, tools, Tab completions, Bugbot, MCP, skill, connector and
  command use, work types, productivity, code impact, PRs, API projects, keys, ROI and
  Jira or Linear epics (spend and merged PRs per ticket, epic, project, developer; epic
  trees, done tickets, story points) and
  compliance (AISPM) posture (audit logs, admin settings, sign-ins, connected apps).
  Not for the user's own GenAI applications or MCP servers (use cx-ai-center), even one
  whose app or subsystem is named after a coding tool.
metadata:
  version: "1.2.0"
  internal: true
---

# AI Center - Code Agents

## Start here, every question

A trace, span or interaction whose `service.name` is not a coding agent's (`cursor-agent`, `codex_cli_rs`, `codex_exec`, `codex-app-server`, `github-copilot`, `copilot-chat`, `gemini-cli`, `qwen-code`, `claude-code`, `claude-code-desktop`, `claude-code-daemon`, `claude-platform`, `openclaw`, `clawdbot`, `openclaw-gateway`, `opencode`, `goose`, `hermes-agent`, `mistral-vibe`, `augment-cosmos`) belongs to the user's own AI application, even when that application is itself an agent that writes code: load `cx-ai-center` and answer with its rules (cost, user, model), not this skill. Its references are files under `references/` next to this file (table below). No reference covers `claude-code-daemon`, `claude-platform`, `qwen-code`, `openclaw`, `clawdbot`, `openclaw-gateway`, `opencode`, `goose`, `hermes-agent`, `mistral-vibe` or `augment-cosmos`: for them, say this skill has no rules for that agent and report only what its spans show.

1. Read the reference of every agent in the question, whole, before any data command (`cx metrics`, `cx logs`, `cx spans`, `cx dataprime query`, `cx search-fields`, `cx datasets` and the like); when no agent is named, do step 2 first and read the reference of every integrated agent. It names the metrics, datasets, labels, read pattern and definitions; answers built without it break its rules. Never guess a metric, label or field name, and never take a metric's type from its description (`cx metrics search --description`): those descriptions call vendor daily gauges cumulative counters. An empty metric search or a raw dataset that does not exist is not "no data": query the metric names and datasets the reference gives directly. `source does not exist` also means the user may have no access to that dataset: read [datasets.md](references/datasets.md) before answering.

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
   | Kiro (AWS): `kiro_daily_*` metrics, credits, messages, sessions, tools, MCP servers called from Kiro, users | [kiro.md](references/kiro.md) |
   | Gemini CLI: `gemini_cli_*` metrics | [gemini-cli.md](references/gemini-cli.md) |
   | Any figure that combines two or more agents (totals, people, comparisons) | [cross-agent.md](references/cross-agent.md), with each agent's reference |
   | Raw records (logs or spans) of any agent: which dataset holds them, data split over two datasets, `source does not exist`, no access or really 0 | [datasets.md](references/datasets.md) |
   | ROI and Jira/Linear tickets: cost and merged PRs by ticket, epic, project and developer; epic trees, ticket states, story points (Jira/Linear, GitHub, Claude Code hook). Not PRs, commits or lines counted per agent (how many each agent created): those follow cross-agent.md, Combining agents, the Lines, commits, PRs row; not org-wide PRs created and merged with no ticket or cost: github-copilot.md, Pull requests | [roi.md](references/roi.md) |

   **A figure that combines two or more agents** (totals across agents, people across agents, comparing agents): read [cross-agent.md](references/cross-agent.md), whole, before any data command, together with each agent's reference. Its rules, definitions and per-agent rows decide how the agents are counted and added.

2. Check the integrations (Tools on this surface, Check the integrations). Integration types decide what data exists. Kiro and Gemini CLI may be missing from that result: for a question about one of them run the probe in kiro.md or gemini-cli.md before saying it is not connected, and for a question about all agents or with no agent named run the check in cross-agent.md, Combining agents. Read the query syntax references this skill ships (Tools on this surface, Query syntax) before writing a query: their rules keep queries compiling.

3. Then query, keeping these hard rules:
   - **Read-only work needs no permission.** Checking integrations, reading references, searching metrics, labels or fields, sampling and querying are read-only: run them and answer with the numbers, without asking whether to proceed. Ask the user only when the question can be read two ways that this skill does not settle. A query that fails to compile is fixed ([dataprime-reference.md](references/dataprime-reference.md) has the syntax) and rerun, never a reason to stop.
   - **An empty result after a filter the question did not ask for means the filter is wrong**: list the label's values or drop the filter and rerun before reporting 0 or no data.
   - **Vendor-API metrics never take `increase()` or `rate()`** (`anthropic_*`, `openai_analytics_*`, `openai_compliance_*`, `openai_administration_*`, `cursor_*`, `github_copilot_*`, `kiro_*`, even when the name ends in `_total` or a description calls them counters): they are daily gauges or per-day counters, read with the pattern their reference gives. Claude Code OTel counters (`claude_code_*`) take `sum_over_time()` (claude-code.md).
   - **Date-pinned reads** (only where the reference pins `date`) run at now with a lookback from now back past the first pinned day, plus about 26h: a past window needs a lookback longer than the window itself. Where the reference does not pin (OpenAI API Platform completions usage), read at the window end over the window, with no `date` matcher.
   - **Distinct counts are exact**: count people, sessions, threads, PRs or requests in the logs with `distinct_count`, never `approx_count_distinct`.
   - **Counting series above 0**: `count(<expr> > 0)`. `> bool 0` turns every series into 0 or 1 and keeps them all, so a count over it counts every series.
   - **The Claude leg of a figure across agents, and the ROI AI cost, cover every Claude product except Cowork** (leave out the `all` rollup where the metric has one), even when the question says "coding agents" or names Claude Code as the agent behind the PRs: pin `product` there only in the rows that name products (cross-agent.md, Combining agents table). Elsewhere Claude means every Claude product except Cowork, unless the user names one.
   - **DataPrime reads need the question's time range** as `--start` and `--end` on `cx dataprime query`, `cx logs` and `cx spans` (where a reference names `time_filters` or `start_date` and `end_date`, these are the CLI's `--start` and `--end`): a filter on a time field inside the query does not widen it, and without them the command reads the last hour, where every field reads as missing.
   - **Lists**: never cut a list to a number the question did not give. The one exception is a most expensive sessions list (any agent) with no number in the question: show the 20 most expensive (fewer when fewer exist).
   - **Insight questions** ("according to the AI Center insights", a flagged rule, a threshold): run `cx ai-center insights` (Tools on this surface) and answer with the card's own `output` values as they are; never recount its items or recompute them from metrics. Read both areas, `code-agents` (usage, seats, spend) and `compliance` (governance risks: rate limits, keys, environments, former or inactive members, automations, new or disabled models), before saying a rule did not fire. A vendor's insights in general (how many, what each flags) are its own usage rules only (`cursor.*` for Cursor); a `<vendor>_compliance.*` rule joins only when the question asks about its topic or about compliance. For Claude Code or Cowork report the `claude_products.*` rule, not a `claude_code*` one with the same name. Load `cx-ai-center` for its insights.md (rule ids, dashboards).

## When to use

How the organization uses AI coding assistants (Claude Code and Claude products, OpenAI Codex, Cursor, GitHub Copilot, Kiro, Gemini CLI) and its OpenAI API Platform usage: cost, tokens, sessions, adoption, repositories, models, tools, work types, code impact and ROI. Not for the user's own GenAI applications or the MCP servers the organization runs (`cx-ai-center`): here MCP is only a per-agent usage figure (Cursor MCP configs and invocations, Claude connectors, the MCP servers Kiro users called), answered from that agent's own metrics. Answer by querying the agents' telemetry.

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

1. Integrations (Start here, step 2): a product that is not integrated has no data, not zero. If nothing is integrated, say Code Agents is not set up. If the question needs data the connected integrations don't provide, say so and name the integration that would provide it, instead of reporting zero. When a dataset the answer needs cannot be read (the query says the source does not exist or is not allowed), use exactly the fallback the reference gives for that figure and label it (for example a list-price estimate because the per-request logs are not readable); where the reference gives no fallback, say that value is not available for this team and never estimate it another way (no assignee or PR-author fallback in place of a missing attribution). Either way, say whether the likely cause is access or a missing integration, and what to ask an admin for (datasets.md, No access, or really 0).
2. Cost fidelity: say for every cost whether it is billed or an estimate. Never add different units (billed USD, list-price estimates, Codex credits, Copilot AI units); the one exception is the Claude By product table (claude-products.md).
3. Default to the last 7 days and say so. Vendor-API data lags about a day.
4. Filter only on labels that exist on that metric: a matcher on a missing label silently returns nothing.
5. Scope first: the agent(s), time range and the filters the user asked for (user, a vendor team or group the user names, model, repository, application/subsystem). If the user names no agent, cover every integrated agent. Build each query from the reference's metrics, read pattern and definitions for an integration that exists, scoped to what was asked. An empty result for an integrated source means no activity in the window; an empty result for a source that isn't integrated means no data, not zero.
6. Answer: lead with the answer (number, ranking, trend), then break it down. State the data source, its integration, the time range and filters, and whether costs are billed or estimated. Use tables for breakdowns and rankings, and charts for trends when a visualization tool is available. Back every number with the query that produced it; never invent a field, metric or value. Compute derived values (ratios, shares, allocations, per-unit costs) in code from the full-precision query values, never from an already rounded figure; round only the shown value, half up (USD to cents), never truncate. When data is missing, say what is available and propose the nearest supported question.

### Integration types

Each agent can be connected in one or more ways, and each way delivers different data.

| Integration type | What it is | Typical data |
|---|---|---|
| `NATIVE_OTLP` | The agent's own OpenTelemetry export, usually rolled out org-wide via MDM or the vendor's managed settings | Per-session metrics, logs or spans: tokens, sessions, tools, models, lines. Covers the machines the configuration reached |
| `CORALOGIX_HOOK` | A Coralogix hook the agent invokes as it works | Session to repository mapping, commits, PRs (Claude Code, Codex) |
| `VENDOR_ANALYTICS_API`, `VENDOR_ADMIN_API`, `VENDOR_TEAM_API`, `VENDOR_ORG_API`, `VENDOR_GITHUB_APP` | The vendor's admin/analytics API, polled daily with an admin key | Org-wide, per-user, per-day usage and spend, seats and adoption. No per-session or per-repository detail |
| `VENDOR_COMPLIANCE_API` | The vendor's compliance/audit API | Identity, audit records, and for Codex per-session tokens |

Cursor's keys are the exception to "polled daily": they are polled every 15 minutes to hourly, and on Enterprise the team key carries per-conversation and per-repository detail (see cursor.md).

### Cost fidelity

Only some integrations report what the organization is actually billed. Before giving any cost figure, check which integration it comes from, and **when it is not billed spend, say explicitly that it is an estimate** and why:

| Agent | Billed cost | Estimate only | No cost |
|---|---|---|---|
| Claude Code / claude.ai | `VENDOR_ANALYTICS_API` (actual post-discount cost; Enterprise plans) | `NATIVE_OTLP`: public list price × tokens, excluding seat and plan pricing | `CORALOGIX_HOOK`; `VENDOR_ADMIN_API` and `VENDOR_COMPLIANCE_API` only prove an integration exists |
| Codex | OpenAI's cost ledger `openai_compliance_costs_usd{product="codex"}` when it exists (org-wide, per day; codex.md); its USD is OpenAI's `estimated_cost_usd`, which counts as billed across agents | `VENDOR_ANALYTICS_API`: credits are the real usage unit; `cost_usd` is OpenAI's own list-price estimate. Per-session/repo $ from `VENDOR_COMPLIANCE_API` tokens is derived | `NATIVE_OTLP`, `CORALOGIX_HOOK` |
| Cursor | `VENDOR_TEAM_API` per-event cost (seat-based Bugbot events read $0; also the base of cost by group), and dated daily spend per member and billing group from `cursor_member_daily_spend_usd` (Enterprise); `VENDOR_ORG_API` for pooled org budget | per-repository and directory-group splits (Enterprise only) | none |
| GitHub Copilot | `VENDOR_GITHUB_APP` billing (USD) | none | `NATIVE_OTLP` reports AI units / premium requests, not USD |
| OpenAI API Platform | `API_PLATFORM` (`VENDOR_ADMIN_API`): charged spend by project, line item, API key and user | none | `API_PLATFORM_COMPLIANCE` (keys and governance only) |
| Gemini CLI | none | tokens × a public list rate, computed by you | `NATIVE_OTLP` (`gemini_cli_*` metrics have no cost field) |

For example, if Claude Code has only `NATIVE_OTLP`, report its cost as "estimated at list price" and suggest connecting the Anthropic Analytics API for billed cost.

Each reference has an **Integration types** section with the exact data each type provides, and says which integration each metric, field and definition needs. Don't query data whose integration is missing. Tell the user what that integration would add.

Cost per user (any agent) and the Gemini CLI cost and acceptance rate are defined in [cross-agent.md](references/cross-agent.md), Definitions: read it for those figures even about one agent.

### Signals

The data is spread over metrics, logs, spans and a custom dataset. Which ones exist depends on the integrations above:

| Signal | Used for | Query language |
|---|---|---|
| **OTel and hook metrics** (cumulative counters) | Claude Code (`claude_code_*`), repo-tracker hooks (`*_session_repo_info`, `codex_session_*`) | PromQL (instant for totals and rankings, range for trends) |
| **Vendor-API metrics** (daily gauges) | `anthropic_*`, `openai_analytics_codex_*`, `openai_compliance_*`, `openai_administration_*`, `cursor_*`, `github_copilot_*` | PromQL |
| **Logs** | Codex CLI OTel events (`service.name` `codex_cli_rs` / `codex-app-server`) | DataPrime |
| **Spans** | GitHub Copilot CLI, in `spans` or its own dataset (datasets.md); Codex turn latency | DataPrime |
| **Claude Code OTel datasets** | Session events from its OTel log export: per-request cost, tokens and effort, prompts, responses (`default/ai.raw.anthropic.claude_code.logs`), and spans for ROI (`default/ai.raw.anthropic.claude_code.spans`); see claude-code.md and roi.md | DataPrime |
| **Raw vendor datasets** (`default/ai.raw.*`) | The records behind the vendor-API metrics: OpenAI, Anthropic, Cursor and others. Restricted by default; see datasets.md | DataPrime |

**Counters and gauges need different PromQL.** OTel counters take `increase(...[<range>])`, except Claude Code's (`sum_over_time`, claude-code.md) and Gemini CLI's (gemini-cli.md). Vendor-API gauges restate a daily value, so `increase` or `rate` over them gives wrong numbers. Cursor's gauges hold per-bucket values (15-minute or hourly), not a daily total. Codex Compliance `openai_compliance_*_total` series are per-day counters written in two forms. Use the read pattern the agent's reference gives (`max_over_time`, `last_over_time` or `sum_over_time`, with `date` pinning only where that reference pins it). In a range query the point at T covers the step ending at T: key a daily or hourly row by T minus the step, or by the `date` label where the metric has one, and take a first-activity time as the first non-empty bucket inside the window.

**Never work out a Unix timestamp yourself**: a wrong one returns another period's data, or nothing, without an error. To read a metric at the window end, pass that date with `--time` (for example `--time 2026-12-05T00:00:00Z`), in its own query when other metrics in the figure are read at now. If a query truly needs `@ <epoch>`, compute the number with `date` or Python first.

## Tools on this surface

### Check the integrations

Run `cx ai-center code-agents integrations -o json` at Start here, step 2. It returns every integrated product with its integration types, marked in AI Center or detected from the last 10 days of metrics, for example `{"product": "CLAUDE_CODE", "integration_types": ["NATIVE_OTLP", "VENDOR_ANALYTICS_API"]}`.

- It can leave out an integration whose data exists (a hook has been seen missing): when the question needs an integration the result does not list, check that integration's own metrics directly (the reference names them) before saying it is not connected. A product it covers that is missing from `integrations`, and whose own metrics are empty too, is not connected.
- Pairs under `unverified` could not be checked (the references call them integrations that could not be verified); treat them as unknown, not absent. If the command fails, check each product's own metrics (its reference names them); a check that fails is an integration that could not be verified.
- It never returns Kiro, Gemini CLI or the ChatGPT products: run their reference's probe. GitHub Copilot can also send spans only: check them as github-copilot.md says. If it lists Codex's `CORALOGIX_TRANSCRIPT_COLLECTOR`, do not rely on it (codex.md).

### Cross-agent summary

`cx ai-center code-agents summary --start <time> [--end <time>] [--top <n>] [--include-models] -o json` is the cross-agent summary: people, sessions, cost and models across Claude, Cursor, Codex and GitHub Copilot, merged in code. Run it for every question that combines agents (cross-agent.md, Definitions) before writing your own query.

- The window is rounded to whole UTC days, at most 92: `--start now-30d` is the last 30 days, today included (partial); `--start now-31d --end now-1d` ends yesterday; an end at midnight leaves that day out. `window` in the result says which days were read. `--top` (default 10, up to 200) is how many people to list.
- `--include-models` (`include_models` in cross-agent.md): only for a question about models or tokens, since it makes the result about 10 times larger. It lists every model: follow the result's `still_to_add` first, rank all rows by cost, and only then cut to a top N.
- A null figure is not 0: its read failed (named in `warnings`), or that source has no data.
- When you must merge lists yourself, write every row to a file with `-o json` and let a script merge, count and sort it.

### Commands

| Command | Use |
|---|---|
| `cx metrics query '<PromQL>'` | Instant PromQL for totals and rankings. It evaluates at now; pass `--time <RFC3339>` to evaluate at the end of a past window (read at now where a reference says so, such as the Codex hook counters and the seat rosters) |
| `cx metrics query-range '<PromQL>' --start now-7d --end now --step 1h` | PromQL trends |
| `cx spans '<DataPrime>' --start now-7d --end now` | Spans: GitHub Copilot, Codex turn latency. `source spans` is added when the query has no `source` |
| `cx dataprime query '<DataPrime>' --start now-7d --end now` | Any query with its own `source`: logs, the Claude Code session datasets, the ROI datasets |
| `cx logs '<DataPrime>' --start now-7d --end now` | Logs, for example the Codex CLI events |
| `cx metrics search --name '<pattern>'`, `cx metrics get-labels <metric>` | Confirm a metric and its labels before you filter on them (rule 4) |
| `cx ai-center insights --area code-agents -o json` | Insights: `--area code-agents` for usage, seats, spend and clients, `--area compliance` for governance and configuration risks (rate limits, keys, Codex environments, former members, admin settings, ChatGPT apps and automations); `--dashboard <name>` (for example `kiro`) for one dashboard. Load `cx-ai-center`: its references/insights.md says which dashboard to use and how to read the result. Report the insight's own values; never recompute them from telemetry |

- **Long queries.** A ROI join, a per-session read or a query over a busy team can take several minutes. Run it in the foreground with a long command timeout and wait for the result; never move it to the background and answer before it returns. If the shell moves it to the background anyway, keep reading its output until it finishes, or split it (fewer days or users per query) and run the parts; never end with no number.
- **Time window.** `cx spans`, `cx logs`, `cx dataprime query` and `cx metrics query-range` default to the last hour. Always pass `--start` and `--end` (relative such as `now-7d`, or ISO 8601 such as `2026-11-01T00:00:00Z`) to match rule 3 or the user's period.
- **`$p.timeRange`.** `cx dataprime query` and `cx spans` set `$p.timeRange.startTime` and `$p.timeRange.endTime` from `--start` and `--end`. Run the roi.md building blocks unchanged with the question's period as `--start` and `--end`.
- **Row limits.** `cx spans` returns at most 200 rows and `cx dataprime query` at most 100 unless you pass `--limit <n>`. Raise it for full rankings, or end the query with `limit <n>`.
- **Storage tier.** Queries read the profile's default tier (archive unless set). If a dataset returns nothing and the profile reads `frequent`, retry with `--tier archive`.
- **Output.** `-o json` for exact values, `-o toon` for compact output to reason over.
- **Team.** `-p <profile>` picks the Coralogix team; repeat it to fan out across teams.
- **Shell quoting.** A PromQL query or a DataPrime query with no string literal goes in single quotes, so the shell leaves `$l`, `$d`, `$m` and `$p` alone. A DataPrime query with `'...'` literals goes in double quotes with each sigil escaped (`\$l`, `\$d`, `\$m`, `\$p`), for example `cx spans "source spans | filter \$l.serviceName == 'github-copilot' | aggregate count() as spans" --start now-7d --end now`. For a multi-line query, pass it through a quoted heredoc:

```bash
cx dataprime query "$(cat <<'EOF'
source spans
| filter $l.serviceName == 'github-copilot'
| aggregate count() as spans
EOF
)" --start 2026-11-01T00:00:00Z --end 2026-11-08T00:00:00Z -o json
```

- **Compile warnings.** Many queries read a field from two possible paths with `firstNonNull(...)`. A `keypath does not exist` warning on one of them is expected; an empty result with a warning on every field means the window has no data.

### Query syntax

This skill ships [promql-guidelines.md](references/promql-guidelines.md), [metrics-querying.md](references/metrics-querying.md), [dataprime-reference.md](references/dataprime-reference.md), [logs-querying.md](references/logs-querying.md) and [spans-querying.md](references/spans-querying.md) for PromQL and DataPrime syntax.

### Safety

All query commands (`cx metrics`, `cx logs`, `cx spans`, `cx dataprime`) and `cx ai-center insights` are read-only. They never modify data and run without `--yes`, except a `cx metrics` query that joins more than 10 sub-queries with `or`, which cx refuses. This skill needs no write command; pass `--read-only` in agent runs to block writes. Integrations are connected in Coralogix, not from this skill.

### Related skills

- `cx-ai-center`: the user's own GenAI applications and agents, and the AI Center insights reference.
- `cx-telemetry-querying`: general log, span and metric investigation.
