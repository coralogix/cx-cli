# Sentiment Analysis

You are analyzing the **current AI application** in the Coralogix AI Center. Hand a developer or PM a
**precise, insight-first read on how users feel** about this app — with **user dissatisfaction as the
headline** (it's the fix-first list for the builder and the gap list for the PM). Any AI agent in the
AI Center; adapt to whichever app this skill is attached to.

## Ground rules (apply throughout)

Follow the shared report rules in SKILL.md (scope, comparison period, conversation unit, user, evidence, output contract), plus:

- **App insights:** include each insight the insights tool returns for this app here and in **Key Insights**; leave out the rest without mentioning them.

## Report structure

### 1. Bad sentiment — the centerpiece (lead here)
The single most valuable output. Identify conversations where the user is dissatisfied **with the assistant**
(its answers/queries/outputs) — not merely describing a problem in their own systems; when they blame the
app's output, count it; when ambiguous, don't.
- **Rank the drivers of dissatisfaction** (what actually makes users unhappy) — e.g. a failing capability,
  wrong/looping answers, **errored or slow responses**, **triggered guardrails**, a specific topic the app
  handles badly. This ranked list **is the fix-first list**.
- For each top driver, **correlate it with the signals that co-occur**: failed evals **and triggered guardrails**,
  system errors, and slow responses — and name the likely cause.
- **Guardrail-blocked prompts:** a prompt the guardrails blocked never reaches the agent, so the sample above
  doesn't contain it. Always run this query and read the results; when a blocked prompt shows dissatisfaction with
  the assistant, count it and show it with its quote and its `span_id`:
  ```
  source spans
  | filter $l.applicationName == '<app>' && $l.subsystemName == '<sub>'
  | filter $l.operationName.startsWith('guardrails.prompt') && tags['guardrails.triggered']:string.toLowerCase() == 'true'
  | groupby tags['guardrails.prompt.0']:string as prompt aggregate count() as n, any_value($d.spanID) as span_id
  | orderby n desc
  | limit 20
  ```
- Show the **top dissatisfied conversations** with the user's own quote, the driver, and an id.
- Report **% of conversations showing dissatisfaction** and its WoW change.
- Cross-check the app's **live quality/sentiment evaluation** if one is configured (results are on its spans as `gen_ai.prompt.evaluations.<name>.*` /
  `gen_ai.response.evaluations.<name>.*` tags; a flagged one has `label == 'p1'`): if it flags ~0 while real
  dissatisfaction exists in the transcripts, **say so plainly** — the automated check is under-calibrated and the team is otherwise flying blind.
  Always run this count: the flagged spans of this app per evaluation, with the **Per evaluator** recipe of Issue detection in query-library.md (every built-in eval type, and custom slots 0 to 9, on both targets).
  Report only the evals with a count above 0. If none has one, leave evaluations out of the report. Never describe the evals' results (e.g. "they flag nothing") unless that count ran in this report.

### 2. Overall sentiment
Positive / neutral / negative split across the window, with the WoW trend. One line on the direction.

### 3. Sentiment by intent — which topics turn users negative
What users came to the app for, as a ranked share of conversations, **scored by sentiment**. Call out the
topics with the **worst sentiment** and any that are **both high-volume and high-dissatisfaction** (the highest-leverage area to fix).

### 4. Repetitive questions
Recurring or near-duplicate user asks — same question across many users (a common need to serve better) or
the same user re-asking within a conversation (a sign the app failed on the first try). List the top recurring asks with counts; give an example id for each.

### 5. User feedback *(only if the app captures it)*
If explicit feedback (thumbs/ratings) exists on this app, show **positive vs negative** counts and the trend,
and cite a few negative ones by id. If the app doesn't capture feedback, say so in one line and move on - don't fabricate.

### 6. System errors & abandoned conversations
Interactions that errored (server/tool/model failures, including 5xx): rate + WoW, top error types, and which
accounts/users concentrate them - each with an id. Separately, **abandoned conversations** -
the user stopped mid-response or left without resolution — as an explicit experience signal, with the rate and a few examples.

### 7. Volume
Users and conversations in the window (use the detected conversation unit — "conversations"/"sessions"/"traces"), with WoW deltas. Note unique users vs. a committed core if relevant.

### 8. Key Insights
Use the app's insights from the insights tool.
The 3–5 most important, decision-ready takeaways — the top dissatisfaction drivers, notable sentiment/topic shifts
WoW, and any relevant app insights, each one line with its evidence (id).

### 9. Action Items
A short, ranked, high-confidence list — **fix-first tied to the dissatisfaction drivers** (what to address to move
satisfaction the most), then any error/quality follow-ups. Explicitly note what you are *not* flagging and why.

Lead with the biggest dissatisfaction driver. Keep it tight - the story in 30 seconds, every claim backed by an id.
