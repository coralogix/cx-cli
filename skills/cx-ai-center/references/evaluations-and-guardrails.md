# Evaluations, guardrails and policies

What policies, evaluations and guardrails are, where their results land on spans, and what counts as an issue. Field basics are in data-model.md; the issue-rate and score queries are Q9 and Q15 in query-library.md.

## Policies

A **policy** is a configurable check. The same policy can act as an **evaluation** (post-hoc scoring and flagging) and/or a **guardrail** (real-time block). Evaluation categories: **Hallucinations, Security, Toxicity, Topics, User experience, Compliance**, plus **Custom** (typed Quality or Security).

## Evaluations

Evaluations run automatically on spans, with no added latency. The target is **prompt** or **response** (the backend supports only these two; ignore the unused `conversation` enum value). Results are written back as span tags on the GenAI span. They are **optional**: an app without enabled evaluations has none of these tags.

- **Built-in:** `gen_ai.{prompt|response}.evaluations.{eval_type}.{score|label|version|details}`. **`label == 'p1'` marks a flagged issue** (severity High or Low). The `score` is a 0 to 1 float, separate from the `p1` label.
- **Custom:** `gen_ai.{target}.evaluations.custom.{0..9}.{name,target,category,triggered,score,label}`. `triggered` is the string `"true"` or `"false"`.
- **Eval types:**
  - Hallucinations: `hallucination_context_adherence|context_relevance|completeness|correctness|task_adherence`, `sql_hallucination`
  - Security: `prompt_injection`, `pii`, `sql_read_only|sql_load|sql_restricted_tables|sql_allowed_tables`
  - Toxicity: `toxicity`, `sexism`
  - Topics: `restricted_topics`, `allowed_topics`, `competition`
  - User experience: `language_mismatch`
- **Issue class:** the Security category is `prompt_injection`, `pii` and `sql_*`; everything else is Quality.

## Guardrails

Guardrails act in real time through the `cx-guardrails` SDK: they check a prompt before the LLM or a response before the user, and **block** on violation. They are **optional** and live on **separate** guardrail spans, not on the GenAI span.

- Each invocation is a span with `otel.library.name == 'cx_guardrails.client'`.
- `tags['guardrails.triggered'] == 'true'` when it triggered, `== 'false'` when it passed.
- `$l.operationName` starts with `guardrails.prompt` or `guardrails.response`, which tells the target.
- Per-policy results may also appear as `gen_ai.{prompt|response}.guardrails.{policy}.triggered` (`'true'` for triggered, `'false'` for passed). Filter on these for one specific guardrail.
- Prebuilt guardrails: **Prompt Injection, PII, Toxicity**, plus **custom** guardrails.
- Guardrail spans are counted in the AI span count, the issue rate and guardrail actions; use the GenAI plus guardrails filter for those (data-model.md).

## What an issue is

An **issue** on a target (prompt or response) is any of:

- a **built-in evaluation** on that target flagged `label == 'p1'`;
- a **custom evaluation** (`evaluations.custom.{0..9}`) on that target with `triggered == 'true'`;
- a **guardrail** that triggered on that target.

A trace has an issue (total, either target) if any of its spans has one. The **issue rate** is trace-level: traces with an issue divided by all traces (Q9). The **issue count** is span-level: `count_if(prompt_issue || response_issue)`. Issue distribution and top applications with issues use the same detection, grouped by eval category (Security or Quality) or by application. For security issues, use only the security eval types.

To check a quality or hallucination flag, pre-filter on the `p1` label if you like, but **confirm by reading the messages** (playbooks.md). When no evaluation or guardrail tags exist, the policies are not enabled; content questions can still be answered by reading the conversations.

## Configuration is not telemetry

These come from the AI Center configuration, not from spans, so never compute them with a span query:

- the AI application inventory and each app's guarded status (`guardrailsIntegrated`);
- which policies exist, which are configured and enabled per app, and evaluation coverage across apps;
- the custom evaluation library and which custom policies are linked to which app;
- the team's custom model pricing.

A prebuilt evaluation can be fetched by its ID; a custom policy has no fetch by ID, so list the custom policies and match by `id` or name. Show the user names (application and subsystem, evaluation name), never UUIDs; a UUID is only used internally, taken from the matching list result.
