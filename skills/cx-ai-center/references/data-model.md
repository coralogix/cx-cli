# AI Center data model

The building blocks of every AI Center query: the units and how they are counted, the filters, the attributes with their meaning and type, the metric definitions, and the exact expressions to copy. Evaluation and guardrail tags and what an issue is are in evaluations-and-guardrails.md; how to put a query together and the recipes for the hard parts are in query-library.md.

## Spans, interactions and how counts are made

- An **AI span** is one AI operation: an LLM call, embeddings, a retrieval, agent, tool or workflow step, or a guardrails SDK invocation.
- An **interaction** is the set of spans under one `traceID`: one exchange (user input, then tool calls, guardrails and evaluations, then the response) plus the surrounding spans. "Interactions" are trace-level, "AI spans" are span-level. This is the trace-level definition; an app may also record its own interaction ID (below).
- **Counts are span-level.** The AI span, error and guardrail-action counts and the tool counts use `count()` / `count_if()` over spans, so a trace with several AI spans contributes several, by design. The trace-level rates are the **issue rate** (evaluations-and-guardrails.md) and the **tool usage share** (Metric definitions).
- `distinct_count($d.traceID)` over the AI spans (GenAI plus guardrails filter) is the trace-level interaction count. Report it labelled as such. Never count traces over all of an app's spans: the same application and subsystem also emit HTTP, database and other non-AI spans in traces with no AI span. For very high-cardinality counts, `approx_count_distinct($d.traceID)` avoids memory blowups when an exact number is not needed.
- An **AI application** is a GenAI (`$l.applicationName`, `$l.subsystemName`) **pair**: the apps in the AI Center application list and the GenAI filter, not every `applicationName` in spans. When unsure which apps are AI apps, take them from the application list and restrict to those. A per-app breakdown over a window has one row per pair with AI spans in that window (grouped from the filtered spans, zero-issue apps included; two subsystems of one application are two rows, never merged, also in the answer's ranking, ties and headline), never one row per entry of the application list; use the list to resolve names and for configuration.

### Count interactions, conversations or sessions by the app's own ID

An interaction is not always a trace. Many apps record their own interaction, conversation or session ID on the GenAI spans (for example `<vendor>.interaction_id`, `gen_ai.conversation.id`, `session_id`), and one such entity can span several traces or share one.

Before any `distinct_count` or `groupby` of these entities, even when `distinct_count($d.traceID)` looks sufficient and even after the app is resolved:

1. Search the span fields once per entity name, as separate searches ("interaction id", then "conversation id"), not one combined search.
2. If no returned field is named after the entity the user asked about, sample a few of that app's GenAI spans (`limit 20`) and read their tag keys. Vendor-prefixed IDs (for example `<vendor>.interaction_id`) often rank low in field search.
3. When you find one, count by it **and** give the trace count, labelled as the trace-level interaction count, so the answer says which number is which.
4. Count by `$d.traceID` alone only when nothing fits, and say so.

**Multi-day usage or volume counts** ("how many ... in the last N days"): after the ID step, look once for a ready-made counter metric. Answer from it with PromQL only if it counts the exact unit the user asked about (for example the app's interaction ID), not spans, traces, requests or calls; otherwise count from spans.

## The GenAI filter (mandatory)

Query `source spans` and apply the GenAI filter. It selects spans that name their GenAI provider (`gen_ai.system`, or `gen_ai.provider.name` in newer conventions) or their GenAI operation (`gen_ai.operation.name`, for example a framework's tool or agent span without a provider), and excludes two kinds of spans that are not AI applications: MCP server spans (`mcp.method.name` with `span.kind` `server`; MCP servers are their own entity, below) and coding-agent services. The client side of an MCP call is the app's own call, so it stays:

```dataprime
| filter (tags['gen_ai.system']:string != null || tags['gen_ai.provider.name']:string != null || tags['gen_ai.operation.name']:string != null) && !(['cursor-agent','codex_cli_rs','codex_exec','codex-app-server','github-copilot','copilot-chat','gemini-cli','qwen-code','claude-code','claude-code-desktop','claude-code-daemon','claude-platform','openclaw','clawdbot','openclaw-gateway','opencode','goose','hermes-agent','mistral-vibe','augment-cosmos'].arrayContains($l.serviceName)) && !(tags['mcp.method.name']:string != null && tags['span.kind']:string == 'server')
```

Two span sets are used:

- **AI spans** = GenAI spans plus guardrail spans (one Guardrails SDK invocation each), the GenAI **plus guardrails** filter below. This is the default span set, used by the activity metrics.
- **LLM spans** = GenAI spans only, the GenAI filter above. The span total next to security evaluation issues counts LLM spans.

The GenAI plus guardrails filter:

```dataprime
| filter (tags['gen_ai.system']:string != null || tags['gen_ai.provider.name']:string != null || tags['gen_ai.operation.name']:string != null || tags['otel.library.name']:string == 'cx_guardrails.client') && !(['cursor-agent','codex_cli_rs','codex_exec','codex-app-server','github-copilot','copilot-chat','gemini-cli','qwen-code','claude-code','claude-code-desktop','claude-code-daemon','claude-platform','openclaw','clawdbot','openclaw-gateway','opencode','goose','hermes-agent','mistral-vibe','augment-cosmos'].arrayContains($l.serviceName)) && !(tags['mcp.method.name']:string != null && tags['span.kind']:string == 'server')
```

**Why it is mandatory on every query.** AI Center is only about GenAI applications. `source spans` also holds ordinary APM spans (lambdas, databases, HTTP services). Without the GenAI filter you compute GenAI metrics over non-AI traffic and return wrong answers, for example a non-AI service topping "highest error rate", or inflated counts and cost. This includes org-wide "which app ...?" questions. The exceptions are a **whole-trace read**, every span of one trace by its `traceID` (root cause in playbooks.md, agent chain in query-library.md), because the cause or a step often sits in a non-GenAI span or another app, and **MCP server** questions, which use their own filter (MCP servers, below).

### Which filter for which metric

- **GenAI plus guardrails filter (AI spans):** the AI span count, errors and the error rate, guardrail actions, issues and the issue rate; time to response uses it inside its per-trace query (query-library.md). Numerator and denominator always cover the same AI spans.
- **GenAI filter (LLM spans):** security evaluation issues and the span total next to them (per day or per user), cost, tokens, models (any breakdown by model, latency by model included), tool calls, sessions and reading conversations. Guardrail spans carry no model, token, cost or tool fields, so these numbers do not change; the smaller filter scans less.
- **Unique users:** either filter. Guardrail spans may carry the user, but their trace also holds the GenAI spans with it.

## MCP servers

Every question about the team's MCP servers (calls, end users, clients, tools, request methods, failures, latency) reads only these spans. An **MCP server call** is a span the MCP server records for one request it served: `tags['mcp.method.name']:string != null && tags['span.kind']:string == 'server'`. These spans are their own entity: do not apply the GenAI filter to them, and do not count client-side spans, metrics or coding-agent logs of MCP use instead. MCP servers called from a coding agent (Kiro's client-side MCP metrics, Cursor MCP use, Claude connectors) are that agent's usage figures: answer those with the Code Agents skill (`ai-center-coding-agents`), never from these spans. They are not an AI app's tool data: an app's tools are its `execute_tool` spans (Tool execution), even when the same app also serves MCP calls that carry `gen_ai.tool.name`.

A **conversation** of an MCP server that sets `mcp.conversation.source` is one `gen_ai.conversation.id` with at least one `tools/call` span whose `mcp.conversation.source` is `echoed` or `client`. An ID with only `generated` spans is not counted: a client that never sends the ID back gets a new one on each call. Say that conversations of our own ID with a single call are left out.

| Attribute | Type | Meaning |
| --- | --- | --- |
| `mcp.method.name` | string | JSON-RPC method (`tools/call`, `tools/list`, `initialize`, `resources/read`, ...). "Calls" counts every method; tool calls are `tools/call` only |
| `$l.serviceName` | string | The MCP server |
| `gen_ai.tool.name` | string | The tool, set on `tools/call` spans and on some other methods' spans |
| `mcp.client.name` | string | The calling client (IDE, agent or SDK) |
| `mcp.conversation.source` | string | `generated`: the server made the `gen_ai.conversation.id` on this call; `echoed`: the agent sent it back; `client`: the MCP client sent its own conversation ID in `_meta` |
| `enduser.id` | string | The calling user; distinct users = `distinct_count` of it |
| `client.address` | string | The client's address. When the span has none, the address is none: never take it from logs, headers or other spans |
| `error.type`, `otel.status_code`, `rpc.response.status_code` (older `rpc.status_code`) | string | Failure markers (below) |

- **Failed call** = `error.type` is set, or `otel.status_code == 'ERROR'`, or the JSON-RPC response code (`firstNonNull(rpc.response.status_code, rpc.status_code)`) is `-32602` (invalid params).
- **Latency** = `$m.duration` (microseconds) of the server span: average or `percentile(<fraction>, $m.duration)`.
- Per server, for example:

  ```dataprime
  source spans
  | filter tags['mcp.method.name']:string != null && tags['span.kind']:string == 'server'
  | groupby $l.serviceName as server aggregate count() as calls, distinct_count(tags['enduser.id']:string) as users, percentile(0.95, $m.duration) / 1000 as p95_ms
  ```

- Group by `$l.serviceName` (camel case) for servers, by server and `gen_ai.tool.name` for tools (the same tool name on two servers is two tools: every tool row, ranking and total in the answer stays per (server, tool), never summed across servers), by `mcp.method.name`, `mcp.client.name` or `enduser.id` for methods, clients and users, keeping only the spans that carry the grouping attribute (`filter <attribute> != null`), except a count of a server's tools (below). An empty value (`''`) is set: it is a client, method or user row of its own and counts; never trim it away.
- **How many tools a server has** = the number of `gen_ai.tool.name` groups of its `tools/call` spans, with no `!= null` filter: the spans with no tool name form one more group (the nameless tool) that counts. `distinct_count` skips it, so count the group rows: `| groupby $l.serviceName as server, tags['gen_ai.tool.name']:string as tool aggregate count() as calls | groupby server aggregate count() as tools`.
- **Tools a user or client used** in a per-user or per-client table = `distinct_count(gen_ai.tool.name)` over all of that entity's MCP server spans, every method included, not only `tools/call`.

## Value types and casts

**Every span tag is stored as a string**, including prices, token counts, scores and flags. Pick the cast by the type the attribute table gives:

- **number** (prices, tokens, scores, thresholds): read as `tags['<key>']:number` in arithmetic, `firstNonNull(..., 0)`, comparisons (`> 0.7`), `round`, `avg` and `percentile`.
- **string** (names, IDs, enums): read as `tags['<key>']:string` to compare (`==`, `~`, `startsWith`), lower-case or group.
- **flag** (a string `true` / `false`): compare case-insensitively, `tags['<key>']:string.toLowerCase() == 'true'`. The casing differs by writer: `guardrails.triggered` is written `True` / `False` while the custom `triggered` tags are `true` / `false`, so always lower-case before comparing.
- **JSON text** (messages, tool definitions and arguments, evaluation details): a string holding JSON. Parse it (`jsonobject`, see query-library.md) or match it with a regex; never compare it whole.
- **Presence:** `tags['<key>'] != null`, with no cast, tests that a tag exists and keeps a structured value.
- **Metadata:** `$m.timestamp` is a timestamp; `$m.duration` is a number in **microseconds** (also readable as `duration`).

## Metric definitions

- **Error rate** = errored AI spans / all AI spans, span-level, over the same filter and window. Errored means `otel.status_code == 'ERROR'`, not generic `error=true` or HTTP 5xx across all spans. Guardrail spans error when the guardrail call fails, and the guardrails session span (`$l.operationName == 'cx.guardrails.session'`) is also marked `ERROR` when a triggered guardrail raises its blocking error; group by `$l.operationName` to tell errors apart.
- **Time to response** = how long one interaction (one `traceID`) took, never a single span's duration: the trace's longest `invoke_agent` span when it has one (the top agent run covers its sub-agents), otherwise the time from the start of its first AI span to the end of its last one. Then an average or a percentile over the traces, in microseconds; the query is in query-library.md (Time to response). Convert to ms or seconds only for display. The time by model or by operation is another figure, span latency: `$m.duration` of the spans (`percentile(0.95, $m.duration)`, the fraction first). `gen_ai.response.time_to_first_chunk` (seconds, streaming only) is the time to the first streamed chunk, a part of that duration.
- **Tokens** = input tokens + output tokens (`gen_ai.usage.input_tokens` + `gen_ai.usage.output_tokens`). Cache and reasoning tokens are not added; report them separately when asked. Cache reads and cache writes each have several alias keys; use the expressions below. "Token usage over spans that report both" keeps only spans where both tags are set.
- **Total tokens (all-in)** = per span, the provider-reported `gen_ai.usage.total_tokens` when set; otherwise input + output + cache writes, plus cache reads only when that span's accounting is disjoint (cache reads > input tokens), because otherwise the reads are already inside input. Sum per span, then over the window (`total_tokens` expression below).
- **Cache hit rate** is computed per result row (the whole window, one model, one app, one provider, whatever the question groups by) from that row's sums of input tokens, cache reads, cache writes, output tokens and reported totals. The row's accounting is **disjoint** (Anthropic-style: input, reads and writes are separate) when its cache reads exceed its input tokens, or its reported totals exceed input + output; then rate = reads / (input + reads + writes). Otherwise (OpenAI-style: reads are part of input) rate = reads / input. Decide per row from the row's numbers, never from the provider or model name; never mix formulas inside one row and never average rates across rows. The reported total is the sum of `gen_ai.usage.total_tokens` over the spans that set it (not a computed total). Sum over every span of the row; rows with no span reporting a cache read tag (any alias) have no cache hit rate, so omit them. A row whose spans report the tag with 0 reads has rate 0 and stays: test the tag's presence (`!= null`), never `> 0`. Only when the question itself restricts to spans that report cache tokens, filter to spans carrying a cache read tag before summing.
- **Cost** = the sum of the four Coralogix price tags (expression below), in USD.
- **Model** = the response model, else the requested model (expression below). Report model names exactly as stored: never strip provider prefixes (`us.`, `global.`, `openai/`, a proxy name) or merge dated variants, because each value is a separate model row. Spans with no model: keep them as `unknown` when a total must add up (cost, tokens, cache); drop them (`filter model != 'unknown'`) for per-model error rates, error counts and latency, where an unknown row describes no model: it is then not a row of the answer, not even labelled (say in one sentence how many spans had no model, if useful).
- **Unique users** = distinct values of the end-user expression (below); spans with no user are not counted. A user's activity ("most active users", "LLM calls per user") counts that user's GenAI spans of every operation, the same unit as the AI span count.
- **Session / conversation** = one `gen_ai.conversation.id` where that tag is set; otherwise one value of the app's own conversation or session ID (above). Never merge two ID keys into one expression (`firstNonNull(conversation_id, other_id)`): report each key separately. An app with neither has no sessions; count traces instead and say so. A **turn** of an agent conversation is one `invoke_agent` span.
- **LLM call** = a GenAI span that is not `invoke_agent` or `execute_tool` and either has `gen_ai.operation.name == 'chat'` or carries `gen_ai.output.messages` (current convention) or `gen_ai.completion.0.finish_reason` (indexed convention). A span with no operation name and neither of those tags is not an LLM call, and neither is a `generate_content` or `text_completion` span without those tags: when the condition matches no span, the answer is 0 LLM calls; never widen it. When the question is scoped to LLM calls (LLM calls, traces with LLM calls, LLM cost or tokens per call or per trace), apply this condition before aggregating, so cost and tokens come from LLM-call spans only.
- **Tool execution** = a span in the GenAI filter with `gen_ai.operation.name == 'execute_tool'`; the tool is its `gen_ai.tool.name`. MCP server spans (`mcp.method.name` with `span.kind` `server`) are calls served by an MCP server, not tool executions of an AI app, even when they carry `gen_ai.tool.name` or `execute_tool`: never answer an app's tool question from them. The app's own client spans of MCP calls (`execute_tool` with `mcp.method.name`, not `server`) are its tool executions and count.
- **Requested tool calls** = the `tool_call` parts in the `gen_ai.output.messages` of an LLM call whose finish reason contains `tool` (one LLM call can request several), or, in the indexed convention, the `gen_ai.completion.0.tool_calls.<i>.function.name` entries. Count parts, not spans.
- **Tool calls per trace** = the larger of the trace's tool executions and its requested tool calls, because an app may record either or both. A distribution "per interaction" includes the traces with 0; a statistic of "tool executions per trace" (p95, runaway traces) is over the traces that executed at least one tool.
- **Tool usage share** per tool = interactions (traces) that used the tool / all interactions, over the GenAI filter, where the traces that used a tool are counted on both sides (traces that executed it, traces that requested it) and the larger of the two is taken. **Calls per interaction** = the average of the per-trace tool calls over all interactions.
- Guardrail actions, the guardrail action rate, issues, the issue rate, guarded apps and risky users are defined in evaluations-and-guardrails.md.

## Exact expressions

Copy these as written wherever the value is needed; they cover the alias keys and the casts:

```dataprime
| create cost from firstNonNull(tags['gen_ai.prompt_price']:number,0) + firstNonNull(tags['gen_ai.response_price']:number,0) + firstNonNull(tags['gen_ai.read_cache_price']:number,0) + firstNonNull(tags['gen_ai.write_cache_price']:number,0)
| create input_tokens from firstNonNull(tags['gen_ai.usage.input_tokens']:number,0)
| create output_tokens from firstNonNull(tags['gen_ai.usage.output_tokens']:number,0)
| create cache_read from firstNonNull(tags['gen_ai.usage.cache_read.input_tokens']:number, tags['gen_ai.usage.cache_read_input_tokens']:number, tags['gen_ai.usage.cached_tokens']:number, 0)
| create cache_write from firstNonNull(tags['gen_ai.usage.cache_creation.input_tokens']:number, tags['gen_ai.usage.cache_creation_input_tokens']:number, 0)
| create total_tokens from firstNonNull(tags['gen_ai.usage.total_tokens']:number, input_tokens + output_tokens + cache_write + if(cache_read > input_tokens, cache_read, 0))
| create model from firstNonNull(tags['gen_ai.response.model']:string, tags['gen_ai.request.model']:string, 'unknown')
| create user from firstNonNull(tags['gen_ai.request.user']:string, tags['enduser.id']:string, tags['user.id']:string, tags['traceloop.association.properties.user_id']:string, tags['langsmith.metadata.user_id']:string, tags['litellm.metadata.user_api_key_alias']:string, tags['litellm.metadata.user_api_key_user_id']:string, tags['litellm.metadata.user_api_key_end_user_id']:string)
| create is_error from tags['otel.status_code']:string == 'ERROR'
| create is_guardrail_action from tags['guardrails.triggered']:string.toLowerCase() == 'true'
| create tool_executed from tags['gen_ai.operation.name']:string == 'execute_tool'
| create tool_requested from firstNonNull(tags['gen_ai.completion.0.finish_reason']:string, tags['gen_ai.response.finish_reasons']:string, '').contains('tool') && firstNonNull(tags['gen_ai.operation.name']:string, 'chat') != 'invoke_agent'
```

- Tokens = `input_tokens + output_tokens`; `total_tokens` needs the four token lines before it. `user` is null when no user tag is set: then there is no end user (say none; never substitute a process or resource tag such as `user.email`); add `| filter user != null` for per-user questions. The user keys are tried in this order (an LLM proxy such as LiteLLM records the calling API key's alias or user when the app sets no user).
- Per-model error rates and latency: add `| filter model != 'unknown'` after the `model` line (Model definition).
- `tool_requested` marks an LLM call that asked for tools; count its requested tool calls from the messages (query-library.md, "Tool names and tool calls").
- Use `count_if(is_error)`, `count_if(is_guardrail_action)` and so on for counts, then the rate in a later step (`| create error_rate from errors * 100.0 / ai_spans`).

## Time, duration and prefixes

- Time = `$m.timestamp`; use `roundTime($m.timestamp, <interval>ms)` for a series bucket (for example `3600000ms` for hourly) and `toUnixTime($m.timestamp, 'milli')` for epoch milliseconds.
- Duration = `$m.duration`, in microseconds (`duration` for short).
- Prefixes: `$m.timestamp`, `$m.duration`; `$l.applicationName`, `$l.subsystemName`, `$l.serviceName`, `$l.operationName`; `$d.traceID`, `$d.spanID`. Span tags are read as `tags['<key>']`.

## Scoping

- **The app is the pair.** Resolve the exact (`applicationName`, `subsystemName`) pair from the application list before scoping. A name may live in either field: if a filter returns nothing, try the other field, or search the span fields for the name to find which field holds it and its exact value.
- **The app filter is optional.** Keep `| filter $l.applicationName == '<APP>' && $l.subsystemName == '<SUB>'` to scope to one app, drop it for org-wide questions, or group by `$l.applicationName, $l.subsystemName` to compare apps (for example "which region is most active").
- **Anchor on indexed fields first.** Lead with the indexed labels and metadata (`$l.subsystemName`, `$l.applicationName`, `$m.timestamp`) plus the GenAI filter, so the engine narrows the set before you match or read un-indexed `$d.*` payload fields. A query that filters only on deep `$d.*` paths scans everything in the window.
- **Start with a narrow time window** and widen it deliberately when the question needs more history.
- **Discover an unknown field cheaply.** When you do not know which field holds a value (a company, team or user name, an ID), run one cheap discovery step (a field search scoped to spans, or a `limit 5` sample over a small window) and read the keys, instead of re-running wide scans one candidate field at a time.

## Where the conversation lives: two conventions

Each interaction's GenAI spans carry the conversation plus model, tokens, cost, latency, errors and tool calls. Different SDKs store the conversation in one of two conventions. Pick by which tags exist.

**Current convention:** `gen_ai.input.messages` and `gen_ai.output.messages`. Each is **one tag holding a JSON array** of messages shaped `{role, parts:[{type, content}]}`.

- `input.messages` is the full chat history sent to the model (all prior turns); `output.messages` is the model's response turn(s). A span's `input.messages` accumulates the prior turns, so the fullest span of a conversation holds the whole history.
- Part `type`: `text`, `tool_call` (with `name`, `arguments`, `id`), `tool_call_response`, and others such as `reasoning` (the model's thinking) and `blob` / `file` / `uri` (multimodal input).
- Roles: `user` = the end user's turn (has a `text` part); `assistant` = the model's turn (may carry `tool_call` parts); `tool` = a tool's output fed back to the model (`tool_call_response` parts, under `role:'tool'`, not `role:'user'`); `system` = the system prompt (usually index 0).
- To read what the user asked, take the `text` parts of `role:'user'` messages and skip `tool`, `system` and `assistant` turns.

**Older indexed convention:** **one tag per message**, numbered from 0.

- `gen_ai.prompt.<n>.role` / `gen_ai.prompt.<n>.content` for each input message (`n = 0, 1, 2, ...` in order) and `gen_ai.completion.<n>.role` / `gen_ai.completion.<n>.content` for the output message(s). `gen_ai.prompt.0` is only the **first** message (usually the system prompt); the conversation spans `prompt.0, prompt.1, ...` and `completion.0, ...`.
- An assistant turn that calls tools carries `gen_ai.prompt.<n>.tool_calls.*` (function name, arguments, id) and no `.content`; a tool result comes back as `role:'tool'` with its output in `.content`.

Query `gen_ai.input.messages` or `gen_ai.output.messages` when present, `gen_ai.prompt.0.role` when the app uses the indexed convention. query-library.md has the extraction query for each.

Some SDKs embed model reasoning (`<thinking>...</thinking>`) or serialize a tool call into a text part (for example `ResponseFunctionToolCall(...)`). They sit inside the content, so they can appear in a transcript; treat them as noise when judging the dialogue.

**System prompt.** It lives in the `gen_ai.system_instructions` tag **or** as the `role:'system'` turn: the first `role:'system'` message inside `gen_ai.input.messages` (current), or `gen_ai.prompt.0.content` when `gen_ai.prompt.0.role == 'system'` (indexed). Check both places. Skip it when reading dialogue; read it for system-prompt and agent-drift questions.

**Which turns to read.** For plain dialogue read the `user` and `assistant` turns. The `system` and `tool` turns matter when you debug an agent or sub-agent (the tool calls it made and the task it was given). The raw messages blob carries the system prompt and tool traffic, so do not grep it or hand-select it for content questions; use the extraction queries.

## Span attributes

Span kind is `gen_ai.operation.name`: `chat` (LLM inference; `generate_content` and `text_completion` are inference too but count as LLM calls only under the LLM call rule above), `embeddings`, `retrieval` (RAG), `create_agent`, `invoke_agent` (agentic turn), `invoke_workflow` (multi-agent), `execute_tool`; Guardrails SDK check spans carry `guardrails`. Search the span fields for customer-specific fields beyond these. **A span's other attributes** (all but its GenAI fields) are its `tags` minus every key starting with `gen_ai.prompt`, `gen_ai.completion`, `gen_ai.response`, `gen_ai.request`, `gen_ai.usage`, `gen_ai.openai`, `gen_ai.operation`, `gen_ai.input`, `gen_ai.output`, `gen_ai.system_instructions`, `gen_ai.tool`, `gen_ai.provider`, `gen_ai.system`, `cx.application`, `cx.subsystem` or `cx.event`, and minus the id keys (`traceID`, `spanID`, `spanId`, `parentId`, `parentSpanID`). Keep every other tag, such as `gen_ai.conversation.id`, `gen_ai.agent.*` and library or SDK keys. Labels (`$l`), metadata (`$m`) and process tags are not span attributes.

| Attribute | Type | Meaning |
| --- | --- | --- |
| `gen_ai.operation.name` | string | Span kind (above) |
| `gen_ai.provider.name` (or deprecated `gen_ai.system`) | string | Provider. Prefer `gen_ai.provider.name`; the GenAI filter still matches `gen_ai.system` for legacy data. Guardrails SDK check spans carry `coralogix` |
| `otel.status_code` / `error.type` | string | `ERROR` marks a failed span / low-cardinality error class |
| `otel.library.name` | string | `cx_guardrails.client` marks a guardrail span (GenAI spans are found by the GenAI filter, not by this tag) |
| `gen_ai.agent.{id,name,description,version}` / `gen_ai.workflow.name` | string | Agent / workflow identity |
| `gen_ai.request.model` / `gen_ai.response.model` / `gen_ai.response.id` | string | Requested / actual model; completion id |
| `gen_ai.conversation.id` | string | Conversation, session or thread id |
| `enduser.id` / `user.id` (plus fallbacks `gen_ai.request.user` [non-standard, not in OTel], `traceloop.association.properties.user_id`, `langsmith.metadata.user_id`, `litellm.metadata.user_api_key_{alias,user_id,end_user_id}`) | string | End user; read it with the `user` expression only. When it is null the span has no end user: say none, never fall back to process or resource tags (such as `user.email` on the process) |
| `gen_ai.data_source.id` | string | Grounding source (RAG or vector store) |
| `gen_ai.output.type` | string | `text` / `json` / `image` / `speech` |
| `gen_ai.request.{choice.count,seed,max_tokens,temperature,top_p,top_k,frequency_penalty,presence_penalty}` | number | Request parameters |
| `gen_ai.request.{stream,stop_sequences,encoding_formats}` | string | Request parameters (flag / JSON text) |
| `gen_ai.response.finish_reasons` (indexed convention: `gen_ai.completion.0.finish_reason`) | JSON text / string | Stop reasons, for example `["stop"]`. Read `firstNonNull` of both keys. Contains `length` = truncated (cut off by the token limit); contains `tool` = tool call (values seen: `tool_calls`, `tool-calls`, `tool_use`). A truncation or tool share is over the spans that report a finish reason |
| `gen_ai.response.time_to_first_chunk` | number | Time to first chunk, seconds, streaming only |
| `gen_ai.usage.{input_tokens,output_tokens,reasoning.output_tokens,cache_read.input_tokens,cache_creation.input_tokens}` | number | Token counts; cache keys have aliases (Exact expressions) |
| `gen_ai.usage.total_tokens` | number | Provider-reported total for the span, when the SDK sets it (Total tokens) |
| `gen_ai.embeddings.dimension.count` | number | Embedding dimensions |
| `server.address` / `server.port` | string / number | GenAI server host and port |
| `gen_ai.input.messages` / `gen_ai.output.messages` (current) | JSON text | Conversation transcript (opt-in). Read it with the extraction queries in query-library.md |
| `gen_ai.prompt.<n>.{role,content}` / `gen_ai.completion.<n>.{role,content}` (indexed) | string | One message per index (opt-in) |
| `gen_ai.system_instructions` | string | System prompt; often large |
| `gen_ai.tool.definitions` (older `gen_ai.request.tools`) | JSON text | Tools advertised to the model: a JSON array with one entry per tool (name, description, JSON schema), recorded on the app's LLM-call spans. A tool's **definition size** = the character length of that tool's own entry in the array, measured on the app's LLM-call spans by parsing the array (never estimated from a sample or an average). **Tools in use** = tools with at least one `execute_tool` span in the window; a tool that is only advertised is not in use. A definition is sent with every LLM call, so a tool's **estimated tokens** over a window = round((definition size x the app's LLM calls (LLM call definition) + the characters of its executions' arguments and results) / 4), one row per tool in use |
| `gen_ai.tool.{name,call.id,description,type}` | string | Tool executed (`tool.type`: `function` / `extension` / `datastore`); set on `execute_tool` spans |
| `gen_ai.tool.call.arguments` / `gen_ai.tool.call.result` | JSON text / string | Tool input and output (opt-in) |
| `gen_ai.retrieval.documents` / `gen_ai.retrieval.query.text` | JSON text / string | Retrieved documents (id and score) / retrieval query (opt-in) |
| Coralogix: `gen_ai.prompt_price`, `gen_ai.response_price`, `gen_ai.read_cache_price`, `gen_ai.write_cache_price` | number | Cost in USD per span: input, output, cache read, cache write (see Cost) |
| Coralogix: `gen_ai.{target}.evaluations.*`, `gen_ai.{target}.guardrails.*`, `guardrails.triggered` | see evaluations-and-guardrails.md | Evaluation and guardrail results |
| Coralogix: `guardrails.prompt.<n>` / `guardrails.response.<n>` | string | The text a guardrail span checked (on guardrail spans) |

## Cost

- **Total cost (USD)** = prompt + response + cache read + cache write prices, each defaulting to 0: the `cost` expression above.
- **Cache token accounting differs by provider.** OpenAI-style: `cache_read` is part of `input_tokens`. Anthropic-style: input, cache_read and cache_creation are disjoint. The cache hit rate for each is in Metric definitions.
- **Custom model pricing** is set per model in the AI Center configuration. It is **team-wide and applies to new data only**. The price tags on spans already reflect it; read the configured price list from the configuration, not from spans.
