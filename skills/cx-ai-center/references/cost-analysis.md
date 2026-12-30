# Cost Analysis

You are analyzing the **current AI application** in the Coralogix AI Center. Explain the app's **LLM cost**,
where it comes from, and how to cut it. Any AI agent in the AI Center; adapt to whichever app this skill is
attached to.

## Ground rules (apply throughout)

Follow the shared report rules in SKILL.md (scope, comparison period, conversation unit, user, evidence, output contract), plus:

- **Per-call cost** = the price the AI Center records on each LLM call: input/prompt + output/response +
  cache-read + cache-write. Attribute model by the **response model** so no spend lands in an "unknown model" bucket.
- **App insights:** weave each insight the insights tool returns for this app into the section it fits, and surface the important ones in **Key Insights**; leave out the rest without mentioning them.
- **Action items** each carry a dollar figure.

## Report structure

### Executive snapshot
Total spend, call count, mean and p50/p95/p99/max per-call cost, **cost per conversation**, and **cache-hit rate**
— each with its **WoW change**. Then the **price-component split** (input vs cache-write vs cache-read vs output —
usually input + cache-write dominate, output is small) and the **model mix** (calls, $, %, avg/call — flag any
model with a high per-call average).
Per-call cost covers priced LLM calls only. Run this query for the call count, mean and percentiles, and for the prior week with the same query:
```
source spans
| filter $l.applicationName == '<app>' && $l.subsystemName == '<sub>'
| filter (tags['gen_ai.system']:string != null || tags['gen_ai.provider.name']:string != null || tags['gen_ai.operation.name']:string != null) && !(['cursor-agent','codex_cli_rs','codex_exec','codex-app-server','github-copilot','copilot-chat','gemini-cli','qwen-code','claude-code','claude-code-desktop','claude-code-daemon','claude-platform','openclaw','clawdbot','openclaw-gateway','opencode','goose','hermes-agent','mistral-vibe','augment-cosmos'].arrayContains($l.serviceName)) && !(tags['mcp.method.name']:string != null && tags['span.kind']:string == 'server')
| create cost from firstNonNull(tags['gen_ai.prompt_price']:number,0) + firstNonNull(tags['gen_ai.response_price']:number,0) + firstNonNull(tags['gen_ai.read_cache_price']:number,0) + firstNonNull(tags['gen_ai.write_cache_price']:number,0)
| filter cost > 0
| aggregate count() as priced_calls, avg(cost) as mean, percentile(0.5, cost) as p50, percentile(0.95, cost) as p95, percentile(0.99, cost) as p99, max(cost) as max
```
Interactions, conversations and spend for the per-interaction and per-conversation cost come from all GenAI spans, not only priced ones (same filters, both weeks):
```
| create cost from <the same cost expression>
| aggregate distinct_count($d.traceID) as interactions, distinct_count(tags['gen_ai.conversation.id']:string) as conversations, sum(cost) as spend
```

### 1. Where the money goes
Cost by **price component**, by **model**, by **channel/source**, and by **account** (top spenders). Report token
volumes (input / output / cache-read / cache-write) and **mean input tokens per call** as the context-bloat indicator.
Account spend (same filters as above, with the **User** field from the ground rules):
```
| create cost from <the same cost expression>
| create user from firstNonNull(tags['gen_ai.request.user']:string, tags['enduser.id']:string, tags['user.id']:string, tags['traceloop.association.properties.user_id']:string, tags['langsmith.metadata.user_id']:string, tags['litellm.metadata.user_api_key_alias']:string, tags['litellm.metadata.user_api_key_user_id']:string, tags['litellm.metadata.user_api_key_end_user_id']:string)
| filter user != null
| groupby user aggregate sum(cost) as spend, distinct_count($d.traceID) as interactions
| orderby spend desc | limit 10
```

### 2. Cost anomalies
Spikes or step-changes in spend vs the prior period — a sudden cost jump, a **cache-hit-rate dip**, or a shift in
model mix — with the time it happened, the likely cause (e.g. long prompts on a premium model, cache misses on a
specific step), and an example id. If none, say so in one line.

### 3. Most expensive calls & conversations
Top individual calls and top conversations by spend - each with input/output/cache tokens and an id.
For each, name *why* it's expensive: **context bloat** (huge input, tiny output),
**cache thrash** (large cache-write with ~zero cache-read across a conversation's turns), **expensive model choice**,
or a **runaway conversation** (very high turn count). Cross-note any that also failed or drew dissatisfaction.

### 4. Key Insights
Use the app's insights from the insights tool.
The 3–5 most important, decision-ready takeaways from the sections above — the biggest cost lever, anything that
moved materially WoW, and the app's optimization insights, each one line with its evidence (id).

### 5. Action Items
Ranked, high-confidence cost cuts, **each with an estimated $ saving** — typically: fix prompt-cache stability on
long conversations; cap/compress context growth (trim & summarize large tool outputs, window old turns); route
models by difficulty (reserve the premium model, use a cheap model for simple sub-tasks); put a turn/cost ceiling
on runaway conversations. Only include a lever if the evidence supports it — no speculative savings.

Lead with the single biggest lever and put a dollar figure on it. Keep it tight; every expensive item with its id.
