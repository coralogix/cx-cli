# AI Center playbooks

How to answer the common question types. The building blocks (filters, attributes, definitions, exact expressions) are in data-model.md, the evaluation and guardrail tags in evaluations-and-guardrails.md, and how to compose a query and the recipes for the hard parts in query-library.md.

**Match the data to the question.** For **content** questions (quality, hallucination, sentiment, frustration, satisfaction, topics) read the conversations and reason about them; verdict tags alone are not enough. For everything else compute from tags and aggregations. Scope by app and time, read real messages from a capped sample (report matched vs read), and cite the `traceID` of every interaction you reference.

## Sentiment, satisfaction and frustration

The default method; do not ask first. Pick a sensible scope, state it, and proceed.

1. **Read the conversations; do not keyword-search for emotion.** Searching for words like "angry" or "stupid" misses most of it, because people phrase frustration unpredictably. Take a capped sample for the app (query-library.md, step 1), extract the transcripts, group them into sessions (`gen_ai.conversation.id`, else the app's own conversation ID, else `traceID`), and read each session's turns in order. Report matched vs read.
2. **Judge each session from the user's side.** Read the **user** turns. Satisfied: got their answer, "thanks" or "perfect", no re-asks, positive tone. Not satisfied: re-asks or rephrasing the same thing, rising turn counts, negative or abusive wording, excessive `?` / `!` / capitals, "that's not what I asked", abandoning mid-thread. The agent's response quality, finish reason, evaluations and guardrails are secondary context, never the headline. Do not turn a satisfaction question into "the app is broken": the question is whether the **users** seem satisfied, judged from **their** messages.

**Answer shape.** Lead with a plain-language summary of whether users seem satisfied and roughly the split ("most seem satisfied", "a notable share seem frustrated"). Then show the evidence: a few satisfied sessions and a few dissatisfied ones, each with the telling user turn quoted and its `traceID`. Examples with real quotes and traceIDs are required; never give a verdict without the conversations behind it. An "N of M" count is optional.

**An example is a verbatim quote of the user's own message** that shows their sentiment, plus the traceID, for example *"this is the third time I'm asking the same thing" (trace abc123)*. A description of the agent's reply ("trace X: refusal", "trace Y: gave advice") is response analysis, not user satisfaction, and does not count. If the user messages show no clear sentiment either way, say so explicitly instead of using the agent's behavior as a proxy. Never paste raw lists of trace or span IDs; cite only the ones you quote.

## Who is using, and sessions

Per user, group by the `user` expression (data-model.md) and count interactions (`distinct_count($d.traceID)`), sessions and cost as the question asks. To count sessions or conversations, first find the app's own ID (data-model.md). Read the turns within one conversation ID for repeats and abandonment.

## Topic analysis

"What do users ask about?" is a judgment task, not a keyword or regex one. Read the **user turns** of your capped sample (the `text` parts of `role:'user'` messages; skip system, assistant and tool turns), cluster the asks yourself, and report the themes and how many interactions you read. Do not bucket topics with keyword filters.

## Counting or finding a named term

"How often do users mention RUM?" is a narrower job than topic analysis. From the request, decide what is wanted: a count, a list, or examples.

- Match the **user turns** only: extract them first with the transcript query. **Never match the whole `gen_ai.input.messages` blob or the indexed `prompt.<n>` tags**: they hold the full chat history, including the system prompt and tool definitions, which name product features, so they match nearly every interaction.
- Match at the **word level**. `~` is a case-insensitive, whole-token match: `~ 'rum'` matches "RUM" but not "forum" or "premium". `contains()` is a case-sensitive substring match: `contains('rum')` also hits "forum", "premium", "spectrum" and "instrument". Prefer `~` for a term.
- Report any count as a **floor**: paraphrases are not counted.

## Session walkthrough

Given a `traceID` (or a conversation ID), extract its transcript and narrate the turns in order (query-library.md, one session).

## Agentic workflow walkthrough

For multi-step agents, reconstruct the `invoke_agent` to `execute_tool` chain and the reasoning from the trace (query-library.md, agent chain). Each `invoke_agent` / `invoke_workflow` row is a step; `execute_tool` rows show the tool, its arguments and its result. For "how often, which tools" across many traces, use the tool name recipe in query-library.md.

## Quality and hallucination

Optionally pre-filter on `...evaluations.{eval}.label == 'p1'` for the relevant eval type, then **confirm by reading the messages**. Without evaluation tags, judge from the conversations.

## Root cause

Start from `otel.status_code == 'ERROR'` (and `error.type`), then read the messages and the errored child spans. Watch for truncation (`finish_reasons ~ 'length'`), tool failures and retrieval misses. **Pull the whole trace** (`filter $d.traceID == '<TRACE_ID>'`) without the GenAI filter: the cause often lives in a sibling **non-GenAI** span (a database call, an HTTP request, a retrieval step). This is the one exception to the mandatory GenAI filter.

## Agent drift from its system prompt

For "is the agent off-task" or "which agent deviates from its instructions": read the **system prompt** (`gen_ai.system_instructions` and/or the `role:'system'` turn, see data-model.md) alongside the user and assistant turns, and judge whether the responses stayed within the task the system prompt defines. Cite the `traceID`s where it drifted.

## Comparing apps or periods

"Compare agent X now vs a week ago" or "compare agent X to agent Y": run the relevant query twice with different time windows, or once grouped by `$l.applicationName, $l.subsystemName`, and diff the results (cost, error rate, latency, or the system prompt from one trace of each). For a comparison period, use the previous period of the same length unless the user names one.

## Model-switch savings

"How much would we save by switching from model X to model Y?"

1. Take the app's **current token volume** for the source model: input and output tokens grouped by `model` (data-model.md).
2. **Re-price** it at the target model's rate: the team's custom price for the target model from the AI Center configuration if one is set; otherwise per-token rates from the target model's own spans, `sum(prompt_price) / sum(input_tokens)` and `sum(response_price) / sum(output_tokens)`, cache tokens excluded, over a window that starts after the last pricing change. If neither is available, ask the user for the rate instead of guessing.
3. Report the savings, absolute and as a percentage. If the named model is not in the telemetry, say which models you see and which one you mapped it to.
4. **Always add the quality caveat:** a cheaper or smaller model can reduce answer quality, so recommend validating the switch with an evaluation or a sampled quality comparison first. It is a quality and cost trade-off, not just a price cut.

## Question to query

When a question names an app or agent, resolve the exact (`applicationName`, `subsystemName`) pair from the application list first.

| Question | Approach |
| --- | --- |
| Which AI apps or agents do I have? | The application list from configuration, not spans |
| Which apps lack guardrails? | The application list, apps whose guarded status (`guardrailsIntegrated`) is false |
| Which policies are configured for app X? | The app's configured evaluations from configuration |
| Which region or agent is the most active? | GenAI filter, no app filter, `groupby $l.applicationName, $l.subsystemName aggregate count() as spans`, order by spans |
| Average time to response for one app in the last 24 hours | GenAI plus guardrails filter, scoped to the pair, `aggregate avg($m.duration)` over a 24-hour window (time to response in data-model.md) |
| Which apps have the highest error rate? | GenAI plus guardrails filter, no app filter, errors and AI spans per app pair, then the error rate (data-model.md) |
| How many interactions or conversations? | The app's own ID first (data-model.md), plus the trace count, labelled |
| Are users frustrated in app X? | The sentiment method above, with the capped sample and the extraction query (query-library.md) |
| Which agent deviates from its intended task? | Agent drift, above |
| Is the PII policy catching PII? | Configuration (is the policy enabled on the app) plus telemetry (the `pii` verdicts and the messages) |
