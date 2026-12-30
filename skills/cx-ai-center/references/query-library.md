# AI Center query building

How to put an AI Center query together from the building blocks, the capped sample for reading conversations, and recipes for the parts that are hard to get right: reading and extracting conversations, issue detection, time to response, tool names and tool calls, and agent chains. The filters, attribute types, metric definitions and exact expressions are in data-model.md; evaluation and guardrail tags and the issue definitions are in evaluations-and-guardrails.md; how to use the results is in playbooks.md.

## Compose the query yourself

There are no ready per-metric queries. Write one minimal query for exactly what is asked, in this order:

1. `source spans`.
2. **Scope:** `| filter $l.applicationName == '<APP>' && $l.subsystemName == '<SUB>'` with the exact pair from the application list; drop it for an org-wide question.
3. **Filter:** the GenAI filter, or the GenAI plus guardrails filter for AI-span metrics (data-model.md, "Which filter for which metric").
4. **Values:** `create` only the expressions the question needs, copied from data-model.md "Exact expressions" (cost, tokens, cache, model, user, error, guardrail action, tool call). Cast every other tag by its type.
5. **Aggregate** over all matching data:
   - one value: `| aggregate ...`;
   - per dimension: `| groupby <dimension> aggregate ...` (the app pair, `model`, `user`, `$l.operationName`, `gen_ai.provider.name`, an eval type);
   - over time: `| groupby roundTime($m.timestamp, <interval>ms) as Time aggregate ... | orderby Time`.
   Functions: `count()`, `count_if(<condition>)`, `sum`, `avg`, `min`, `max`, `percentile(<fraction>, <value>)`, `distinct_count`, `collect(<value>, distinct=true)`.
   A breakdown by an attribute has one row per value that is set: group by exactly the attribute asked about (a GenAI operation is `gen_ai.operation.name`; never `firstNonNull` it with another field such as `$l.operationName`) and `filter <dimension> != null` first, so there is no null or substitute row (an empty value is set and stays a row), unless a total must add up (cost and tokens keep the `unknown` model row, data-model.md) or data-model.md counts the nameless row (MCP tools).
6. **Rates:** compute the part and the whole in the same aggregate, then `| create <rate> from <part> * 100.0 / <whole>`. A span-level rate counts spans; a trace-level rate first rolls up per trace (`groupby $d.traceID aggregate max(if(<condition>,1,0)) as flag`) and then counts the trace rows.
7. **Ranking:** `| orderby <measure> desc | limit <N>`, with the measure and N from the question.
8. **Check the result is complete.** If `cx` reports a `bytesScannedLimitWarning`, the scan stopped early and the numbers are partial. Split the scan into smaller parts and combine them: by time range (one query per day) for sums and counts, which add up; by a key that never spans two parts (for example the app pair) for a distinct count, which does not add across time ranges. If you cannot split it, say the value is partial.

Keep only the aggregations asked for and report only those values. **A breakdown answer is complete and exact:** one row for every value of the grouping dimension in scope, however many (a group whose measured value is empty or 0, such as a 0% rate, stays as a row; never summarize or fold zero rows into a statement) (for a long list use a compact table with one row per value; never an "other" row, "and N more", a top-N cut the question did not ask for, or rows only in a file), and no row outside the scope (a null or `unknown` value the definition drops, another class than the one asked). Write every value in full (no patterns, ranges or shared "base set" shorthand for lists such as the models of each app). Anything left out gets one sentence after the table, not a row. Aggregations (counts, cost, error and issue rates, percentiles, score distributions) return **all matching data** in the time window; never sample them.

## Read at most 150 traces: matched vs read

When the answer comes from **reading the conversations** (satisfaction, sentiment, topics, quality, summaries, "read the last day and tell me if X"), never run the heavy query over all of an app's interactions. Cap the sample at **150** (100 by default; 50 to 150 when each unit is large) and run the heavy query over that sample only. The result tells you how many matched and how many you read; **always report both** (for example "312 interactions matched; I read 100") and offer to narrow.

**Do not sample in two cases:**

1. **An exact metric:** `count` / `distinct_count`, sums (cost, tokens), error or issue rates, percentiles, "how many ...". Compute over all matching data, still scoped by a tight time window and indexed filters; a sample gives a wrong number. To count interactions, conversations or sessions, first find the app's own ID (data-model.md).
2. **A specific target or a needle:** a given `traceID`, one user's session, "the last 5 traces", or "does **any** interaction do X / find the one where ...". Filter directly to the target (for a needle, filter on the condition itself and read or count the matches); a sample could miss it.

**Trace-level reads** (one interaction at a time: satisfaction, sentiment, topics, per-session content) take **two steps**.

Step 1: get the capped distinct trace IDs (cheap, IDs only). Put the question's own scope (time window, app, user, model) on this query; keep the message filter only when the question needs the conversation (it covers both conventions).

```dataprime
source spans
| filter $l.applicationName == '<APP>' && $l.subsystemName == '<SUB>'
| filter (tags['gen_ai.system']:string != null || tags['gen_ai.provider.name']:string != null || tags['gen_ai.operation.name']:string != null) && !(['cursor-agent','codex_cli_rs','codex_exec','codex-app-server','github-copilot','copilot-chat','gemini-cli','qwen-code','claude-code','claude-code-desktop','claude-code-daemon','claude-platform','openclaw','clawdbot','openclaw-gateway','opencode','goose','hermes-agent','mistral-vibe','augment-cosmos'].arrayContains($l.serviceName)) && !(tags['mcp.method.name']:string != null && tags['span.kind']:string == 'server')
| filter tags['gen_ai.input.messages'] != null || tags['gen_ai.output.messages'] != null || tags['gen_ai.prompt.0.role'] != null
| distinct $d.traceID
| limit 100
```

Step 2: paste the returned IDs into `| filter ['<TRACE_ID_1>','<TRACE_ID_2>'].arrayContains($d.traceID)` and run the heavy query over only those traces; it inherits the scope through the IDs. The extraction queries below are the usual step 2. **Span-level reads** (per span, no per-interaction grouping) skip the ID round-trip: add `| limit <N>` (at most 150) right after the GenAI filter and run the heavy query over that capped set.

## Reading conversations

### List interactions with their messages

A template: keep, drop or add lines as the question needs (drop the app filter for an org-wide question). `ts_ms`, `trace_id`, `span_id`, `application` and `subsystem` identify each interaction for citing it.

```dataprime
source spans
| filter $l.applicationName == '<APP>' && $l.subsystemName == '<SUB>'
| filter (tags['gen_ai.system']:string != null || tags['gen_ai.provider.name']:string != null || tags['gen_ai.operation.name']:string != null) && !(['cursor-agent','codex_cli_rs','codex_exec','codex-app-server','github-copilot','copilot-chat','gemini-cli','qwen-code','claude-code','claude-code-desktop','claude-code-daemon','claude-platform','openclaw','clawdbot','openclaw-gateway','opencode','goose','hermes-agent','mistral-vibe','augment-cosmos'].arrayContains($l.serviceName)) && !(tags['mcp.method.name']:string != null && tags['span.kind']:string == 'server')
| filter tags['gen_ai.input.messages'] != null   // spans that carry the conversation; no :string cast, so a structured value is kept
| choose $m.timestamp as ts, toUnixTime($m.timestamp, 'milli') as ts_ms,
         $d.traceID as trace_id, $d.spanID as span_id,
         $l.applicationName as application, $l.subsystemName as subsystem,
         tags['gen_ai.conversation.id']:string as conversation,
         tags['gen_ai.request.model']:string as model,
         tags['gen_ai.input.messages']:string as input_messages,
         tags['gen_ai.output.messages']:string as output_messages
| orderby ts desc
| limit 100
```

For an indexed-convention app, filter on `tags['gen_ai.prompt.0.role'] != null` instead and use the indexed extraction query below for the text.

### List one row per trace

For "the last 5 traces" and similar, use a **projection** (`choose` then `dedupeby`), **not** `groupby ... aggregate max_by(...)`. A trace listing is a set of rows, not an aggregation; aggregating collapses to one row per group and mangles the message columns. Keep message fields as plain `choose` string columns.

```dataprime
source spans
| filter $l.applicationName == '<APP>' && $l.subsystemName == '<SUB>'
| filter (tags['gen_ai.system']:string != null || tags['gen_ai.provider.name']:string != null || tags['gen_ai.operation.name']:string != null) && !(['cursor-agent','codex_cli_rs','codex_exec','codex-app-server','github-copilot','copilot-chat','gemini-cli','qwen-code','claude-code','claude-code-desktop','claude-code-daemon','claude-platform','openclaw','clawdbot','openclaw-gateway','opencode','goose','hermes-agent','mistral-vibe','augment-cosmos'].arrayContains($l.serviceName)) && !(tags['mcp.method.name']:string != null && tags['span.kind']:string == 'server')
| choose toUnixTime($m.timestamp, 'milli') as ts_ms, $d.traceID as trace_id, $d.spanID as span_id,
         $l.applicationName as application, $l.subsystemName as subsystem,
         tags['gen_ai.request.model']:string as model
| dedupeby trace_id keep 1 orderby ts_ms desc
| orderby ts_ms desc
| limit <N>
```

### Extract the transcript: current convention

For `gen_ai.input.messages` / `gen_ai.output.messages`. Parse the JSON with `jsonobject`, keep only `user` and `assistant` roles and `type:"text"` parts. This structurally drops the system prompt and tool traffic, so a `tool_call` or `tool_call_response` part is never mistaken for spoken text, and it is robust to escaping and turn order. One transcript per span. Run it over the step-1 IDs:

```dataprime
source spans
| filter ['<TRACE_ID_1>','<TRACE_ID_2>'].arrayContains($d.traceID)
| filter tags['gen_ai.input.messages'] != null || tags['gen_ai.output.messages'] != null
| create input_json from concat('{"messages":', firstNonNull(tags['gen_ai.input.messages'], '[]'), '}')
| create output_json from concat('{"messages":', firstNonNull(tags['gen_ai.output.messages'], '[]'), '}')
| extract input_json into input_parsed using jsonobject()
| extract output_json into output_parsed using jsonobject()
| create all_messages from arrayConcat(input_parsed.messages, output_parsed.messages)
| explode all_messages into message original preserve
| filter ['user','assistant'].arrayContains(message.role)
| explode message.parts into part original preserve
| filter part.type == 'text' && trim(firstNonNull(part.content, '')) != ''
| create line from concat(message.role, ': ', part.content)
| groupby $d.traceID as trace_id, $d.spanID as span_id aggregate collect(line) as lines
| create conversation_text from arrayJoin(lines, '\n')
| choose trace_id, span_id, conversation_text
```

Assistant reasoning (`<thinking>`) arrives as a `text` part and is included; that is expected. For the full transcript **including** tool calls and results and the exact structure, `choose` the raw `tags['gen_ai.input.messages']` / `tags['gen_ai.output.messages']` strings and read them directly.

**Aggregate instead of read** (for example the top user questions): keep only `message.role == 'user'` before the parts explode, then `| groupby part.content aggregate count() as times | orderby times desc`.

### Extract the transcript: indexed convention

For `gen_ai.prompt.<n>` / `gen_ai.completion.<n>`. DataPrime cannot enumerate the numbered keys, so serialize the span with `$d:string`, `multi_regexp` every role and content pair at once (any message count), re-pair them by index, and keep `user` and `assistant` turns with non-empty content (drops `system`, `role:'tool'` results, and tool-call turns, which have no content). Run it over the step-1 IDs:

```dataprime
source spans
| filter ['<TRACE_ID_1>','<TRACE_ID_2>'].arrayContains($d.traceID)
| filter tags['gen_ai.prompt.0.role'] != null
| create doc_json from $d:string
| extract doc_json into matches using multi_regexp(e=/"gen_ai\.(prompt|completion)\.(\d+)\.(role|content)":"((?:[^"\\]|\\.)*)"/)
| explode matches into m original preserve
| extract m into p using regexp(e=/"gen_ai\.(?<grp>prompt|completion)\.(?<idx>\d+)\.(?<kind>role|content)":"(?<value>(?:[^"\\]|\\.)*)"/)
| groupby $d.traceID as trace_id, $d.spanID as span_id, p.grp:string as grp, p.idx:number as idx
    aggregate any_value(if(p.kind == 'role', p.value:string, null)) as role,
              any_value(if(p.kind == 'content', p.value:string, null)) as content
| filter (role == 'user' || role == 'assistant') && content != null && trim(content) != ''
| create line from concat(if(grp == 'prompt', '0', '1'), ':', padLeft(idx:string, 5, '0'), ':::', role, ': ', content)
| groupby trace_id, span_id aggregate arrayJoin(arraySort(collect(line)), '\n') as conversation_text
| redact conversation_text matching /[01]:\d{5}:::/ to ''
| choose trace_id, span_id, conversation_text
```

The `grp` / `idx` sort prefix orders prompt before completion and by index (`collect` does not keep order); `redact` then strips it. Regexing the serialized span keeps in-message newlines and escapes literal, so the text is complete and ordered, just escaped.

**One session:** run the extraction for the app's convention with the ID filter set to the one `traceID` (or to every trace of one `gen_ai.conversation.id`) and narrate the turns in order.

## Issue detection

The issue definitions are in evaluations-and-guardrails.md. Append these lines after the GenAI plus guardrails filter. Write the `{eval}` term once per built-in eval type, and the `custom.{n}` term once per custom slot (0 to 9), always, for every issue count or rate (per app included): never narrow an issue to guardrail triggers, or drop a term, because a field search, a text probe or a sample found no such tags (they miss keys); a custom evaluation on the `conversation` target and the legacy `custom_evaluation.label` count on both sides:

```dataprime
| create prompt_issue from (tags['gen_ai.prompt.evaluations.{eval}.label']:string == 'p1' || tags['gen_ai.prompt.evaluations.custom.{n}.triggered']:string.toLowerCase() == 'true' || ($l.operationName.startsWith('guardrails.prompt') && tags['guardrails.triggered']:string.toLowerCase() == 'true'))
| create response_issue from (tags['gen_ai.response.evaluations.{eval}.label']:string == 'p1' || tags['gen_ai.response.evaluations.custom.{n}.triggered']:string.toLowerCase() == 'true' || ($l.operationName.startsWith('guardrails.response') && tags['guardrails.triggered']:string.toLowerCase() == 'true'))
| groupby $d.traceID aggregate max(if(prompt_issue,1,0)) as p, max(if(response_issue,1,0)) as r
| aggregate count() as traces, sum(p) as prompt_issue_traces, sum(r) as response_issue_traces, count_if(p == 1 || r == 1) as issue_traces
```

- The rates are each `*_traces * 100.0 / traces`. For the span-level issue count, stop before the `groupby` and `aggregate count_if(prompt_issue || response_issue)`.
- **Security only:** keep the Security eval types, add `&& firstNonNull(tags['gen_ai.{target}.evaluations.custom.{n}.category']:string, '').toLowerCase() != 'quality'` to each custom evaluation term, and replace the generic guardrail term with the security guardrails' per-policy tags, because `guardrails.triggered` has no category: `tags['gen_ai.{target}.guardrails.pii.triggered']`, `...guardrails.prompt_injection.triggered`, `...guardrails.sql_read_only.triggered`, `...guardrails.sql_restricted_tables.triggered`, `...guardrails.sql_allowed_tables.triggered`, and `...guardrails.custom.{n}.triggered` with its `category` equal to `security`.
- **Custom slots:** write the custom terms for all slots 0 to 9 on each target (a slot not in use counts 0) and class each flag inside its `count_if` by the `category` tag of the same slot on the same span: a custom evaluation is Quality when it is `quality` and Security otherwise; a custom guardrail is Security only when it is `security` and Quality otherwise. Read a slot's `name` with `any_value` only to label its row.
- **Per evaluator:** one `count_if(<that evaluator's flag on that target>)` per eval type, custom slot (read its `name` and `category`) and guardrail policy, on **both** targets; each column is one evaluator row (evaluations-and-guardrails.md), and a class total is the sum of its columns. Write each as its own `count_if` column in one `aggregate`. Count every candidate instead of discovering keys: each built-in eval type, each per-policy guardrail key (`gen_ai.{target}.guardrails.{policy}.triggered` for every eval type name) and custom evaluation and guardrail slots 0 to 9, on both targets (for a one-class question, that class's types and every custom slot), then drop the evaluators that counted 0. Never build the key list from a sample span, `any_value` or a field search: they show only some keys. Attribute every guardrail trigger to its policy tag on its own target.
- **Per user** (risky users): after the GenAI filter, create the `user` expression, `| filter user != null`, then per user sum one `count_if` per built-in Security eval type and target, and keep users above zero.

## Time to response

One row per trace first, then the average or percentile over the traces (definition in data-model.md):

```dataprime
source spans
| create isAgent from tags['gen_ai.operation.name']:string == 'invoke_agent' && !(['cursor-agent','codex_cli_rs','codex_exec','codex-app-server','github-copilot','copilot-chat','gemini-cli','qwen-code','claude-code','claude-code-desktop','claude-code-daemon','claude-platform','openclaw','clawdbot','openclaw-gateway','opencode','goose','hermes-agent','mistral-vibe','augment-cosmos'].arrayContains($l.serviceName))
| create isAi from !isAgent && $l.applicationName == '<APP>' && $l.subsystemName == '<SUB>' && ((tags['gen_ai.system']:string != null || tags['gen_ai.provider.name']:string != null || tags['gen_ai.operation.name']:string != null || tags['otel.library.name']:string == 'cx_guardrails.client') && !(['cursor-agent','codex_cli_rs','codex_exec','codex-app-server','github-copilot','copilot-chat','gemini-cli','qwen-code','claude-code','claude-code-desktop','claude-code-daemon','claude-platform','openclaw','clawdbot','openclaw-gateway','opencode','goose','hermes-agent','mistral-vibe','augment-cosmos'].arrayContains($l.serviceName)) && !(tags['mcp.method.name']:string != null && tags['span.kind']:string == 'server'))
| filter isAi || isAgent
| groupby $d.traceID aggregate
    min(if(isAi, $m.timestamp, null)) as started,
    max(if(isAgent, $d.duration, null)) as agentDuration,
    min(if(isAi, $d.startTime, null)) as firstStart,
    max(if(isAi, $d.endTime, null)) as lastEnd
| filter firstStart != null
| create ttr from if(agentDuration != null, agentDuration, lastEnd - firstStart)
| aggregate count() as traces, avg(ttr) as avg_us, percentile(0.95, ttr) as p95_us
```

- **The app filter stays inside `isAi`**, never on a line of its own: the `invoke_agent` span is often written by the calling service under another app, and an app filter would drop it. For an org-wide figure remove the two app conditions.
- **Per app:** add `collect(if(isAi, $l.applicationName.concat('|', $l.subsystemName), null), distinct = true) as apps` to the per-trace aggregate, then `| explode apps into app original preserve | filter app != null | groupby app aggregate avg(ttr) as avg_us`. A trace that spans several apps counts once for each.
- **Over time:** `| groupby roundTime(started, <interval>ms) as Time aggregate ... | orderby Time`.
- A trace with no agent span that stays open for hours counts its idle time and lifts the average. When the average is far above the median, give the median too.

## Tool names and tool calls

The definitions (tool execution, requested tool calls, tool calls per trace, tool usage share) are in data-model.md. Executions are `execute_tool` spans and carry the tool in `gen_ai.tool.name`; group them by it for executions, errors, latency and the size of `gen_ai.tool.call.arguments` and `.result`. Size is in characters, `length(firstNonNull(<tag>, ''))`, never `byteLength`; tokens estimated at 4 characters per token are `round(characters / 4)`, per execution `round((arguments + result characters) / executions / 4)`. Requested tool calls live inside the LLM call's output messages, one `tool_call` part per call, so parse the parts. After the GenAI filter:

```dataprime
| create requested_tools from firstNonNull(tags['gen_ai.completion.0.finish_reason']:string, tags['gen_ai.response.finish_reasons']:string, '').contains('tool') && firstNonNull(tags['gen_ai.operation.name']:string, 'chat') != 'invoke_agent'
| extract concat('{"m":', if(requested_tools, firstNonNull(tags['gen_ai.output.messages']:string, 'null'), 'null'), '}') into parsed using jsonobject()
| explode parsed.m into msg original preserve
| explode msg.parts into part original preserve
```

Each requested tool call is now one row with `part.type == 'tool_call'` and its name in `part.name`; every other span stays one row. Keep `original preserve` on both `explode` lines: without it the span's own fields (`$d.traceID`, tags) are dropped. In the indexed convention the names are `gen_ai.completion.0.tool_calls.<i>.function.name` (`i` = 0, 1, ...; list the indexes you need with `[tags['...0.function.name']:string, tags['...1.function.name']:string, ...]` and `explode` the array). Then:

- **Requested calls per tool:** `| filter part.type == 'tool_call' | groupby part.name:string as tool aggregate count() as requested, distinct_count($d.traceID) as interactions`.
- **Tool calls per trace:** `| groupby $d.traceID aggregate count_if(tags['gen_ai.operation.name']:string == 'execute_tool') as executed, count_if(part.type == 'tool_call') as requested | create tool_calls from if(executed > requested, executed, requested)`, then `groupby tool_calls aggregate count()` for the distribution or `avg(tool_calls)` for calls per interaction.
- **Tool calls per LLM call:** keep the LLM calls (data-model.md), then `groupby $d.spanID aggregate count_if(part.type == 'tool_call') as tool_calls`.

## Agent chain

Reconstruct one agent run in order, with the agent, workflow and tool chain and the messages. Read the whole trace (a whole-trace read, data-model.md: no GenAI or app filter) in time order:

```dataprime
source spans
| filter $d.traceID == '<TRACE_ID>'
| choose $m.timestamp as ts, $d.spanID as span_id, $d.parentId as parent_id, tags['gen_ai.operation.name']:string as step,
         tags['gen_ai.agent.name']:string as agent, tags['gen_ai.workflow.name']:string as workflow,
         tags['gen_ai.tool.name']:string as tool, tags['gen_ai.tool.call.arguments']:string as tool_args,
         tags['gen_ai.tool.call.result']:string as tool_result, tags['gen_ai.request.model']:string as model,
         tags['gen_ai.input.messages']:string as input_messages, tags['gen_ai.output.messages']:string as output_messages
| orderby ts asc | limit 200
```

**Agent steps.** An agent is an `invoke_agent` span, named by `gen_ai.agent.name`, else its operation name. Its first step runs from its start until it first starts a sub-agent. Each time control returns to it (after the sub-agents started from one of its LLM calls end) and it then does its own work (an LLM call or a tool call) before its next delegation or its end, that is a new step of the same agent, so one agent can appear several times in order. Sub-agents started from the same LLM call ran in parallel, and those started from different calls ran in sequence. For each step, count only the agent's own spans that start in that step's window, stopping at nested `invoke_agent` spans: AI calls (every own AI span: LLM calls and `execute_tool` spans both count), `execute_tool` spans as tool calls, errors (the agent span's own plus its own spans'), and cost summed over its own LLM-call and tool spans. The model is the agent's own, else its first LLM call's. The duration is the agent span's duration on every step. `execute_tool` rows show the tool, its arguments and result; `parent_id` shows which span called which (the parent can be a non-GenAI span outside this result); read the messages for the model's reasoning. For "how often, which tools" across many traces, use the tool name recipe above.
