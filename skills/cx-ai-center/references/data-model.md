# AI Center data model

Where AI Center data lives in span telemetry, how it is counted, and what each field means. Ready queries are in query-library.md; evaluation and guardrail tags are in evaluations-and-guardrails.md.

## Spans, interactions and how counts are made

- An **AI span** is one AI operation: an LLM call, embeddings, a retrieval, agent, tool or workflow step, or a guardrails SDK invocation.
- An **interaction** is the set of spans under one `traceID`: one exchange (user input, then tool calls, guardrails and evaluations, then the response) plus the surrounding spans. "Interactions" are trace-level, "AI spans" are span-level. This is the trace-level definition; an app may also record its own interaction ID (below).
- **Counts are span-level.** The AI span, error and guardrail-action counts and the tool counts use `count()` / `count_if()` over spans, so a trace with several AI spans contributes several, by design. The trace-level rates are the **issue rate** (Q9 in query-library.md) and the **tool usage share** (Q10).
- `distinct_count($d.traceID)` is the trace-level interaction count. Report it labelled as such. For very high-cardinality counts, `approx_count_distinct($d.traceID)` avoids memory blowups when an exact number is not needed.

### Count interactions, conversations or sessions by the app's own ID

An interaction is not always a trace. Many apps record their own interaction, conversation or session ID on the GenAI spans (for example `<vendor>.interaction_id`, `gen_ai.conversation.id`, `session_id`), and one such entity can span several traces or share one.

Before any `distinct_count` or `groupby` of these entities, even when `distinct_count($d.traceID)` looks sufficient and even after the app is resolved:

1. Search the span fields once per entity name, as separate searches ("interaction id", then "conversation id"), not one combined search.
2. If no returned field is named after the entity the user asked about, sample a few of that app's GenAI spans (`limit 20`) and read their tag keys. Vendor-prefixed IDs (for example `<vendor>.interaction_id`) often rank low in field search.
3. When you find one, count by it **and** give the trace count, labelled as the trace-level interaction count, so the answer says which number is which.
4. Count by `$d.traceID` alone only when nothing fits, and say so.

**Multi-day usage or volume counts** ("how many ... in the last N days"): after the ID step, look once for a ready-made counter metric. Answer from it with PromQL only if it counts the exact unit the user asked about (for example the app's interaction ID), not spans, traces, requests or calls; otherwise count from spans.

## The GenAI filter (mandatory)

Query `source spans` and apply the GenAI filter. It selects spans that follow the OTel GenAI conventions and excludes coding-agent services, which are not AI applications:

```dataprime
| filter (tags['gen_ai.system']:string != null || tags['gen_ai.provider.name']:string != null || tags['gen_ai.operation.name']:string != null) && !(['cursor-agent','codex_cli_rs','codex-app-server','github-copilot','gemini-cli'].arrayContains($l.serviceName))
```

An **AI span** is a GenAI span or a guardrail span (one Guardrails SDK invocation). Metrics over AI spans use the GenAI **plus guardrails** filter:

```dataprime
| filter ((tags['gen_ai.system']:string != null || tags['gen_ai.provider.name']:string != null || tags['gen_ai.operation.name']:string != null) && !(['cursor-agent','codex_cli_rs','codex-app-server','github-copilot','gemini-cli'].arrayContains($l.serviceName))) || tags['otel.library.name']:string == 'cx_guardrails.client'
```

**Why it is mandatory on every query.** AI Center is only about GenAI applications. `source spans` also holds ordinary APM spans (lambdas, databases, HTTP services). Without the GenAI filter you compute GenAI metrics over non-AI traffic and return wrong answers, for example a non-AI service topping "highest error rate", or inflated counts and cost. This includes org-wide "which app ...?" questions. The one exception is **root cause** analysis, which pulls the whole trace including sibling non-GenAI spans (see playbooks.md).

- An **AI application** is a GenAI (`$l.applicationName`, `$l.subsystemName`) **pair**: the apps in the AI Center application list and the GenAI filter, not every `applicationName` in spans. When unsure which apps are AI apps, take them from the application list and restrict to those.

### Which filter for which metric

- **GenAI plus guardrails filter:** the AI span count, errors and the error rate, time to response, guardrail actions, issues and the issue rate, security issues per user. Numerator and denominator always cover the same AI spans.
- **GenAI filter:** cost, tokens, models, tool calls, sessions and reading conversations. Guardrail spans carry no model, token, cost or tool fields, so these numbers do not change; the smaller filter scans less.
- **Unique users:** either filter. Guardrail spans may carry the user, but their trace also holds the GenAI spans with it.

## Metric definitions

- **Error rate** = errored AI spans / all AI spans, span-level, over the same filter and window. Errored means `otel.status_code == 'ERROR'`, not generic `error=true` or HTTP 5xx across all spans. Guardrail spans error when the guardrail call fails, and the guardrails session span (`$l.operationName == 'cx.guardrails.session'`) is also marked `ERROR` when a triggered guardrail raises its blocking error; group by `$l.operationName` to tell errors apart.
- **Time to response** = AI span duration (`$m.duration`, microseconds), as an average or a percentile, span-level over AI spans. `gen_ai.response.time_to_first_chunk` (seconds, streaming only) is the time to the first streamed chunk, a part of that duration.
- **Tokens** = input tokens + output tokens (`gen_ai.usage.input_tokens` + `gen_ai.usage.output_tokens`). Cache and reasoning tokens are not added; report them separately when asked. Cache reads are `firstNonNull` of `gen_ai.usage.cache_read.input_tokens`, `gen_ai.usage.cache_read_input_tokens`, `gen_ai.usage.cached_tokens`; cache writes are `firstNonNull` of `gen_ai.usage.cache_creation.input_tokens`, `gen_ai.usage.cache_creation_input_tokens`.
- **Cache hit rate** depends on the provider's accounting. OpenAI-style (cache reads are part of input): cache reads / input tokens. Anthropic-style (input, cache reads and cache writes are disjoint): cache reads / (input tokens + cache reads + cache writes). When cache reads exceed input tokens, the accounting is disjoint.
- **Unique users** = distinct values of the end-user expression (below); spans with no user are not counted.
- **Session** = one `gen_ai.conversation.id`, or one value of the app's own conversation or session ID (above). An app with neither has no sessions; count traces instead and say so.
- **Tool usage share** = interactions (traces) with at least one tool call / all interactions (Q10).
- Guardrail actions, issues, the issue rate, guarded apps and risky users are defined in evaluations-and-guardrails.md.

## Scoping

- **The app is the pair.** Resolve the exact (`applicationName`, `subsystemName`) pair from the application list before scoping. A name may live in either field: if a filter returns nothing, try the other field, or search the span fields for the name to find which field holds it and its exact value.
- **The app filter is optional.** Keep it to scope to one app, drop it for org-wide questions, or group by `$l.applicationName, $l.subsystemName` to compare apps (for example "which region is most active").
- **Anchor on indexed fields first.** Lead with the indexed labels and metadata (`$l.subsystemName`, `$l.applicationName`, `$m.timestamp`) plus the GenAI filter, so the engine narrows the set before you match or read un-indexed `$d.*` payload fields. A query that filters only on deep `$d.*` paths scans everything in the window.
- **Start with a narrow time window** and widen it deliberately when the question needs more history.
- **Discover an unknown field cheaply.** When you do not know which field holds a value (a company, team or user name, an ID), run one cheap discovery step (a field search scoped to spans, or a `limit 5` sample over a small window) and read the keys, instead of re-running wide scans one candidate field at a time.

## Time, duration and prefixes

- Time = `$m.timestamp`; use `roundTime($m.timestamp, <interval>ms)` for a series and `toUnixTime($m.timestamp, 'milli')` for epoch milliseconds.
- Duration = `$m.duration`, in microseconds (`duration` in the queries).
- Prefixes: `$m.timestamp`, `$m.duration`; `$l.applicationName`, `$l.subsystemName`, `$l.serviceName`, `$l.operationName`; `$d.traceID`, `$d.spanID`. Span tags are read as `tags['<key>']`.

## End-user identity

For "who is using" and per-user questions:

```dataprime
| create user from firstNonNull(tags['gen_ai.request.user'], tags['gen_ai.openai.request.user'], tags['enduser.id'], tags['user.id'], tags['traceloop.association.properties.user_id'], tags['langsmith.metadata.user_id'])
```

Use this one expression wherever a user is needed.

## Where the conversation lives: two conventions

Each interaction's GenAI spans carry the conversation plus model, tokens, cost, latency, errors and tool calls. Different SDKs store the conversation in one of two conventions. Pick by which tags exist.

**Current convention:** `gen_ai.input.messages` and `gen_ai.output.messages`. Each is **one tag holding a JSON array** of messages shaped `{role, parts:[{type, content}]}`.

- `input.messages` is the full chat history sent to the model (all prior turns); `output.messages` is the model's response turn(s). A span's `input.messages` accumulates the prior turns, so the fullest span of a conversation holds the whole history.
- Part `type`: `text`, `tool_call`, `tool_call_response`, and others such as `reasoning` (the model's thinking) and `blob` / `file` / `uri` (multimodal input).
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

Span kind is `gen_ai.operation.name`: `chat` (LLM inference; also `generate_content`, `text_completion`), `embeddings`, `retrieval` (RAG), `create_agent`, `invoke_agent` (agentic turn), `invoke_workflow` (multi-agent), `execute_tool`. Search the span fields for customer-specific fields beyond these.

| Attribute | Meaning |
| --- | --- |
| `gen_ai.provider.name` (or deprecated `gen_ai.system`) | Provider. Prefer `gen_ai.provider.name`; the GenAI filter still matches `gen_ai.system` for legacy data |
| `otel.status_code` (`ERROR`) / `error.type` | Failure status / low-cardinality error class |
| `otel.library.name` | `cx_guardrails.client` marks a guardrail span (GenAI spans are found by the GenAI filter, not by this tag) |
| `gen_ai.agent.{id,name,description,version}` / `gen_ai.workflow.name` | Agent / workflow identity |
| `gen_ai.request.model` / `gen_ai.response.model` / `gen_ai.response.id` | Requested / actual model; completion id |
| `gen_ai.conversation.id` | Conversation, session or thread id |
| `enduser.id` / `user.id` (plus fallbacks `gen_ai.request.user` [non-standard, not in OTel], `gen_ai.openai.request.user`, `traceloop.association.properties.user_id`, `langsmith.metadata.user_id`) | End user |
| `gen_ai.data_source.id` | Grounding source (RAG or vector store) |
| `gen_ai.output.type` | `text` / `json` / `image` / `speech` |
| `gen_ai.request.{choice.count,seed,stream,max_tokens,temperature,top_p,top_k,frequency_penalty,presence_penalty,stop_sequences,encoding_formats}` | Request parameters |
| `gen_ai.response.finish_reasons` | Stop reason (`~ 'length'` = truncated; `~ 'tool_'` = tool call; values seen: `tool_call`, `tool_calls`, `tool_use`) |
| `gen_ai.response.time_to_first_chunk` | Time to first chunk (seconds) when streaming |
| `gen_ai.usage.{input_tokens,output_tokens,reasoning.output_tokens,cache_read.input_tokens,cache_creation.input_tokens}` | Token usage |
| `gen_ai.embeddings.dimension.count` | Embedding dimensions |
| `server.address` / `server.port` | GenAI server host and port |
| `gen_ai.input.messages` / `gen_ai.output.messages` (current) or `gen_ai.prompt.<n>.*` / `gen_ai.completion.<n>.*` (indexed) | Conversation transcript (opt-in). Read it with the extraction queries in query-library.md |
| `gen_ai.system_instructions` | System prompt; often large |
| `gen_ai.tool.definitions` / `gen_ai.tool.{name,call.id,description,type,call.arguments,call.result}` | Tools advertised / executed (`tool.type`: `function` / `extension` / `datastore`) |
| `gen_ai.retrieval.documents` / `gen_ai.retrieval.query.text` | Retrieved documents (id and score) / retrieval query (opt-in) |
| Coralogix: `gen_ai.prompt_price`, `gen_ai.response_price`, `gen_ai.read_cache_price`, `gen_ai.write_cache_price` | Cost in USD (see Cost) |
| Coralogix: `gen_ai.{target}.evaluations.{type}.{score,label,version,details}`, `...evaluations.custom.{0..9}.{...}`, `guardrails.triggered`, `gen_ai.{target}.guardrails.{policy}.triggered` | Evaluation and guardrail results (see evaluations-and-guardrails.md) |

## Cost

- **Total cost (USD)** = `firstNonNull(gen_ai.prompt_price,0) + firstNonNull(gen_ai.response_price,0) + firstNonNull(gen_ai.read_cache_price,0) + firstNonNull(gen_ai.write_cache_price,0)`: prompt + response + cache read + cache write.
- **Cache token accounting differs by provider.** OpenAI-style: `cache_read` is part of `input_tokens`. Anthropic-style: input, cache_read and cache_creation are disjoint. The cache hit rate for each is in Metric definitions.
- **Custom model pricing** is set per model in the AI Center configuration. It is **team-wide and applies to new data only**. The price tags on spans already reflect it; read the configured price list from the configuration, not from spans.
