# ROI — cost and delivery by ticket, epic and developer

Use this reference for questions that connect AI spend to delivered work: spend per ticket, epic, initiative or project; delivery (merged PRs) per developer or team; spend against delivery; why a piece of work cost a lot or took long; AI versus no-AI time to merge. A count of PRs, commits or lines per agent, with no ticket, cost or time to merge in the question, is not ROI: use cross-agent.md, Combining agents (the Lines, commits, PRs row), never `code_agents` on the `pr` rows.

## Data sources

| Source | Holds |
|---|---|
| `system/ai.coding_agents_roi_lifecycle`, and `system/__internal__.ai.coding_agents_roi_lifecycle` for rows from before 2026-12-22 | One row per state flush of a pull request, ticket, session, or session→branch link. Field `entity` tells which. Read them together as `<ROI_ROWS>` (Rules) |
| `default/ai.raw.anthropic.claude_code.logs` | Claude Code OTel logs. Each `claude_code.api_request` event is one LLM request: `session.id`, `user.email`, `model`, `cost_usd`, tokens, `effort`, `query_source`. The other events tell what the session did: `tool_result`, `tool_decision`, `subagent_completed`, `compaction`, `api_error`, `user_prompt`, `hook_execution_complete`, `skill_activated`, `mcp_server_connection`, … |
| `default/ai.raw.anthropic.claude_code.spans` | Claude Code OTel spans, only when the enhanced telemetry beta is on. They hold the time: `claude_code.interaction` (one user turn), `claude_code.llm_request`, `claude_code.tool`, `claude_code.tool.execution`, `claude_code.tool.blocked_on_user` (the wait for a permission answer) |

| `entity` | Key fields |
|---|---|
| `pr` | `source_control`, `repo_name`, `pr_key`, `branch_name`, `title`, `author_login`, `state` (`open`/`merged`/`closed`), `created_at`, `first_commit_at`, `first_review_at`, `merged_at`, `ticket_key`, `code_agents` (array: `claude-code`, `codex`, `cursor`, …; empty = work without AI) |
| `ticket` | `ticket_tracking_platform` (`jira`/`linear`/`azure_boards`), `ticket_key`, `title`, `issue_type`, `hierarchy_level`, `hierarchy`, `top_level_ticket_name`, `top_level_ticket_type`, `status_category`, `story_points`, `assignee_email`, `completed_at`, `source_updated_at` |
| `session_branch_link` | `session_id`, `repo_name`, `branch_name`, `ticket_key`, `created_at`, `last_seen_at` |
| `session` | `session_id`, `code_agent` |

All times are epoch **milliseconds**. Never type an epoch number: compare with `toUnixTime($p.timeRange.startTime, 'ms')` and `toUnixTime($p.timeRange.endTime, 'ms')` for the period, and with `toUnixTime(@'<YYYY-MM-DDTHH:MM:SSZ>', 'ms')` for any other bound (the equal period before).

### What each row needs

- `pr` rows need the GitHub App connection. `ticket` rows need the Jira Cloud, Linear or Azure DevOps connection. `session` and `session_branch_link` rows need the Coralogix Claude Code hook (`CORALOGIX_HOOK`).
- **Check coverage first**: `<ROI_ROWS> | groupby entity aggregate count() as rows`. A missing entity means no rows in 60 days: that connection is missing or idle. Say that and don't report zero.
- When a cost query returns no rows, or the logs dataset does not exist, probe the export over 60 days, not the question's period:

  ```dataprime
  source default/ai.raw.anthropic.claude_code.logs between now() - 60d and now()
  | filter firstNonNull($d.logRecord.body, $d.body) == 'claude_code.api_request'
  | aggregate count() as requests
  ```

  No requests in 60 days: Claude Code's OTel export (`NATIVE_OTLP`) is missing, so cost is not measured, not zero. Requests in 60 days but none in the period: report zero cost for the period.
- **Cost is attributed for Claude Code only.** Other agents get PR counts but no per-ticket or per-PR cost.

## Rules

1. **Dedupe before anything else.** A row is re-flushed while it changes, so the newest flush is its state. Filter by date, state or `code_agents` only after the dedupe, or one PR counts in two periods:
   - `pr`: `| dedupeby source_control, repo_name, pr_key keep 1 orderby flushed_at desc`
   - `ticket`: `| create hierarchy from arrayJoin(hierarchy, ',') | dedupeby ticket_tracking_platform, ticket_key keep 1 orderby flushed_at desc | create hierarchy from if(hierarchy == '', [], arraySplit(hierarchy, ','))` (the archive fails a dedupe that carries the `hierarchy` arrays, so they cross it as text)
2. **Time ranges.** Rows of the lifecycle datasets are flushed when they change, not daily, so every read of them is `<ROI_ROWS>`, which pins its own window: `source system/ai.coding_agents_roi_lifecycle between now() - 60d and now() | union (| source system/__internal__.ai.coding_agents_roi_lifecycle between now() - 60d and now() |)`. The union lets a dedupe keep an item's newest row across both. When it fails with `source does not exist` or `mixing dataset_version_id selectors` (the team has only one of them), run the query again with the first source alone, then with the second alone. On any other error keep the union: check the query against this text (each union closes with `|)`, and both names start with `system/`) and run it again, because one source alone misses rows. The query's time range does not limit that read. For a period longer than 60 days, raise both `60d` to cover it.
   A ticket or epic tree, or any "latest state" of tickets or PRs, is never cut at the window end: never filter on `flushed_at` or end the read at the period's end; dedupe the rows read through now to their newest flush.
   The question's period is the query's time range: set it to the period (UTC) and leave the queries as they are.
3. **Cost** = `cost_usd` on the `claude_code.api_request` log. It is Claude Code's own estimate at list price, not what the org pays for subscription seats. Without the log export, per-user spend still comes from `sum by (user_email) (sum_over_time(claude_code_cost_usage_USD_total[<range>]))` (claude-code.md), but it has no ticket or PR.
4. **Attribution.** A request counts for a branch only when its session was linked to that branch by the hook, and only between the link's `created_at` and `last_seen_at`. When the links of one session overlap in time, the request counts for the branch whose link started last. A branch belongs to its newest link (dedupe per branch first, then drop a null ticket: when the newest link has no ticket, the branch has none), and to its newest PR. Spend in sessions with no branch link has no ticket or PR, so a ticket's cost is a lower bound. Cost is tied to a ticket only when the branch's key has a `ticket` row of one tracker: the one the user names, else the first of Jira, Linear, Azure DevOps that has `ticket` rows (after JOIN_TICKETS, `ticket.ticket_tracking_platform == '<tracker>'`); a key with no row of that tracker is not tied. This one-tracker choice is only for tied cost: tickets, delivered tickets and the people who delivered them count every tracker. Cost not tied = all `api_request` cost - tied cost. Every `api_request` row is one request: never dedupe them by the log's `request_id`. A ticket's, epic's or PR's cost counts only its requests in the period. The one exception is a question about one named session: use One session's links (Definitions) for it.
5. **"Doesn't deliver" needs coverage.** Delivery is known only for hook-linked sessions. Compare linked spend with linked delivery. A user with no linked session, or with less than half of their cost in linked sessions, is **not measured** (the hook is missing on some or all of their machines). Report them as "not measured", apart from the ranking.
6. **Jira hierarchy.** `hierarchy` lists ancestor keys, nearest first. `hierarchy_level`: sub-task −1, standard issue 0, epic 1. Higher levels and issue-type names are set by each customer: never filter on a type name. A ticket's epic is the ticket itself when `hierarchy_level == 1`, `hierarchy[0]` when it is 0, and `hierarchy[1]` when it is −1. **Linear** `hierarchy` holds project/initiative ids, not names. Only the top one has a name (`top_level_ticket_name`), so group Linear by top level. **Azure DevOps** levels: Epic 2, Feature 1, backlog item 0, task −1; a ticket's epic is itself at level 2, else the last element of `hierarchy` when `top_level_ticket_type == 'Epic'`. **Done** = `status_category` `done` in Jira, `completed` in Linear and Azure DevOps.
7. **Bots.** Every PR count keeps every author, bots included (they merge in seconds and can skew a median). One exception: every no-AI figure leaves out PRs whose `author_login` contains `[bot]`.
8. **Medians and filters.** Compute medians in the query with `percentile(0.5, <expr>)`; an exact median of exported rows can differ by a few percent. Filter several users or keys with `toLowerCase(user_email).in('<a>', '<b>')` (or `<field>.in(...)`); `~` matches a substring of one string, never an alternation.
9. Show repositories as `org/repo`, and when `source_control == 'github'`, link PRs as `https://github.com/<repo_name>/pull/<pr_key>`.

## Which PRs count

Decide this before writing a query.

| The answer is | Query | `code_agents` |
|---|---|---|
| **One named session** (its id is in the question): its cost per PR, branch or ticket, and what its tickets cost across all sessions | One session's links (below): its whole life, never cut to the question's period | Never |
| How many PRs of **one named** developer or model, their rates or times (also per day, ticket or epic; stages: the Stages query) | ATTRIBUTED_REQUESTS + **PERSON_PRS** | Inside the block |
| The same for the org, a ticket or an epic | Deduped `pr` rows; a PR's ticket is its own `ticket_key` | Filter `arrayContains(code_agents, '<AGENT>')` |
| The agent's merged PRs with their cost: the costliest ones, how many have any cost | The same rows, merged in the period, with Cost by PR **left**-joined (no cost = 0). Never start from Cost by PR: it also holds PRs that are not the agent's | Filter, as above |
| **Two or more** developers or models side by side: a list, or a top 5, also when an earlier query gave you the names | ATTRIBUTED_REQUESTS + JOIN_PRS; the period before is a separate run | Never |
| Cost of one named developer or model on PRs, and the list of PRs with that cost | ATTRIBUTED_REQUESTS + JOIN_PRS | Never |

Per ticket or epic one person worked on, always run both queries, also when only PR counts are asked: the rows are every ticket or epic of their ATTRIBUTED_REQUESTS + JOIN_TICKETS, with its cost; the PR counts come from PERSON_PRS by `pr.ticket_key`, the PR's own ticket. A row with no PR stays, as 0.

## Building blocks

Paste these verbatim, with `<ROI_ROWS>` written out (rule 2), then group and filter as the definitions below say.

**ATTRIBUTED_REQUESTS**: one row per Claude Code request on a linked branch: `request_ms`, `cost`, `tokens`, `model`, `user_email`, `repo_name`, `branch_name`, and the cost drivers `session_id`, `query_source`, `effort`, `uncached_input`, `cache_read`, `cache_write`, `output`.
```dataprime
<ROI_ROWS>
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
    | create event_id from $m.cxEventId
    | choose event_id, session_id, request_ms, cost, tokens, model, user_email, query_source, effort, uncached_input, cache_read, cache_write, output
  ) using session_id into request
| filter request.request_ms >= created_at && request.request_ms <= last_seen_at
| dedupeby request.event_id keep 1 orderby created_at desc
| choose request.request_ms as request_ms, request.cost as cost, request.tokens as tokens, request.model as model, request.user_email as user_email, repo_name, branch_name, session_id, request.query_source as query_source, request.effort as effort, request.uncached_input as uncached_input, request.cache_read as cache_read, request.cache_write as cache_write, request.output as output
```

**SESSION_EVENTS**: one row per Claude Code log event, of any type, on a linked branch: `event_ms`, `event`, `detail` (the tool, subagent type, request source, skill, hook or trigger), `seconds`, `failed`, `cost`, `session_id`, `repo_name`, `branch_name`.
```dataprime
<ROI_ROWS>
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

**SESSION_SPANS**: the same for Claude Code spans. Take SESSION_EVENTS and replace the lines inside its `join inner ( ... )` with these. The columns keep their names: `event` is the span's operation, `detail` the tool, request source or permission decision, `cost` null.
```dataprime
    source default/ai.raw.anthropic.claude_code.spans
    | create event_ms from toUnixTime($m.timestamp, 'ms')
    | filter event_ms >= toUnixTime($p.timeRange.startTime, 'ms') && event_ms < toUnixTime($p.timeRange.endTime, 'ms')
    | create session_id from tags['session.id']:string
    | create event from $l.operationName
    | create detail from firstNonNull(tags['tool_name'], tags['query_source_safe'], tags['decision']):string
    | create seconds from duration / 1000000
    | create failed from tags['success']:string == 'false'
    | create cost from null:number
    | create event_id from spanID
    | choose event_id, session_id, event_ms, event, detail, seconds, failed, cost
```

**JOIN_TICKETS**: append after ATTRIBUTED_REQUESTS, SESSION_EVENTS or SESSION_SPANS. It adds `ticket_key` and `ticket.*`. The ticket rows are deduped by `ticket_key` alone, so a key that exists in both Jira and Linear cannot count a request twice.
```dataprime
| join inner (
    <ROI_ROWS>
    | filter entity == 'session_branch_link'
    | dedupeby repo_name, branch_name keep 1 orderby flushed_at desc
    | filter ticket_key != null
    | choose repo_name, branch_name, ticket_key
  ) using repo_name, branch_name into link
| create ticket_key from link.ticket_key
| join left (
    <ROI_ROWS>
    | filter entity == 'ticket'
    | create hierarchy from arrayJoin(hierarchy, ',')
    | dedupeby ticket_key keep 1 orderby flushed_at desc
    | create hierarchy from if(hierarchy == '', [], arraySplit(hierarchy, ','))
    | choose ticket_key, title, ticket_tracking_platform, hierarchy_level, hierarchy, top_level_ticket_name, top_level_ticket_type, status_category, completed_at
  ) using ticket_key into ticket
```

**JOIN_PRS**: append after ATTRIBUTED_REQUESTS, SESSION_EVENTS or SESSION_SPANS. It adds `pr.*`, the branch's newest PR (picked with `max_by`: the archive fails a second `dedupeby` on `<ROI_ROWS>`). It can follow JOIN_TICKETS. Never for how many PRs one named person has: PERSON_PRS.
```dataprime
| join inner (
    <ROI_ROWS>
    | filter entity == 'pr'
    | dedupeby source_control, repo_name, pr_key keep 1 orderby flushed_at desc
    | groupby repo_name, branch_name aggregate max_by(created_at, pr_key) as pr_key, max_by(created_at, state) as state, max_by(created_at, first_commit_at) as first_commit_at, max(created_at) as created_at, max_by(created_at, first_review_at) as first_review_at, max_by(created_at, merged_at) as merged_at
  ) using repo_name, branch_name into pr
```

**PERSON_PRS**: append after ATTRIBUTED_REQUESTS. Only when the question itself names one developer or model; never for a top N. One row (`pr.*`) per agent PR they worked on. For a named model, the first line is `| filter model == '<model>'` instead. To compare with the period before, start the query's time range there and bound `pr.merged_at` and `pr.created_at` with typed dates.
```dataprime
| filter user_email == toLowerCase('<email>')
| groupby repo_name, branch_name aggregate count() as requests
| join inner (
    <ROI_ROWS>
    | filter entity == 'pr'
    | dedupeby source_control, repo_name, pr_key keep 1 orderby flushed_at desc
    | filter arrayContains(code_agents, '<AGENT>')
    | choose repo_name, branch_name, pr_key, ticket_key, state, created_at, first_review_at, merged_at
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
- **A Linear project or initiative, or any top-level item named by the user**, has no key to filter on: find the exact `top_level_ticket_name` from `ticket` rows (`top_level_ticket_name ~ '<words>'`), then filter `ticket.top_level_ticket_name == '<NAME>'`. Only the top level has a name: a Linear project that sits under an initiative cannot be selected by name. Say so, and offer its initiative. Say so when the name filter merges items that share a name.
- **Team**: the Jira project or the Linear team, which is the key prefix of the branch's ticket (`splitParts(ticket_key, '-', 1)`: `ABC-123` → `ABC`). The Coralogix team a question names ("our <name> team") is the whole dataset: never filter on it. If the user defines teams another way (a list of emails, an application or subsystem), filter by that.

- **Active in the period** (a ticket or epic): on the newest rows, any ticket of its family (itself and everything under it) has `completed_at` or `source_updated_at` in the period, or an agent's merged PR in the period has its `ticket_key` in the family, or the family has attributed cost in the period. Count their union; an epic known only from its tickets' `hierarchy` counts too.
- **Delivered ticket**: a work item (Jira or Azure DevOps level 0, any Linear issue) whose newest row is done (rule 6) with `completed_at` in the period. **Delivered tickets per person**: it counts for every person with attributed requests (ATTRIBUTED_REQUESTS + JOIN_TICKETS) in the period on it or on one of its sub-tasks, whoever is the assignee. `ticket.status_category` and `ticket.completed_at` are the branch's own ticket; for a sub-task, read its parent's (`ticket.hierarchy[0]`) from the deduped `ticket` rows.
- **Average cost per ticket or epic** = attributed cost ÷ the tickets or epics that have attributed cost. No linked session = not measured, not $0.

### One session's links

Only for a question about one named session: what it cost per ticket or PR, and what its tickets cost across all sessions. A link counts over its whole life, under its own `ticket_key`, also when the question gives a period for the session: the period only says which session is meant. Take ATTRIBUTED_REQUESTS with these changes, and no JOIN_TICKETS:
1. After the link `dedupeby`, filter `session_id == '<ID>'` for the session's own cost, or `ticket_key.in(<its links' tickets>)` for those tickets' cost across every session.
2. Keep `ticket_key` in the link `choose` and the last `choose`, and group by it (or by `repo_name`, `branch_name`: a PR's cost is its branch's cost).
3. Replace the `dedupeby` after the join with `| dedupeby request.event_id, <what you group by> keep 1 orderby created_at desc`: a request counts once per ticket (or PR), also when two links of that ticket overlap, and once for each ticket when the links belong to different ones, so the tickets of a session can add up to more than the session. Remove the `request_ms` period line, and set the time range to the last 60 days through now, as the links are read: the join already keeps only requests inside each link's life, so a wide range changes nothing, and a shorter one silently loses cost (other sessions of a ticket can start before the named one).

### Delivery

- **Merged PR in the period**: `state == 'merged'` **and** `merged_at` in the period. Every count of merged PRs below means this, unless it says merged now. Opened in the period: `created_at` in the period. Time to merge = `merged_at - created_at` (ms); open to first review = `first_review_at - created_at`.
- **Merge rate** = PRs opened in the period that are merged now (whenever they merged) ÷ PRs opened in the period. PRs created and merged across the GitHub organization, with no ticket, cost or AI in the question, use the org totals in github-copilot.md (Pull requests).
- **PRs of a ticket or epic**: the agent's `pr` rows whose own `ticket_key` is in its family (not the branch's link ticket), opened or merged in the period, then `| aggregate count() as prs, count_if(state == 'merged') as merged`. "How many merged" is this `merged`: merged by now, also after the period. Never answer with the ones merged inside the period.
- **Stages** of merged, reviewed PRs, agent and no-AI side in one query. A stage's share = its median ÷ the sum of the side's medians. The first stage runs from the agent's first session on the branch to the PR's opening; a question that calls it "first commit to PR opened" means this stage (`first_commit_at` is not recorded before a PR opens, so never use it here). The no-AI side has no first stage: the query returns null, print "not measured" and no number. The `join inner` keeps repository set 1 of AI versus no-AI speed (below): never drop it. Time to merge uses every merged PR, reviewed or not.
  ```dataprime
  <ROI_ROWS>
  | filter entity == 'pr'
  | dedupeby source_control, repo_name, pr_key keep 1 orderby flushed_at desc
  | filter state == 'merged' && first_review_at != null
  | filter merged_at >= toUnixTime($p.timeRange.startTime, 'ms') && merged_at < toUnixTime($p.timeRange.endTime, 'ms')
  | create side from case {
      arrayContains(code_agents, '<AGENT>') -> 'agent',
      (code_agents == null || arrayLength(code_agents) == 0) && !author_login.contains('[bot]') -> 'no AI',
      _ -> null
    }
  | filter side != null
  | join inner (
      <ROI_ROWS>
      | filter entity == 'pr'
      | dedupeby source_control, repo_name, pr_key keep 1 orderby flushed_at desc
      | filter state == 'merged' && arrayContains(code_agents, '<AGENT>')
      | filter merged_at >= 2 * toUnixTime($p.timeRange.startTime, 'ms') - toUnixTime($p.timeRange.endTime, 'ms') && merged_at < toUnixTime($p.timeRange.endTime, 'ms')
      | groupby repo_name aggregate count() as agent_prs
    ) using repo_name into repo
  | join left (
      <ROI_ROWS>
      | filter entity == 'session_branch_link'
      | groupby repo_name, branch_name aggregate min(created_at) as first_session
    ) using repo_name, branch_name into link
  | groupby side aggregate count() as prs,
      percentile(0.5, if(side == 'agent' && link.first_session <= created_at, created_at - link.first_session, null)) as session_to_open_ms,
      percentile(0.5, first_review_at - created_at) as open_to_review_ms,
      percentile(0.5, merged_at - first_review_at) as review_to_merge_ms
  ```
  One named developer or model: before the last `groupby`, left-join their ATTRIBUTED_REQUESTS grouped by `repo_name`, `branch_name` (`aggregate count() as requests`) `into touched`, then `| filter side == 'no AI' || touched.requests > 0`. The no-AI side is never narrowed by developer or model.

- **Merged PRs per developer or per model** (only a list with a row for each): ATTRIBUTED_REQUESTS + JOIN_PRS, `pr.state == 'merged'` and `pr.merged_at` in the period, rolled up to one row per (`user_email`, `repo_name`, `pr.pr_key`) first, then counted (per model: by `model`). Say both limits: a PR counts for each developer who worked on it, and only with Claude Code requests inside the period.
- **All merged PRs, with or without AI**: the deduped `pr` rows alone, keyed by GitHub `author_login`, not email; bots kept (rule 7). An AI PR has `arrayLength(code_agents) > 0`.
- **Cost per merged PR and unmerged share of the whole period** (no ticket, epic, team or user scope): AI cost = the list cost of all Claude products (claude-products.md, List cost: API list cost plus the request-log cost of what the API does not cover). Cost per merged PR = AI cost ÷ the agent's PRs merged in the period. Unmerged share = max(AI cost - merged cost, 0) ÷ AI cost (merged cost: Cost by PR). A list per developer or per model: each row's list cost by the same rule ÷ its PRs merged in the period (Merged PRs per developer or per model). "As Anthropic reports it" takes the API's cost only, also to pick the top people (claude-products.md, API only). Asked for billed cost: API `actual` cost ÷ merged PRs, only for what the API covers, and no unmerged share (attributed cost has no billed basis). Ratios below use attributed cost.
- **Team efficiency** (cost per merged PR of a team): the cost of the team's merged PRs ÷ its distinct merged PRs (`concat(repo_name, '#', pr.pr_key:string)`). Cost on PRs not merged yet is unmerged cost: report it apart from the ratio. Rank only teams with at least 3 merged PRs and list the others apart, by unmerged cost.
- **AI versus no-AI speed**: median time to merge of all PRs merged in the period (without the Stages query's `first_review_at` filter), per `side` as in that query, in two repository sets, built separately:
  1. Merged counts and median time to merge, both periods: repositories where `<AGENT>` merged at least one PR in the period or the equal period before it (one set for both periods).
  2. No-AI merge rate (Merge rate above): repositories where `<AGENT>` merged a PR in the period itself only. Never reuse set 1 for the merge rate. `<AGENT>` is a value of `code_agents` in the `pr` rows (e.g. `claude-code`); read the values from the data when unsure.
- **Cost by PR**: ATTRIBUTED_REQUESTS + JOIN_PRS grouped by `repo_name`, `pr.pr_key`, `pr.state`. **Merged cost** = the period's requests on PRs with `pr.state == 'merged'` now, whenever they merged; a count of merged PRs still needs `merged_at` in the period.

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
| Subagents | `query_source` | `repl_main_thread*`/`sdk` = the main agent; `agent.builtin.<type>`, `agent.custom` = subagents by type; `prompt_suggestion`, `away_summary`, `generate_session_title` = background calls. The values change between versions: classify what the query returns (prefix `agent.` = subagent) and name the subagent types |
| Context size | average and max context size | Large context on each request = long sessions without compaction |
| Cache | `cache_write`, `cache_read`, `uncached_input` | Large `cache_write` = the context is rebuilt again and again. A low read/write ratio = the cache is used badly |
| Concentration | top sessions | One long session that holds most of the cost |

End with one or two actions that the drivers support, e.g. "use Sonnet for the Explore subagents" or "start new sessions per task".

### Why task X took so long

Cost alone does not explain a slow task. Read everything the sessions of X left behind: every log event and every span, not only the LLM requests. Scope X with SESSION_EVENTS or SESSION_SPANS and `repo_name`/`branch_name`, or JOIN_TICKETS / JOIN_PRS with the ticket, epic or PR filter. Answer from all four of these:

1. **Calendar time** (SESSION_EVENTS + JOIN_PRS, per PR): first and last `event_ms` and sessions, next to the PR's `first_commit_at`, `created_at`, `first_review_at` and `merged_at`. Coding = start of work → opened, waiting for review = opened → first review, review = first review → merged. The start of work is the earlier of the first agent event and `first_commit_at`: commits from before the PR opened are not recorded. If X has no linked PR, say so and give the calendar span per `repo_name`, `branch_name`.
2. **What the sessions did** (SESSION_EVENTS): events, seconds, failures, cost and sessions per `event` and `detail`.
3. **Where the time went, by operation** (SESSION_SPANS): spans, seconds, max seconds and failures per `event` and `detail`.
4. **Where the time went, by session** (SESSION_SPANS, per `session_id`): user turns = count of `claude_code.interaction`; agent seconds = seconds of `claude_code.interaction`; model seconds = `claude_code.llm_request`; tool seconds = `claude_code.tool.execution`; waiting-for-user seconds = `claude_code.tool.blocked_on_user`; first and last `event_ms`.

Rows overlap (an interaction holds its requests and tools, a tool its wait for the user, a `subagent_completed` that subagent's work), so compare them and do not add them. Subagents run in parallel, so model and tool seconds can be more than agent seconds. If the spans dataset is missing or empty, say that the time breakdown needs the enhanced telemetry beta, and use `seconds` from SESSION_EVENTS.

Answer with the calendar time of X and its largest gap; agent, model, tool and wait-for-user time of the heaviest sessions; the three strongest signals below that have a number (seconds, count or failures); and one or two actions they support.

| Signal | Where | What to say |
|---|---|---|
| Slow or failing tools | `tool_result` by `detail`; `claude_code.tool` spans | The tools with the most seconds and failures, e.g. long `Bash` runs (builds, tests), MCP tools |
| Wait for the user | `claude_code.tool.blocked_on_user`; `tool_decision` | Time the agent stood still for a permission answer; many `reject` decisions |
| Subagents | `subagent_completed` by `detail` | How many, which types, their total time |
| Rework | `user_prompt` count; user turns | Many turns for one task = many corrections |
| Context | `compaction` | Each one means the context filled up |
| Errors and retries | `api_error`, `api_retries_exhausted`, failures | API failures that cost time |
| Hooks | `hook_execution_complete` by `detail` | Slow hooks that run on every tool call |
| Idle gaps | first and last `event_ms` against agent seconds | A session open for days with little agent time |

Claude Code adds events and fields between versions. Report what the queries return, also when it is not in this table. To read one event type in full, query the logs directly: `source default/ai.raw.anthropic.claude_code.logs | filter firstNonNull($d.logRecord.attributes['session.id'], $d.attributes['session.id'], $d.attributes['session_id']) == '<SESSION_ID>' && firstNonNull($d.logRecord.body, $d.body) == 'claude_code.<event>' | limit 50`. Prompt and response text is there only when prompt capture is on.

## Answer

Lead with the ranking or number. Then give the period (UTC) and the limits that change how to read this answer, e.g. Claude Code only, hook-linked sessions only, users not measured.
