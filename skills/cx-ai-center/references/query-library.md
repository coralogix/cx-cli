# AI Center query library

Runnable DataPrime over `source spans`: the capped sample for reading conversations, reading and extracting conversations in both conventions, listing one row per trace, and Q1 to Q15, the queries AI Center uses to compute its metrics. Fields are explained in data-model.md, evaluation tags in evaluations-and-guardrails.md, and how to use the results in playbooks.md.

## How to use these queries

- **Compose your own minimal, scoped query for exactly what is asked.** When a question matches a query here, adapt it; when it does not, build your own guided by the closest ones.
- **Keep the GenAI filter** (data-model.md) and set the time range. Inject the user's parameters: time window, app, model, user.
- **Scope to one app** with `| filter $l.applicationName == '<APP>' && $l.subsystemName == '<SUB>'` (the exact pair from the application list). Drop that line for org-wide questions, or group by `$l.applicationName, $l.subsystemName` to compare apps.
- Placeholders: `<APP>` / `<SUB>` the app pair, `<interval>` the bucket size in milliseconds (for example `3600000`), `{eval}` an enabled eval type (for example `restricted_topics`), `<TRACE_ID>` one trace ID, `'<TRACE_ID_1>','<TRACE_ID_2>'` the IDs from a step-1 sample.
- **Batched queries** (Q1, Q5, Q13) compute many metrics at once. For a single-metric question, keep only that aggregation and the `create` lines it needs, and report only that value.
- Aggregations (counts, cost, error and issue rates, score distributions) return **all matching data** in the time window. Never sample them.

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
| filter (tags['gen_ai.system']:string != null || tags['gen_ai.provider.name']:string != null || tags['gen_ai.operation.name']:string != null) && !(['cursor-agent','codex_cli_rs','codex-app-server','github-copilot','gemini-cli'].arrayContains($l.serviceName))
| filter tags['gen_ai.input.messages'] != null || tags['gen_ai.output.messages'] != null || tags['gen_ai.prompt.0.role'] != null
| distinct $d.traceID
| limit 100
```

Step 2: paste the returned IDs into an `arrayContains` filter and run the heavy query over only those traces. Step 2 inherits the scope through the IDs. For example, the size of each sampled trace:

```dataprime
source spans
| filter ['<TRACE_ID_1>','<TRACE_ID_2>'].arrayContains($d.traceID)
| groupby $d.traceID as trace_id aggregate count() as spans, sum($m.duration) as total_duration
```

The extraction queries below are the usual step 2. **Span-level reads** (per span, no per-interaction grouping) skip the ID round-trip: add `| limit <N>` (at most 150) right after the GenAI filter and run the heavy query over that capped set.

## Reading conversations

### List interactions with their messages

A template: keep, drop or add lines as the question needs (drop the app filter for an org-wide question). `ts_ms`, `trace_id`, `span_id`, `application` and `subsystem` identify each interaction for citing or linking it.

```dataprime
source spans
| filter $l.applicationName == '<APP>' && $l.subsystemName == '<SUB>'
| filter (tags['gen_ai.system']:string != null || tags['gen_ai.provider.name']:string != null || tags['gen_ai.operation.name']:string != null) && !(['cursor-agent','codex_cli_rs','codex-app-server','github-copilot','gemini-cli'].arrayContains($l.serviceName))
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
| filter (tags['gen_ai.system']:string != null || tags['gen_ai.provider.name']:string != null || tags['gen_ai.operation.name']:string != null) && !(['cursor-agent','codex_cli_rs','codex-app-server','github-copilot','gemini-cli'].arrayContains($l.serviceName))
| choose toUnixTime($m.timestamp, 'milli') as ts_ms, $d.traceID as trace_id, $d.spanID as span_id,
         $l.applicationName as application, $l.subsystemName as subsystem,
         tags['gen_ai.request.model']:string as model
| dedupeby trace_id keep 1 orderby ts_ms desc
| orderby ts_ms desc
| limit 5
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

## Q1 to Q15

**Q1 - Summary metrics** (AI spans, time to response, token usage, estimated cost, errors, guardrail actions, unique users, models used; org-wide without the app filter). Batched. Uses the GenAI plus guardrails filter:

```dataprime
source spans
| filter $l.applicationName == '<APP>' && $l.subsystemName == '<SUB>'
| filter ((tags['gen_ai.system']:string != null || tags['gen_ai.provider.name']:string != null || tags['gen_ai.operation.name']:string != null) && !(['cursor-agent','codex_cli_rs','codex-app-server','github-copilot','gemini-cli'].arrayContains($l.serviceName))) || tags['otel.library.name']:string == 'cx_guardrails.client'
| create cost from firstNonNull(tags['gen_ai.prompt_price']:number,0) + firstNonNull(tags['gen_ai.response_price']:number,0) + firstNonNull(tags['gen_ai.read_cache_price']:number,0) + firstNonNull(tags['gen_ai.write_cache_price']:number,0)
| create tokens from firstNonNull(tags['gen_ai.usage.input_tokens']:number,0) + firstNonNull(tags['gen_ai.usage.output_tokens']:number,0)
| create user from firstNonNull(tags['gen_ai.request.user'], tags['enduser.id'], tags['user.id'], tags['traceloop.association.properties.user_id'], tags['langsmith.metadata.user_id'])
| aggregate count() as ai_spans, avg(duration) as ttr_avg, sum(tokens) as token_usage,
            sum(cost) as estimated_cost, count_if(tags['otel.status_code']:string == 'ERROR') as errors,
            count_if(tags['guardrails.triggered']:string.toLowerCase() == 'true') as guardrail_actions,
            distinct_count(user) as unique_users,
            collect(firstNonNull(tags['gen_ai.response.model']:string, tags['gen_ai.request.model']:string, ''), distinct=true) as models_used
```

Counts are span-level, as AI Center counts them; `distinct_count($d.traceID)` is AI Center's interaction count (if the app has its own interaction ID, see data-model.md). One metric only: for time to response, `| aggregate avg(duration) as ttr_avg`, or a percentile such as `percentile(0.95, duration)` (common: 0.5, 0.75, 0.9, 0.95, 0.99). Guardrail actions as a percentage = `guardrail_actions / ai_spans * 100`. Issue rate is Q9.

**Q2 - Latency over time** (avg, p75, p90, p95, p99 per bucket):

```dataprime
source spans
| filter $l.applicationName == '<APP>' && $l.subsystemName == '<SUB>'
| filter (tags['gen_ai.system']:string != null || tags['gen_ai.provider.name']:string != null || tags['gen_ai.operation.name']:string != null) && !(['cursor-agent','codex_cli_rs','codex-app-server','github-copilot','gemini-cli'].arrayContains($l.serviceName))
| groupby roundTime($m.timestamp, <interval>ms) as Time
  aggregate avg(duration) as avg, percentile(0.75, duration) as p75, percentile(0.90, duration) as p90, percentile(0.95, duration) as p95, percentile(0.99, duration) as p99
| orderby Time
```

For one overall value, drop the `groupby` line (aggregate directly) and the `orderby`.

**Q3 - Latency by model:** as Q2 but `groupby firstNonNull(tags['gen_ai.response.model']:string, tags['gen_ai.request.model']:string, 'unknown') as model` (no time bucket), `orderby avg desc`.

**Q4 - Slowest applications or spans:** as Q2 but `groupby $l.applicationName, $l.subsystemName` (apps) or `$l.operationName` (spans), `aggregate avg(duration) as avg | orderby avg desc | limit 5`.

**Q5 - Cost and tokens over time** (also total cost, total tokens and cache hit rate):

```dataprime
source spans
| filter $l.applicationName == '<APP>' && $l.subsystemName == '<SUB>'
| filter (tags['gen_ai.system']:string != null || tags['gen_ai.provider.name']:string != null || tags['gen_ai.operation.name']:string != null) && !(['cursor-agent','codex_cli_rs','codex-app-server','github-copilot','gemini-cli'].arrayContains($l.serviceName))
| create input_tokens from firstNonNull(tags['gen_ai.usage.input_tokens']:number,0)
| create output_tokens from firstNonNull(tags['gen_ai.usage.output_tokens']:number,0)
| create cache_read from firstNonNull(tags['gen_ai.usage.cache_read.input_tokens']:number, tags['gen_ai.usage.cache_read_input_tokens']:number, tags['gen_ai.usage.cached_tokens']:number, 0)
| create cache_creation from firstNonNull(tags['gen_ai.usage.cache_creation.input_tokens']:number, tags['gen_ai.usage.cache_creation_input_tokens']:number, 0)
| create cost from firstNonNull(tags['gen_ai.prompt_price']:number,0) + firstNonNull(tags['gen_ai.response_price']:number,0) + firstNonNull(tags['gen_ai.read_cache_price']:number,0) + firstNonNull(tags['gen_ai.write_cache_price']:number,0)
| groupby roundTime($m.timestamp, <interval>ms) as Time
  aggregate sum(cost) as cost, sum(input_tokens) as inputTokens, sum(output_tokens) as outputTokens, sum(cache_read) as cacheReadTokens, sum(cache_creation) as cacheCreationTokens
| orderby Time
```

Cache hit rate = `sum(cacheReadTokens) / sum(inputTokens)` (OpenAI-style accounting; see data-model.md). For total cost and total tokens, drop the `groupby` line (aggregate directly) and the `orderby`.

**Q6 - Cost by model:** as Q5 without the time bucket, `groupby firstNonNull(tags['gen_ai.response.model']:string, tags['gen_ai.request.model']:string, 'unknown') as model`, then `orderby cost desc`.

**Q7 - Most expensive applications or users:** as Q5 without the time bucket, `groupby $l.applicationName, $l.subsystemName` (apps) or the `user` expression from data-model.md (users), `aggregate sum(cost) as cost, sum(input_tokens + output_tokens) as tokens | orderby cost desc | limit 5`.

**Q8 - Errors over time, errored vs total spans** (error rate = errors / total, span-level):

```dataprime
source spans
| filter $l.applicationName == '<APP>' && $l.subsystemName == '<SUB>'
| filter (tags['gen_ai.system']:string != null || tags['gen_ai.provider.name']:string != null || tags['gen_ai.operation.name']:string != null) && !(['cursor-agent','codex_cli_rs','codex-app-server','github-copilot','gemini-cli'].arrayContains($l.serviceName))
| groupby roundTime($m.timestamp, <interval>ms) as Time
  aggregate count() as total, count_if(tags['otel.status_code']:string == 'ERROR') as errors
| orderby Time
```

For one overall count, drop the `groupby` line and the `orderby`. **Top errored apps or spans:** no app filter, `groupby $l.applicationName, $l.subsystemName` (or `$l.operationName`), `aggregate count_if(tags['otel.status_code']:string == 'ERROR') as errors | orderby errors desc | limit 5`.

**Q9 - Issue rate, prompt and response** (trace-level; with only security eval types, the security issue rate). An issue is defined in evaluations-and-guardrails.md. Repeat the `{eval}` term once per enabled built-in eval type, and the `custom.{n}` term for each configured custom index 0 to 9:

```dataprime
source spans
| filter $l.applicationName == '<APP>' && $l.subsystemName == '<SUB>'
| filter ((tags['gen_ai.system']:string != null || tags['gen_ai.provider.name']:string != null || tags['gen_ai.operation.name']:string != null) && !(['cursor-agent','codex_cli_rs','codex-app-server','github-copilot','gemini-cli'].arrayContains($l.serviceName))) || tags['otel.library.name']:string == 'cx_guardrails.client'
| create prompt_issue from (tags['gen_ai.prompt.evaluations.{eval}.label']:string == 'p1' || tags['gen_ai.prompt.evaluations.custom.0.triggered']:string.toLowerCase() == 'true' || ($l.operationName.startsWith('guardrails.prompt') && tags['guardrails.triggered']:string.toLowerCase() == 'true'))
| create response_issue from (tags['gen_ai.response.evaluations.{eval}.label']:string == 'p1' || tags['gen_ai.response.evaluations.custom.0.triggered']:string.toLowerCase() == 'true' || ($l.operationName.startsWith('guardrails.response') && tags['guardrails.triggered']:string.toLowerCase() == 'true'))
| groupby $d.traceID aggregate max(if(prompt_issue,1,0)) as p, max(if(response_issue,1,0)) as r
| aggregate count() as traces, sum(p) as prompt_issue_traces, sum(r) as response_issue_traces
| create prompt_issue_rate from prompt_issue_traces*100.0/traces
| create response_issue_rate from response_issue_traces*100.0/traces
```

Total issue rate: a trace with either `p` or `r`. Issue count (span-level): `count_if(prompt_issue || response_issue)`. Issue distribution and top applications with issues: the same detection grouped by eval category or by `$l.applicationName, $l.subsystemName`.

**Q10 - Tool calls** (tool distribution, calls per interaction, share of interactions that used a tool):

```dataprime
source spans
| filter $l.applicationName == '<APP>' && $l.subsystemName == '<SUB>'
| filter (tags['gen_ai.system']:string != null || tags['gen_ai.provider.name']:string != null || tags['gen_ai.operation.name']:string != null) && !(['cursor-agent','codex_cli_rs','codex-app-server','github-copilot','gemini-cli'].arrayContains($l.serviceName))
| create is_tool from (tags['gen_ai.operation.name']:string == 'execute_tool' || tags['gen_ai.response.finish_reasons']:string ~ 'tool_')
| filter is_tool
| extract tags['gen_ai.output.messages']:string into msg_tool using regexp(e=/"type"\s*:\s*"tool_call".*?"name"\s*:\s*"(?<name>[^"]+)"/)
| create tool from firstNonNull(tags['gen_ai.tool.name']:string, msg_tool.name, tags['gen_ai.completion.0.tool_calls.0.function.name']:string, 'unknown')
| groupby tool aggregate count() as uses | orderby uses desc
```

`is_tool` flags a turn that **used** a tool: an `execute_tool` span, or a response that finished with a tool call. The name comes from `gen_ai.tool.name` (on `execute_tool` spans); for response spans that only end with a `tool_call`, it is pulled from the `tool_call` part of `gen_ai.output.messages`, as AI Center does, or from `gen_ai.completion.0.tool_calls.0.function.name` in the indexed convention. Only truly nameless ones fall back to `'unknown'`; if `unknown` still dominates, scope to `tags['gen_ai.operation.name']:string == 'execute_tool'`, whose spans always carry the name. Calls per interaction: `groupby $d.traceID aggregate count_if(is_tool) as n | groupby n aggregate count() as cnt`. Tool usage share: `aggregate distinct_count($d.traceID) as total, distinct_count_if(is_tool, $d.traceID) as with_tools`.

**Q11 - Read interactions:** the capped step-1 sample, then the extraction query for the app's convention (above). Add tokens, cost, user or duration columns when the question needs them.

**Q12 - Session walkthrough:** the extraction query for the app's convention, with the ID filter set to the one `traceID` (or to every trace of one `gen_ai.conversation.id`); narrate the turns in order. For an agent run, use Q14.

**Q13 - Who is using: interactions, sessions and cost per user** (most active, highest spend, riskiest). Batched:

```dataprime
source spans
| filter $l.applicationName == '<APP>' && $l.subsystemName == '<SUB>'
| filter (tags['gen_ai.system']:string != null || tags['gen_ai.provider.name']:string != null || tags['gen_ai.operation.name']:string != null) && !(['cursor-agent','codex_cli_rs','codex-app-server','github-copilot','gemini-cli'].arrayContains($l.serviceName))
| create user from firstNonNull(tags['gen_ai.request.user'], tags['enduser.id'], tags['user.id'], tags['traceloop.association.properties.user_id'], tags['langsmith.metadata.user_id'])
| filter user != null
| groupby user aggregate count() as interactions, distinct_count(tags['gen_ai.conversation.id']) as sessions,
            sum(firstNonNull(tags['gen_ai.prompt_price']:number,0)+firstNonNull(tags['gen_ai.response_price']:number,0)+firstNonNull(tags['gen_ai.read_cache_price']:number,0)+firstNonNull(tags['gen_ai.write_cache_price']:number,0)) as cost
| orderby interactions desc | limit 5
```

Most active = order by `interactions`; highest spend = order by `cost`; riskiest = add `count_if(<security eval label == 'p1'>) as security_issues` and order by that. `interactions` here counts GenAI spans; for an interaction count by the app's own ID, see data-model.md.

**Q14 - Agentic workflow walkthrough:** reconstruct one agent run, ordered, with the agent, workflow and tool chain and the messages:

```dataprime
source spans
| filter $d.traceID == '<TRACE_ID>'
| filter (tags['gen_ai.system']:string != null || tags['gen_ai.provider.name']:string != null || tags['gen_ai.operation.name']:string != null) && !(['cursor-agent','codex_cli_rs','codex-app-server','github-copilot','gemini-cli'].arrayContains($l.serviceName))
| choose $m.timestamp as ts, tags['gen_ai.operation.name']:string as step,
         tags['gen_ai.agent.name']:string as agent, tags['gen_ai.workflow.name']:string as workflow,
         tags['gen_ai.tool.name']:string as tool, tags['gen_ai.tool.call.arguments']:string as tool_args,
         tags['gen_ai.tool.call.result']:string as tool_result, tags['gen_ai.request.model']:string as model,
         tags['gen_ai.input.messages']:string as input_messages, tags['gen_ai.output.messages']:string as output_messages
| orderby ts asc | limit 200
```

Each `invoke_agent` / `invoke_workflow` row is a step; `execute_tool` rows show the tool, its arguments and result; read the messages for the model's reasoning. For "how often, which tools" across many traces, use Q10.

**Q15 - Evaluation score distribution** (the `score` is a 0 to 1 float, separate from the `p1` label):

```dataprime
source spans
| filter $l.applicationName == '<APP>' && $l.subsystemName == '<SUB>'
| filter tags['gen_ai.response.evaluations.{eval}.score']:number != null
| create bucket from round(tags['gen_ai.response.evaluations.{eval}.score']:number, 1)
| groupby bucket aggregate count() as n | orderby bucket
```

For a trend: `groupby roundTime($m.timestamp, <interval>ms) as Time aggregate avg(tags['gen_ai.response.evaluations.{eval}.score']:number) as avg_score`. Swap `response` for `prompt` for the other target.
