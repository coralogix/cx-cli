# ROI — cost and delivery by ticket, epic and developer

Use this reference for manager questions that connect AI spend to delivered work:

- How much did we spend on epic / initiative / project X? Which epics cost the most?
- Who are the top N developers by merged PRs (top deliverers)?
- Who spends the most but delivers little?
- Who spent the most on epic X?
- Why did X (an epic, PR, developer or session) cost so much?
- Why did task X take so long?
- Which teams are least efficient?
- Is AI work merged faster than work without AI?

## Data sources

| Source | Holds |
|---|---|
| `system/__internal__.ai.coding_agents_roi_lifecycle` | One row per state flush of a pull request, ticket, session, or session→branch link. Field `entity` tells which |
| `default/ai.raw.anthropic.claude_code.logs` | Claude Code OTel logs. Each `claude_code.api_request` event is one LLM request: `session.id`, `user.email`, `model`, `cost_usd`, tokens, `effort`, `query_source`. The other events tell what the session did: `tool_result`, `tool_decision`, `subagent_completed`, `compaction`, `api_error`, `user_prompt`, `hook_execution_complete`, `skill_activated`, `mcp_server_connection`, … |
| `default/ai.raw.anthropic.claude_code.spans` | Claude Code OTel spans, only when the enhanced telemetry beta is on. They hold the time: `claude_code.interaction` (one user turn), `claude_code.llm_request`, `claude_code.tool`, `claude_code.tool.execution`, `claude_code.tool.blocked_on_user` (the wait for a permission answer) |

These two are Claude Code's raw OTel datasets. The prompt recipes in claude-code.md read another dataset; for the recipes here, use the two above.

| `entity` | Key fields |
|---|---|
| `pr` | `source_control`, `repo_name`, `pr_key`, `branch_name`, `title`, `author_login`, `state` (`open`/`merged`/`closed`), `created_at`, `first_commit_at`, `first_review_at`, `merged_at`, `ticket_key`, `code_agents` (array: `claude-code`, `codex`, `cursor`, …; empty = work without AI) |
| `ticket` | `ticket_tracking_platform` (`jira`/`linear`), `ticket_key`, `title`, `issue_type`, `hierarchy_level`, `hierarchy`, `top_level_ticket_name`, `top_level_ticket_type`, `status_category`, `assignee_email`, `completed_at` |
| `session_branch_link` | `session_id`, `repo_name`, `branch_name`, `ticket_key`, `created_at`, `last_seen_at` |
| `session` | `session_id`, `code_agent` |

All times are epoch **milliseconds**.

### What each row needs

- `pr` rows need the GitHub App connection. `ticket` rows need the Jira Cloud or Linear connection. `session` and `session_branch_link` rows need the Coralogix Claude Code hook (`CORALOGIX_HOOK`).
- **Check coverage first**: `source system/__internal__.ai.coding_agents_roi_lifecycle between now() - 60d and now() | groupby entity aggregate count() as rows`. A missing entity means no rows in 60 days: that connection is missing or idle. Say that and don't report zero.
- When a cost recipe returns no rows, or the logs dataset does not exist, probe the export over 60 days, not the question's period:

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
   The question's period is the query's time range (its start and end): the queries read it as `$p.timeRange.startTime` and `$p.timeRange.endTime`. Set the query's time range to the period and leave the queries as they are. Dates are UTC.
3. **Cost** = `cost_usd` on the `claude_code.api_request` log. It is Claude Code's own estimate at list price, not what the org pays for subscription seats. Without the log export, per-user spend still comes from `sum by (user_email) (increase(claude_code_cost_usage_USD_total[<range>]))` (claude-code.md), but it has no ticket or PR.
4. **Attribution.** A request counts for a branch only when its session was linked to that branch by the hook, and only between the link's `created_at` and `last_seen_at`. When the links of one session overlap in time, the request counts for the branch whose link started last. A branch belongs to its newest link that has a ticket, and to its newest PR. Spend in sessions with no branch link has no ticket or PR, so a ticket's cost is a lower bound.
5. **"Doesn't deliver" needs coverage.** Delivery is known only for hook-linked sessions. Compare linked spend with linked delivery. A user with no linked session, or with less than half of their cost in linked sessions, is **not measured** (the hook is missing on some or all of their machines). Report them as "not measured", apart from the ranking. The half is a rule of thumb.
6. **Jira hierarchy.** `hierarchy` lists ancestor keys, nearest first. `hierarchy_level` is Jira's own: sub-task −1, standard issue 0, epic 1. Levels above 1 and all issue-type names are set by each customer, so never filter on a type name; read `issue_type` and `top_level_ticket_type` from the data. A ticket's epic is the ticket itself when `hierarchy_level == 1`, `hierarchy[0]` when it is 0, and `hierarchy[1]` when it is −1. **Linear** `hierarchy` holds project/initiative ids, not names. Only the top one has a name (`top_level_ticket_name`), so group Linear by top level.
7. **Bots.** Bot PRs merge in seconds and flood author rankings. The PR-only recipes drop `author_login` ending in `[bot]`. If other automation accounts lead a ranking, ask the user before you drop them.
8. **Row limits.** The `limit` in a recipe is a default; use the N the question asks for.
9. Show repositories as `org/repo`, and when `source_control == 'github'`, link PRs as `https://github.com/<repo_name>/pull/<pr_key>`.

## Building blocks

Paste these verbatim. The period comes from the query's time range (rule 2).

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
    | filter ticket_key != null
    | dedupeby repo_name, branch_name keep 1 orderby flushed_at desc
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

## Recipes

### Spend by epic, initiative or project
ATTRIBUTED_REQUESTS + JOIN_TICKETS, then group by the top-level item (Jira initiative/epic, Linear initiative/project). The query groups by the item's key or id, because two items can share a name, and returns `jira_key` only for Jira items:
```dataprime
| create top_key from if(arrayLength(ticket.hierarchy) > 0, ticket.hierarchy[arrayLength(ticket.hierarchy) - 1], ticket_key)
| groupby top_key aggregate
    max(firstNonNull(ticket.top_level_ticket_name, ticket.title)) as name, max(ticket.top_level_ticket_type) as type,
    max(if(ticket.ticket_tracking_platform == 'jira', top_key, null)) as jira_key,
    sum(cost) as cost, sum(tokens) as tokens, distinct_count(ticket_key) as tickets, distinct_count(user_email) as users
| orderby cost desc
| limit 20
| choose jira_key, name, type, cost, tokens, tickets, users
```
By Jira **epic** instead (rule 6):
```dataprime
| create epic_key from case {
    ticket.ticket_tracking_platform != 'jira' -> null,
    ticket.hierarchy_level == 1 -> ticket_key,
    ticket.hierarchy_level == 0 -> ticket.hierarchy[0],
    ticket.hierarchy_level == -1 -> ticket.hierarchy[1],
    _ -> null
  }
| filter epic_key != null
| groupby epic_key aggregate sum(cost) as cost, sum(tokens) as tokens, distinct_count(ticket_key) as tickets, distinct_count(user_email) as users
| orderby cost desc
| limit 20
```
Get epic titles with `source system/__internal__.ai.coding_agents_roi_lifecycle between now() - 60d and now() | filter entity == 'ticket' && ticket_key.in('<KEY1>', '<KEY2>') | dedupeby ticket_tracking_platform, ticket_key keep 1 orderby flushed_at desc | choose ticket_key, title, status_category`.

### Who spent the most on epic X
ATTRIBUTED_REQUESTS + JOIN_TICKETS, then:
```dataprime
| filter ticket_key == '<EPIC_KEY>' || arrayContains(ticket.hierarchy, '<EPIC_KEY>')
| groupby user_email aggregate sum(cost) as cost, sum(tokens) as tokens, count() as requests, distinct_count(ticket_key) as tickets
| orderby cost desc
| limit 10
```
If the user names a Jira epic by title, find its key first with a `ticket` query on `title ~ '<words>'` and `hierarchy_level == 1`.

For a **Linear** project or initiative, or any top-level item the user names, there is no key to filter on. Find the exact name first:
```dataprime
source system/__internal__.ai.coding_agents_roi_lifecycle between now() - 60d and now()
| filter entity == 'ticket' && top_level_ticket_name ~ '<words>'
| distinct top_level_ticket_name, top_level_ticket_type
| limit 20
```
Then use `| filter ticket.top_level_ticket_name == '<NAME>'` in place of the epic filter above. Only the top level has a name: a Linear project that sits under an initiative cannot be selected by name. Say so, and offer its initiative. The name filter merges items that share a name; say so when it does.

### Top deliverers
Merged PRs per developer, from the PRs their AI sessions worked on. Say these two limits in the answer: a PR that several developers worked on counts for each of them, and a PR counts only when it has Claude Code requests inside the period. ATTRIBUTED_REQUESTS + JOIN_PRS, then:
```dataprime
| filter user_email != null
| groupby user_email, repo_name, pr.pr_key as pr_key, pr.state as state, pr.created_at as created_at, pr.merged_at as merged_at aggregate sum(cost) as cost
| groupby user_email aggregate
    count_if(state == 'merged' && merged_at >= toUnixTime($p.timeRange.startTime, 'ms') && merged_at < toUnixTime($p.timeRange.endTime, 'ms')) as merged_prs,
    count_if(created_at >= toUnixTime($p.timeRange.startTime, 'ms') && created_at < toUnixTime($p.timeRange.endTime, 'ms')) as opened_prs,
    percentile(0.5, if(state == 'merged' && merged_at >= toUnixTime($p.timeRange.startTime, 'ms') && merged_at < toUnixTime($p.timeRange.endTime, 'ms'), merged_at - created_at, null)) as median_time_to_merge_ms,
    sum(cost) as cost_on_prs
| orderby merged_prs desc
| limit 10
```
For all merged PRs, with or without AI, rank by GitHub author instead. This uses the `pr` rows only, keyed by `author_login`, not email:
```dataprime
source system/__internal__.ai.coding_agents_roi_lifecycle between now() - 60d and now()
| filter entity == 'pr'
| dedupeby source_control, repo_name, pr_key keep 1 orderby flushed_at desc
| filter !endsWith(author_login, '[bot]') && state == 'merged' && merged_at >= toUnixTime($p.timeRange.startTime, 'ms') && merged_at < toUnixTime($p.timeRange.endTime, 'ms')
| groupby author_login aggregate count() as merged_prs, count_if(arrayLength(code_agents) > 0) as ai_prs
| orderby merged_prs desc
| limit 10
```

### High spend, low delivery
The top spenders on hook-linked work, each with the PRs that work merged. It ranks measured users only (rule 5). This is one complete query; paste it as it is.
```dataprime
source default/ai.raw.anthropic.claude_code.logs
| filter firstNonNull($d.logRecord.body, $d.body) == 'claude_code.api_request'
| create request_ms from toUnixTime($m.timestamp, 'ms')
| filter request_ms >= toUnixTime($p.timeRange.startTime, 'ms') && request_ms < toUnixTime($p.timeRange.endTime, 'ms')
| create attributes from firstNonNull($d.logRecord.attributes, $d.attributes)
| create session_id from firstNonNull(attributes['session.id'], attributes['session_id']):string
| create user_email from toLowerCase(firstNonNull(attributes['user.email'], attributes['user_email']):string)
| filter user_email != null
| create cost from firstNonNull(attributes['cost_usd']:number, 0)
| groupby user_email aggregate sum(cost) as total_cost, distinct_count(session_id) as sessions
| join left (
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
    | join left (
        source system/__internal__.ai.coding_agents_roi_lifecycle between now() - 60d and now()
        | filter entity == 'pr'
        | dedupeby source_control, repo_name, pr_key keep 1 orderby flushed_at desc
        | dedupeby repo_name, branch_name keep 1 orderby created_at desc
        | choose repo_name, branch_name, pr_key, state, first_commit_at, created_at, first_review_at, merged_at
      ) using repo_name, branch_name into pr
    | groupby user_email, repo_name, pr.pr_key as pr_key, pr.state as state, pr.merged_at as merged_at aggregate sum(cost) as cost
    | groupby user_email aggregate sum(cost) as linked_cost, count_if(state == 'merged' && merged_at >= toUnixTime($p.timeRange.startTime, 'ms') && merged_at < toUnixTime($p.timeRange.endTime, 'ms')) as merged_prs
  ) using user_email into delivery
| create linked_cost from delivery.linked_cost
| create merged_prs from delivery.merged_prs
| create linked_share from if(total_cost > 0 && linked_cost != null, linked_cost / total_cost, null)
| create cost_per_merged_pr from if(merged_prs > 0, linked_cost / merged_prs, null)
| filter linked_share >= 0.5
| orderby linked_cost desc
| limit 20
```
Report the rows in the order the query returns them: the biggest linked spenders, each with `merged_prs` and `cost_per_merged_pr`. Keep that order and use the query's ratio. A null ratio means 0 merged PRs in the period.

For the users the query leaves out, run it again with the last three lines replaced by `| filter linked_share == null || linked_share < 0.5`, `| orderby total_cost desc`, `| limit 20`. List them apart as not measured, with `linked_share`.

### Why did X cost so much
"X costs a lot" is not an answer. Give **at least three concrete drivers**, each with its share of X's cost and the same share for the whole org in the same period, so the user sees what is unusual.

Scope X: for an epic, ticket or PR use ATTRIBUTED_REQUESTS + JOIN_TICKETS or JOIN_PRS with its filter. For a developer or session, use ATTRIBUTED_REQUESTS with `| filter user_email == '<EMAIL>'` or `session_id == '<SESSION_ID>'`. Then run the two breakdowns below with the scope filter, and run both again without it: that is the org baseline. The answer needs all four results.
```dataprime
| groupby model, query_source, effort aggregate
    sum(cost) as cost, sum(tokens) as tokens, count() as requests,
    sum(uncached_input) as uncached_input, sum(cache_read) as cache_read, sum(cache_write) as cache_write, sum(output) as output,
    avg(uncached_input + cache_read + cache_write) as avg_context_tokens
| orderby cost desc
| limit 30
```
```dataprime
| groupby session_id, user_email aggregate sum(cost) as cost, sum(tokens) as tokens, count() as requests, max(uncached_input + cache_read + cache_write) as max_context_tokens, min(request_ms) as first_ms, max(request_ms) as last_ms
| orderby cost desc
| limit 5
```
Read the drivers from the results. Give each driver as two numbers: its share of X's cost, and the same share in the org baseline.

| Driver | Field | What to say |
|---|---|---|
| Model | `model` | Share on Opus-class models vs. Sonnet/Haiku |
| Reasoning effort | `effort` | Share at `high`/`xhigh` |
| Subagents | `query_source` | `repl_main_thread*`/`sdk` = the main agent; `agent.builtin.<type>`, `agent.custom` = subagents by type; `prompt_suggestion`, `away_summary`, `generate_session_title` = background calls. These are examples: Claude Code sets the values and they change between versions, so classify the values the query returns (prefix `agent.` = subagent) and name the subagent types |
| Context size | `avg_context_tokens`, `max_context_tokens` | Large context on each request = long sessions without compaction |
| Cache | `cache_write`, `cache_read`, `uncached_input` | Large `cache_write` = the context is rebuilt again and again. A low read/write ratio = the cache is used badly |
| Concentration | top sessions | One long session (`last_ms - first_ms`, `requests`) that holds most of the cost |

End with one or two actions that the drivers support, e.g. "use Sonnet for the Explore subagents" or "start new sessions per task".

### Why did task X take so long
Cost alone does not explain a slow task. Read everything the sessions of X left behind: every log event and every span, not only the LLM requests. Scope X as in "Why did X cost so much": SESSION_EVENTS or SESSION_SPANS, then `| filter repo_name == '<ORG/REPO>' && branch_name == '<BRANCH>'`, or JOIN_TICKETS / JOIN_PRS with the ticket, epic or PR filter.

Run all four queries before you answer. Each one is part of the answer, not a follow-up.

1. **Calendar time.** SESSION_EVENTS + scope + JOIN_PRS, then:
```dataprime
| groupby repo_name, pr.pr_key as pr_key, pr.state as state, pr.first_commit_at as first_commit_at, pr.created_at as opened_at, pr.first_review_at as first_review_at, pr.merged_at as merged_at aggregate
    min(event_ms) as first_agent_ms, max(event_ms) as last_agent_ms, distinct_count(session_id) as sessions
| orderby opened_at
| limit 20
```
The gaps show whether the time went to coding (start of work → opened), to the wait for a review (opened → first review), or to the review itself (first review → merged). The start of work is the earlier of `first_agent_ms` and `first_commit_at`: commits from before the PR opened are not recorded. If the query returns no rows, X has no linked PR: say so, and run SESSION_EVENTS + scope without JOIN_PRS with `| groupby repo_name, branch_name aggregate min(event_ms) as first_agent_ms, max(event_ms) as last_agent_ms, distinct_count(session_id) as sessions` for the calendar span.
2. **What the sessions did.** SESSION_EVENTS + scope, then:
```dataprime
| groupby event, detail aggregate count() as events, sum(seconds) as seconds, count_if(failed) as failures, sum(cost) as cost, distinct_count(session_id) as sessions
| orderby seconds desc
| limit 50
```
3. **Where the time went, by operation.** SESSION_SPANS + scope, then:
```dataprime
| groupby operation, detail aggregate count() as spans, sum(seconds) as seconds, max(seconds) as max_seconds, count_if(failed) as failures
| orderby seconds desc
| limit 50
```
4. **Where the time went, by session.** SESSION_SPANS + scope, then:
```dataprime
| groupby session_id aggregate
    min(span_ms) as first_ms, max(span_ms) as last_ms,
    count_if(operation == 'claude_code.interaction') as user_turns,
    sum(if(operation == 'claude_code.interaction', seconds, 0)) as agent_seconds,
    sum(if(operation == 'claude_code.llm_request', seconds, 0)) as model_seconds,
    sum(if(operation == 'claude_code.tool.execution', seconds, 0)) as tool_seconds,
    sum(if(operation == 'claude_code.tool.blocked_on_user', seconds, 0)) as waiting_for_user_seconds
| orderby agent_seconds desc
| limit 20
```
Rows overlap, so compare them and do not add them. In the events, a `subagent_completed` holds the requests and tools of that subagent. In the spans, an interaction holds its LLM requests and tools, and a tool holds its wait for the user and its execution. Subagents run in parallel, so `model_seconds` and `tool_seconds` can be more than `agent_seconds`. If the spans dataset is missing or empty, say that the time breakdown needs the enhanced telemetry beta, and use `seconds` from SESSION_EVENTS.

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
| Rework | `user_prompt` count; `user_turns` | Many turns for one task = many corrections |
| Context | `compaction` | Each one means the context filled up |
| Errors and retries | `api_error`, `api_retries_exhausted`, `failures` | API failures that cost time |
| Hooks | `hook_execution_complete` by `detail` | Slow hooks that run on every tool call |
| Idle gaps | `first_ms`, `last_ms` against `agent_seconds` | A session open for days with little agent time |

Claude Code adds events and fields between versions. Report what the queries return, also when it is not in this table. To read one event type in full, query the logs directly: `source default/ai.raw.anthropic.claude_code.logs | filter firstNonNull($d.logRecord.attributes['session.id'], $d.attributes['session.id'], $d.attributes['session_id']) == '<SESSION_ID>' && firstNonNull($d.logRecord.body, $d.body) == 'claude_code.<event>' | limit 50`. Prompt and response text is there only when prompt capture is on.

### Least efficient teams
A team is the Jira project or the Linear team: the key prefix of the branch's ticket (`ABC-123` → `ABC`). If the user defines teams another way (a list of emails, an application or subsystem), filter by that. ATTRIBUTED_REQUESTS + JOIN_TICKETS + JOIN_PRS, then:
```dataprime
| create team from splitParts(ticket_key, '-', 1)
| create merged from pr.state == 'merged' && pr.merged_at >= toUnixTime($p.timeRange.startTime, 'ms') && pr.merged_at < toUnixTime($p.timeRange.endTime, 'ms')
| groupby team aggregate
    sum(if(merged, cost, 0)) as merged_cost, sum(if(merged, 0, cost)) as unmerged_cost,
    distinct_count(if(merged, concat(repo_name, '#', pr.pr_key:string), null)) as merged_prs,
    distinct_count(user_email) as developers
| create cost_per_merged_pr from if(merged_prs > 0, merged_cost / merged_prs, null)
| filter merged_prs >= 3
| orderby cost_per_merged_pr desc
| limit 20
```
Efficiency = the cost of the merged PRs per merged PR. Work on PRs that are not merged yet is `unmerged_cost`; report it apart from the ratio. The query ranks only teams with at least 3 merged PRs, because one or two PRs give a noisy ratio. The 3 is a rule of thumb. For the teams it leaves out, run it again with `| filter merged_prs < 3` and `| orderby unmerged_cost desc`, and list them apart. Then run "Why did X cost so much" for the worst team.

### AI vs. no-AI delivery speed
Median time from PR open to merge, AI PRs vs. PRs without AI, only in repositories where the agent merged at least one PR:
```dataprime
source system/__internal__.ai.coding_agents_roi_lifecycle between now() - 60d and now()
| filter entity == 'pr'
| dedupeby source_control, repo_name, pr_key keep 1 orderby flushed_at desc
| filter !endsWith(author_login, '[bot]') && (arrayContains(code_agents, '<AGENT>') || code_agents == null || arrayLength(code_agents) == 0) && state == 'merged' && merged_at >= toUnixTime($p.timeRange.startTime, 'ms') && merged_at < toUnixTime($p.timeRange.endTime, 'ms')
| join inner (
    source system/__internal__.ai.coding_agents_roi_lifecycle between now() - 60d and now()
    | filter entity == 'pr'
    | dedupeby source_control, repo_name, pr_key keep 1 orderby flushed_at desc
    | filter arrayContains(code_agents, '<AGENT>') && state == 'merged' && merged_at >= toUnixTime($p.timeRange.startTime, 'ms') && merged_at < toUnixTime($p.timeRange.endTime, 'ms')
    | groupby repo_name aggregate count() as ai_prs
  ) using repo_name into ai_repo
| groupby arrayContains(code_agents, '<AGENT>') as ai aggregate
    count() as merged_prs,
    percentile(0.5, merged_at - created_at) as median_time_to_merge_ms,
    percentile(0.5, if(first_review_at != null, first_review_at - created_at, null)) as median_open_to_review_ms
```
`<AGENT>` is a value of `code_agents` in the `pr` rows (e.g. `claude-code`). Read the values from the data when unsure.

### Cost by PR
ATTRIBUTED_REQUESTS + JOIN_PRS, then `| groupby repo_name, pr.pr_key as pr_key, pr.state as state aggregate sum(cost) as cost, sum(tokens) as tokens, distinct_count(user_email) as users | orderby cost desc | limit 20`.

## Answer

Lead with the ranking or number. Then give the period (UTC) and the limits that change how to read this answer, e.g. Claude Code only, hook-linked sessions only, users not measured.
