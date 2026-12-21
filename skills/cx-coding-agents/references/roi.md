# ROI — cost and delivery by ticket, epic and developer

Use this reference for questions that connect AI spend to delivered work: spend per ticket, epic, initiative or project; delivery (merged PRs) per developer or team; spend against delivery; why a piece of work cost a lot or took long; AI versus no-AI time to merge. A count of PRs, commits or lines per agent, with no ticket, cost or time to merge in the question, is not ROI: use cross-agent.md, Combining agents (the Lines, commits, PRs row), never `code_agents` on the `pr` rows.

## Data sources

| Source | Holds |
|---|---|
| `system/__internal__.ai.coding_agents_roi_lifecycle` | One row per state flush of a pull request, ticket, session, or session→branch link. Field `entity` tells which |
| `default/ai.raw.anthropic.claude_code.logs` | Claude Code OTel logs. Each `claude_code.api_request` event is one LLM request: `session.id`, `user.email`, `model`, `cost_usd`, tokens, `effort`, `query_source`. The other events tell what the session did: `tool_result`, `tool_decision`, `subagent_completed`, `compaction`, `api_error`, `user_prompt`, `hook_execution_complete`, `skill_activated`, `mcp_server_connection`, … |
| `default/ai.raw.anthropic.claude_code.spans` | Claude Code OTel spans, only when the enhanced telemetry beta is on. They hold the time: `claude_code.interaction` (one user turn), `claude_code.llm_request`, `claude_code.tool`, `claude_code.tool.execution`, `claude_code.tool.blocked_on_user` (the wait for a permission answer) |

These two are Claude Code's raw OTel datasets, the same logs dataset as in claude-code.md.

| `entity` | Key fields |
|---|---|
| `pr` | `source_control`, `repo_name`, `pr_key`, `branch_name`, `title`, `author_login`, `state` (`open`/`merged`/`closed`), `created_at`, `first_commit_at`, `first_review_at`, `merged_at`, `ticket_key`, `code_agents` (array: `claude-code`, `codex`, `cursor`, …; empty = work without AI) |
| `ticket` | `ticket_tracking_platform` (`jira`/`linear`), `ticket_key`, `title`, `issue_type`, `hierarchy_level`, `hierarchy`, `top_level_ticket_name`, `top_level_ticket_type`, `status_category`, `assignee_email`, `completed_at` |
| `session_branch_link` | `session_id`, `repo_name`, `branch_name`, `ticket_key`, `created_at`, `last_seen_at` |
| `session` | `session_id`, `code_agent` |

All times are epoch **milliseconds**. Never type an epoch number: compare with `toUnixTime($p.timeRange.startTime, 'ms')` and `toUnixTime($p.timeRange.endTime, 'ms')` for the period, and with `toUnixTime(@'<YYYY-MM-DDTHH:MM:SSZ>', 'ms')` for any other bound (the equal period before).

### What each row needs

- `pr` rows need the GitHub App connection. `ticket` rows need the Jira Cloud or Linear connection. `session` and `session_branch_link` rows need the Coralogix Claude Code hook (`CORALOGIX_HOOK`).
- **Check coverage first**: `source system/__internal__.ai.coding_agents_roi_lifecycle between now() - 60d and now() | groupby entity aggregate count() as rows`. A missing entity means no rows in 60 days: that connection is missing or idle. Say that and don't report zero.
- When a cost query returns no rows, or the logs dataset does not exist, probe the export over 60 days, not the question's period:

  ```dataprime
  source default/ai.raw.anthropic.claude_code.logs between now() - 60d and now()
  | filter firstNonNull($d.logRecord.body, $d.body) == 'claude_code.api_request'
  | aggregate count() as requests
  ```

  No requests in 60 days means Claude Code's OTel export (`NATIVE_OTLP`) is missing: cost is not measured, and it is not zero. Requests in 60 days but none in the period mean no activity: report zero requests and zero cost for the period.
- **Cost is attributed for Claude Code only.** Other agents get PR counts but no per-ticket or per-PR cost.

## Rules

1. **Dedupe before anything else.** A row is re-flushed while it changes, so the newest flush is its state. Dedupe first, then filter by period, or one PR counts in two periods:
   - `pr`: `| dedupeby source_control, repo_name, pr_key keep 1 orderby flushed_at desc`
   - `ticket`: `| dedupeby ticket_tracking_platform, ticket_key keep 1 orderby flushed_at desc`
2. **Time ranges.** Rows of the lifecycle dataset are flushed when they change, not daily, so every read of it pins its own window with `between now() - 60d and now()`. The query's time range does not limit that read. For a period longer than 60 days, raise `60d` in every block to cover it.
   A ticket or epic tree, or any "latest state" of tickets or PRs, is never cut at the window end: never filter on `flushed_at` or end the read at the period's end; dedupe the rows read through now to their newest flush.
   The question's period is the query's time range (its start and end): the queries read it as `$p.timeRange.startTime` and `$p.timeRange.endTime`. Set the query's time range to the period and leave the queries as they are. Dates are UTC.
3. **Cost** = `cost_usd` on the `claude_code.api_request` log. It is Claude Code's own estimate at list price, not what the org pays for subscription seats. Without the log export, per-user spend still comes from `sum by (user_email) (increase(claude_code_cost_usage_USD_total[<range>]))` (claude-code.md), but it has no ticket or PR.
4. **Attribution.** A request counts for a branch only when its session was linked to that branch by the hook, and only between the link's `created_at` and `last_seen_at`. When the links of one session overlap in time, the request counts for the branch whose link started last. A branch belongs to its newest link (dedupe per branch first, then drop a null ticket: when the newest link has no ticket, the branch has none), and to its newest PR. Spend in sessions with no branch link has no ticket or PR, so a ticket's cost is a lower bound. One session's own cost on each of its links (a question about that session) is its requests inside the link's [`created_at`, `last_seen_at`] over the link's whole life, not clipped to the question's period, under the link's own `ticket_key`. In the same question, a linked ticket's cost across all its sessions = the requests of every session link with that `ticket_key` (newest row per session, repo and branch), each inside its own [`created_at`, `last_seen_at`] over its whole life, summed; its models are those requests' models. A ticket's or epic's cost in any other answer counts only its requests in the period.
5. **"Doesn't deliver" needs coverage.** Delivery is known only for hook-linked sessions. Compare linked spend with linked delivery. A user with no linked session, or with less than half of their cost in linked sessions, is **not measured** (the hook is missing on some or all of their machines). Report them as "not measured", apart from the ranking. The half is a rule of thumb.
6. **Jira hierarchy.** `hierarchy` lists ancestor keys, nearest first. `hierarchy_level` is Jira's own: sub-task −1, standard issue 0, epic 1. Levels above 1 and all issue-type names are set by each customer, so never filter on a type name; read `issue_type` and `top_level_ticket_type` from the data. A ticket's epic is the ticket itself when `hierarchy_level == 1`, `hierarchy[0]` when it is 0, and `hierarchy[1]` when it is −1. **Linear** `hierarchy` holds project/initiative ids, not names. Only the top one has a name (`top_level_ticket_name`), so group Linear by top level.
7. **Bots.** PR counts, stages, merge rates and the no-AI baseline count every author, bots included. Bot PRs (`author_login` ending in `[bot]`) merge in seconds and can skew medians and author rankings: keep them in the figure.
8. **Medians and filters.** Compute medians in the query with `percentile(0.5, <expr>)`; an exact median of exported rows can differ by a few percent. Filter several users or keys with `toLowerCase(user_email).in('<a>', '<b>')` (or `<field>.in(...)`); `~` matches a substring of one string, never an alternation.
9. Show repositories as `org/repo`, and when `source_control == 'github'`, link PRs as `https://github.com/<repo_name>/pull/<pr_key>`.

## Building blocks

Paste these verbatim; then group and filter as the definitions below say. The period comes from the query's time range (rule 2). The one exception is a session's own cost and its linked tickets' cost across their sessions (rule 4): in ATTRIBUTED_REQUESTS drop the `request_ms` period filter line and set the query's time range from the earliest `created_at` to the latest `last_seen_at` of those links.

**ATTRIBUTED_REQUESTS**: one row per Claude Code request on a linked branch: `request_ms`, `cost`, `tokens`, `model`, `user_email`, `repo_name`, `branch_name`, and the cost drivers `session_id`, `query_source`, `effort`, `uncached_input`, `cache_read`, `cache_write`, `output`.
```dataprime
source system/__internal__.ai.coding_agents_roi_lifecycle between now() - 60d and now()
| filter entity == 'session_branch_link'
| dedupeby session_id, repo_name, branch_name keep 1 orderby flushed_at desc
| choose session_id, repo_name, branch_name, created_at, last_seen_at
| join inner (
    source default/ai.raw.anthropic.claude_code.logs
    | filter firstNonNull($d.logRecord.body, $d.body) == 'claude_code.api_request'
    | create request_ms from toUnixTime($m.timestamp, 'ms')
    | filter request_ms >= toUnixTime($p.timeRange.startTime, 'ms') && request_ms < toUnixTime($p.timeRange.endTime, 'ms')
    | create attributes from firstNonNull($d.logRecord.attributes, $d.attributes)
    | create session_id from firstNonNull(attributes['session.id'], attributes['session_id']):string
    | create user_email from toLowerCase(firstNonNull(attributes['user.email'], attributes['user_email']):string)
    | create model from attributes['model']:string
    | create cost from firstNonNull(attributes['cost_usd']:number, 0)
    | create uncached_input from firstNonNull(attributes['input_tokens']:number, 0)
    | create cache_read from firstNonNull(attributes['cache_read_tokens']:number, 0)
    | create cache_write from firstNonNull(attributes['cache_creation_tokens']:number, 0)
    | create output from firstNonNull(attributes['output_tokens']:number, 0)
    | create tokens from uncached_input + cache_read + cache_write + output
    | create query_source from attributes['query_source']:string
    | create effort from attributes['effort']:string
    | create request_id from $m.cxEventId
    | choose request_id, session_id, request_ms, cost, tokens, model, user_email, query_source, effort, uncached_input, cache_read, cache_write, output
  ) using session_id into request
| filter request.request_ms >= created_at && request.request_ms <= last_seen_at
| dedupeby request.request_id keep 1 orderby created_at desc
| choose request.request_ms as request_ms, request.cost as cost, request.tokens as tokens, request.model as model, request.user_email as user_email, repo_name, branch_name, session_id, request.query_source as query_source, request.effort as effort, request.uncached_input as uncached_input, request.cache_read as cache_read, request.cache_write as cache_write, request.output as output
```

**SESSION_EVENTS**: one row per Claude Code log event, of any type, on a linked branch: `event_ms`, `event`, `detail` (the tool, subagent type, request source, skill, hook or trigger), `seconds`, `failed`, `cost`, `session_id`, `repo_name`, `branch_name`.
```dataprime
source system/__internal__.ai.coding_agents_roi_lifecycle between now() - 60d and now()
| filter entity == 'session_branch_link'
| dedupeby session_id, repo_name, branch_name keep 1 orderby flushed_at desc
| choose session_id, repo_name, branch_name, created_at, last_seen_at
| join inner (
    source default/ai.raw.anthropic.claude_code.logs
    | create event_ms from toUnixTime($m.timestamp, 'ms')
    | filter event_ms >= toUnixTime($p.timeRange.startTime, 'ms') && event_ms < toUnixTime($p.timeRange.endTime, 'ms')
    | create attributes from firstNonNull($d.logRecord.attributes, $d.attributes)
    | create session_id from firstNonNull(attributes['session.id'], attributes['session_id']):string
    | create event from firstNonNull($d.logRecord.body, $d.body):string
    | create detail from firstNonNull(attributes['tool_name'], attributes['agent_type'], attributes['query_source'], attributes['skill.name'], attributes['hook_name'], attributes['trigger']):string
    | create seconds from firstNonNull(attributes['duration_ms'], attributes['total_duration_ms']):number / 1000
    | create failed from attributes['success']:string == 'false' || attributes['error'] != null
    | create cost from attributes['cost_usd']:number
    | create event_id from $m.cxEventId
    | choose event_id, session_id, event_ms, event, detail, seconds, failed, cost
  ) using session_id into log
| filter log.event_ms >= created_at && log.event_ms <= last_seen_at
| dedupeby log.event_id keep 1 orderby created_at desc
| choose log.event_ms as event_ms, log.event as event, log.detail as detail, log.seconds as seconds, log.failed as failed, log.cost as cost, session_id, repo_name, branch_name
```

**SESSION_SPANS**: one row per Claude Code span on a linked branch: `span_ms`, `operation`, `detail` (the tool, request source or permission decision), `seconds`, `failed`, `session_id`, `repo_name`, `branch_name`.
```dataprime
source system/__internal__.ai.coding_agents_roi_lifecycle between now() - 60d and now()
| filter entity == 'session_branch_link'
| dedupeby session_id, repo_name, branch_name keep 1 orderby flushed_at desc
| choose session_id, repo_name, branch_name, created_at, last_seen_at
| join inner (
    source default/ai.raw.anthropic.claude_code.spans
    | create span_ms from toUnixTime($m.timestamp, 'ms')
    | filter span_ms >= toUnixTime($p.timeRange.startTime, 'ms') && span_ms < toUnixTime($p.timeRange.endTime, 'ms')
    | create session_id from tags['session.id']:string
    | create operation from $l.operationName
    | create detail from firstNonNull(tags['tool_name'], tags['query_source_safe'], tags['decision']):string
    | create seconds from duration / 1000000
    | create failed from tags['success']:string == 'false'
    | choose spanID, session_id, span_ms, operation, detail, seconds, failed
  ) using session_id into span
| filter span.span_ms >= created_at && span.span_ms <= last_seen_at
| dedupeby span.spanID keep 1 orderby created_at desc
| choose span.span_ms as span_ms, span.operation as operation, span.detail as detail, span.seconds as seconds, span.failed as failed, session_id, repo_name, branch_name
```

**JOIN_TICKETS**: append after ATTRIBUTED_REQUESTS, SESSION_EVENTS or SESSION_SPANS. It adds `ticket_key` and `ticket.*`. The ticket rows are deduped by `ticket_key` alone, so a key that exists in both Jira and Linear cannot count a request twice.
```dataprime
| join inner (
    source system/__internal__.ai.coding_agents_roi_lifecycle between now() - 60d and now()
    | filter entity == 'session_branch_link'
    | dedupeby repo_name, branch_name keep 1 orderby flushed_at desc
    | filter ticket_key != null
    | choose repo_name, branch_name, ticket_key
  ) using repo_name, branch_name into link
| create ticket_key from link.ticket_key
| join left (
    source system/__internal__.ai.coding_agents_roi_lifecycle between now() - 60d and now()
    | filter entity == 'ticket'
    | dedupeby ticket_key keep 1 orderby flushed_at desc
    | choose ticket_key, title, ticket_tracking_platform, hierarchy_level, hierarchy, top_level_ticket_name, top_level_ticket_type
  ) using ticket_key into ticket
```

**JOIN_PRS**: append after ATTRIBUTED_REQUESTS, SESSION_EVENTS or SESSION_SPANS. It adds `pr.*`, the branch's newest PR. It can follow JOIN_TICKETS.
```dataprime
| join inner (
    source system/__internal__.ai.coding_agents_roi_lifecycle between now() - 60d and now()
    | filter entity == 'pr'
    | dedupeby source_control, repo_name, pr_key keep 1 orderby flushed_at desc
    | dedupeby repo_name, branch_name keep 1 orderby created_at desc
    | choose repo_name, branch_name, pr_key, state, first_commit_at, created_at, first_review_at, merged_at
  ) using repo_name, branch_name into pr
```

## Definitions

In the expressions below, "in the period" means `>= toUnixTime($p.timeRange.startTime, 'ms') && < toUnixTime($p.timeRange.endTime, 'ms')`.

### Tickets, epics and top-level items

- **Top-level item** (Jira initiative or epic, Linear initiative or project): the last element of `ticket.hierarchy`, or the ticket itself when the hierarchy is empty. Group by this key or id, never by name (two items can share a name); name = `ticket.top_level_ticket_name`, else `ticket.title`; type = `ticket.top_level_ticket_type`. Only Jira items have a key to show.
  ```dataprime
  | create top_key from if(arrayLength(ticket.hierarchy) > 0, ticket.hierarchy[arrayLength(ticket.hierarchy) - 1], ticket_key)
  ```
- **Jira epic** of a ticket (rule 6):
  ```dataprime
  | create epic_key from case {
      ticket.ticket_tracking_platform != 'jira' -> null,
      ticket.hierarchy_level == 1 -> ticket_key,
      ticket.hierarchy_level == 0 -> ticket.hierarchy[0],
      ticket.hierarchy_level == -1 -> ticket.hierarchy[1],
      _ -> null
    }
  ```
- **Work under epic X**: `ticket_key == '<EPIC_KEY>' || arrayContains(ticket.hierarchy, '<EPIC_KEY>')`. A Jira epic named by title: find its key first from `ticket` rows with `title ~ '<words>'` and `hierarchy_level == 1`. Titles and status of known keys come from the deduped `ticket` rows (`title`, `status_category`).
- **A Linear project or initiative, or any top-level item named by the user**, has no key to filter on: find the exact `top_level_ticket_name` from `ticket` rows (`top_level_ticket_name ~ '<words>'`), then filter `ticket.top_level_ticket_name == '<NAME>'`. Only the top level has a name: a Linear project that sits under an initiative cannot be selected by name. Say so, and offer its initiative. The name filter merges items that share a name; say so when it does.
- **Team**: the Jira project or the Linear team, which is the key prefix of the branch's ticket (`splitParts(ticket_key, '-', 1)`: `ABC-123` → `ABC`). It applies when the question asks per team or names a Jira project or Linear team. The Coralogix team the question names ("our <name> team") is the whole dataset, not a ticket prefix: never filter on it. If the user defines teams another way (a list of emails, an application or subsystem), filter by that.

### Delivery

- **Merged PR in the period**: `pr.state == 'merged'` and `pr.merged_at` in the period. Opened in the period: `pr.created_at` in the period. Time to merge = `merged_at - created_at` (ms); open to first review = `first_review_at - created_at`.
- **The agent's PRs**, for counts that start from the deduped `pr` rows (merged PRs in the period or per day, per ticket, the agent side of AI versus no-AI, one developer's own detail): `arrayContains(code_agents, '<AGENT>')`. Scoped to a user or model, keep those whose `repo_name`, `branch_name` had that user's or model's ATTRIBUTED_REQUESTS rows between the start of the equal period before and the end of the period (one window for both periods' counts); the no-AI side is never narrowed by the user or model. Breakdowns built on ATTRIBUTED_REQUESTS + JOIN_PRS (per developer, per model, cost by PR) do not check `code_agents`, so one developer's count can differ between a list of developers and their own detail: give the one the question asks for.
- **Merge rate** = PRs opened in the period that are merged now (whenever they merged) ÷ PRs opened in the period. This cohort rate is for ROI questions (tickets, cost, AI vs no-AI work); PRs created and merged across the GitHub organization with none of those use the org totals in github-copilot.md (Pull requests).
- **PRs of a ticket or epic**: the agent's deduped `pr` rows whose own `ticket_key` is the ticket or one in the epic's family (not the branch's link ticket), opened or merged in the period; merged among them = `state == 'merged'` on the newest row, whenever it merged (never `merged_at` inside the period: a PR opened in the period and merged after it counts as merged). Merged PRs per ticket count the same `ticket_key`.
- **Stages** of merged PRs that have `first_review_at`: first commit → opened, opened → first review, first review → merged; report the median of each, and a stage's share = its median ÷ the sum of the three medians. The first commit = `first_commit_at` when set and not after `created_at`, else `created_at` (the service sees only pushes after the PR opened, so this stage is often 0). Median time to merge uses every merged PR, reviewed or not. The no-AI baseline of the stages takes the same repository set as AI versus no-AI speed below (repos where the agent merged a PR in the period or the equal period before it).
- **Merged PRs per developer** (from their AI sessions): ATTRIBUTED_REQUESTS + JOIN_PRS, rolled up to one row per (`user_email`, `repo_name`, `pr.pr_key`) first, then counted per developer. Say both limits: a PR that several developers worked on counts for each of them, and a PR counts only when it has Claude Code requests inside the period.
- **All merged PRs, with or without AI**: the deduped `pr` rows alone, keyed by GitHub `author_login`, not email; bots kept (rule 7). An AI PR has `arrayLength(code_agents) > 0`.
- **Cost per merged PR and unmerged share of the whole period** (no ticket, epic, team or user scope): AI cost = the org's Anthropic Analytics API list-price (`list`) cost for all products (claude-products.md; Claude Code OTel cost without the API key), since attributed cost is list price too. Cost per merged PR = AI cost ÷ the agent's merged PRs in the period. Unmerged share = max(AI cost - attributed cost of merged PRs, 0) ÷ AI cost, so it reads 0% when attributed cost is higher. Asked for billed cost: cost per merged PR = API `actual` cost ÷ merged PRs, and the unmerged share is not computed (attributed cost has no billed basis). A list per developer or per model has one row per user or model with an Anthropic API cost row (models normalized); users or models with PRs but no API row are left out (name them in one line). Each row = its API `list` cost (`actual` when billed cost is asked and the row has it) ÷ its merged PRs (Merged PRs per developer, the same per model). Team and measured-user ratios below use attributed cost.
- **Team efficiency** (cost per merged PR of a team): the cost of the team's merged PRs ÷ its distinct merged PRs (`concat(repo_name, '#', pr.pr_key:string)`). Cost on PRs not merged yet is unmerged cost: report it apart from the ratio. Rank only teams with at least 3 merged PRs (fewer gives a noisy ratio; a rule of thumb) and list the others apart, by unmerged cost.
- **AI versus no-AI speed**: median time to merge of merged PRs in the period that list `<AGENT>` in `code_agents`, against PRs with `code_agents` null or empty, bots kept (rule 7), in two repository sets, built separately:
  1. Merged counts and median time to merge, both periods: repositories where `<AGENT>` merged at least one PR in the period or the equal period before it (one set for both periods).
  2. No-AI merge rate (PRs opened in the period that are merged now ÷ PRs opened in the period): repositories where `<AGENT>` merged a PR in the period itself only. Never reuse set 1 for the merge rate. `<AGENT>` is a value of `code_agents` in the `pr` rows (e.g. `claude-code`); read the values from the data when unsure.
- **Cost by PR**: ATTRIBUTED_REQUESTS + JOIN_PRS grouped by `repo_name`, `pr.pr_key`, `pr.state`. For the agent's merged PRs with their cost, start from the agent's PRs (`code_agents`) and left-join Cost by PR on `repo_name`, `pr_key`; a PR with no attributed cost reads 0.

### Spend against delivery (rule 5)

- **Total cost** of a user: every `claude_code.api_request` in the period, from the logs dataset directly (not only linked sessions).
- **Linked cost**: the user's ATTRIBUTED_REQUESTS cost. Join PRs with a **left** join here, so linked spend on branches without a PR still counts.
- **Linked share** = linked cost ÷ total cost. A user is **measured** when the share is at least 0.5; rank measured users by linked cost, each with merged PRs in the period and cost per merged PR = all linked cost ÷ merged PRs (null = 0 merged PRs; no minimum). List the others apart as not measured, with their share (null when they have no linked session).

### Why X cost so much

"X costs a lot" is not an answer. Give **at least three concrete drivers**, each with its share of X's cost and the same share for the whole org in the same period, so the user sees what is unusual. Scope X with ATTRIBUTED_REQUESTS (+ JOIN_TICKETS or JOIN_PRS) and its filter (`user_email`, `session_id`, ticket, epic or PR); run the same breakdowns without the scope filter for the org baseline. Break cost down by `model`, `query_source` and `effort`, and by session (`session_id`, `user_email`, requests, first and last `request_ms`). Context size of a request = `uncached_input + cache_read + cache_write`.

| Driver | Field | What to say |
|---|---|---|
| Model | `model` | Share on Opus-class models vs. Sonnet/Haiku |
| Reasoning effort | `effort` | Share at `high`/`xhigh` |
| Subagents | `query_source` | `repl_main_thread*`/`sdk` = the main agent; `agent.builtin.<type>`, `agent.custom` = subagents by type; `prompt_suggestion`, `away_summary`, `generate_session_title` = background calls. These are examples: Claude Code sets the values and they change between versions, so classify the values the query returns (prefix `agent.` = subagent) and name the subagent types |
| Context size | average and max context size | Large context on each request = long sessions without compaction |
| Cache | `cache_write`, `cache_read`, `uncached_input` | Large `cache_write` = the context is rebuilt again and again. A low read/write ratio = the cache is used badly |
| Concentration | top sessions | One long session (last minus first `request_ms`, requests) that holds most of the cost |

End with one or two actions that the drivers support, e.g. "use Sonnet for the Explore subagents" or "start new sessions per task".

### Why task X took so long

Cost alone does not explain a slow task. Read everything the sessions of X left behind: every log event and every span, not only the LLM requests. Scope X with SESSION_EVENTS or SESSION_SPANS and `repo_name`/`branch_name`, or JOIN_TICKETS / JOIN_PRS with the ticket, epic or PR filter. Answer from all four of these:

1. **Calendar time** (SESSION_EVENTS + JOIN_PRS, per PR): first and last `event_ms` and sessions, next to the PR's `first_commit_at`, `created_at`, `first_review_at` and `merged_at`. Coding = start of work → opened, waiting for review = opened → first review, review = first review → merged. The start of work is the earlier of the first agent event and `first_commit_at`: commits from before the PR opened are not recorded. If X has no linked PR, say so and give the calendar span per `repo_name`, `branch_name`.
2. **What the sessions did** (SESSION_EVENTS): events, seconds, failures, cost and sessions per `event` and `detail`.
3. **Where the time went, by operation** (SESSION_SPANS): spans, seconds, max seconds and failures per `operation` and `detail`.
4. **Where the time went, by session** (SESSION_SPANS, per `session_id`): user turns = count of `claude_code.interaction`; agent seconds = seconds of `claude_code.interaction`; model seconds = `claude_code.llm_request`; tool seconds = `claude_code.tool.execution`; waiting-for-user seconds = `claude_code.tool.blocked_on_user`; first and last `span_ms`.

Rows overlap, so compare them and do not add them. In the events, a `subagent_completed` holds the requests and tools of that subagent. In the spans, an interaction holds its LLM requests and tools, and a tool holds its wait for the user and its execution. Subagents run in parallel, so model and tool seconds can be more than agent seconds. If the spans dataset is missing or empty, say that the time breakdown needs the enhanced telemetry beta, and use `seconds` from SESSION_EVENTS.

Shape the answer like this:
- The calendar time of X and its largest gap.
- Agent, model, tool and wait-for-user time for the heaviest sessions, in hours or minutes.
- The three strongest signals from the table below, each with its number from the results (seconds, count or failures). Leave out a signal that has no number.
- One or two actions that those signals support.

| Signal | Where | What to say |
|---|---|---|
| Slow or failing tools | `tool_result` by `detail`; `claude_code.tool` spans | The tools with the most seconds and failures, e.g. long `Bash` runs (builds, tests), MCP tools |
| Wait for the user | `claude_code.tool.blocked_on_user`; `tool_decision` | Time the agent stood still for a permission answer; many `reject` decisions |
| Subagents | `subagent_completed` by `detail` | How many, which types, their total time |
| Rework | `user_prompt` count; user turns | Many turns for one task = many corrections |
| Context | `compaction` | Each one means the context filled up |
| Errors and retries | `api_error`, `api_retries_exhausted`, failures | API failures that cost time |
| Hooks | `hook_execution_complete` by `detail` | Slow hooks that run on every tool call |
| Idle gaps | first and last `span_ms` against agent seconds | A session open for days with little agent time |

Claude Code adds events and fields between versions. Report what the queries return, also when it is not in this table. To read one event type in full, query the logs directly: `source default/ai.raw.anthropic.claude_code.logs | filter firstNonNull($d.logRecord.attributes['session.id'], $d.attributes['session.id'], $d.attributes['session_id']) == '<SESSION_ID>' && firstNonNull($d.logRecord.body, $d.body) == 'claude_code.<event>' | limit 50`. Prompt and response text is there only when prompt capture is on.

## Answer

Lead with the ranking or number. Then give the period (UTC) and the limits that change how to read this answer, e.g. Claude Code only, hook-linked sessions only, users not measured.
