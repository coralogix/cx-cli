# Evaluations, guardrails and policies

What policies, evaluations and guardrails are, where their results land on spans, and what counts as an issue. Field basics are in data-model.md; the issue-rate and score queries are Q9 and Q15 in query-library.md.

## Policies

A **policy** is a configurable check. The same policy can act as an **evaluation** (post-hoc scoring and flagging) and/or a **guardrail** (real-time block). Evaluation categories: **Hallucinations, Security, Toxicity, Topics, User experience**, plus **Custom** (typed Quality or Security). Each built-in category's eval types are listed below.

## Evaluations

Evaluations run automatically on spans, with no added latency. The target is **prompt** or **response** (the backend supports only these two; ignore the unused `conversation` enum value). Results are written back as span tags on the GenAI span. They are **optional**: an app without enabled evaluations has none of these tags.

- **Built-in:** `gen_ai.{prompt|response}.evaluations.{eval_type}.{score|label|version|details}`. **`label == 'p1'` marks a flagged issue** (severity High or Low). The `score` is a 0 to 1 float where **higher is worse** (more likely an issue); a score at or above the evaluation's threshold gets the `p1` label.
- **Custom:** `gen_ai.{target}.evaluations.custom.{0..9}.{name,target,category,triggered,score,label}`. `triggered` is the string `"true"` or `"false"`. `category` is the policy type, `security` or `quality` (`quality` when none was set).
- **Eval types:**
  - Hallucinations: `hallucination_context_adherence|context_relevance|completeness|correctness|task_adherence`, `sql_hallucination`
  - Security: `prompt_injection`, `pii`, `sql_read_only|sql_load|sql_restricted_tables|sql_allowed_tables`
  - Toxicity: `toxicity`, `sexism`
  - Topics: `restricted_topics`, `allowed_topics`, `competition`
  - User experience: `language_mismatch`
- **Issue class:** an issue is Security when it comes from a Security eval type (`prompt_injection`, `pii`, `sql_*`), a custom evaluation whose `category` is `security` (compare case-insensitively), or a security guardrail (below). Everything else is Quality.

## Guardrails

Guardrails act in real time through the `cx-guardrails` SDK: they check a prompt before the LLM or a response before the user, and **block** on violation. They are **optional** and live on **separate** guardrail spans, not on the GenAI span.

- Each invocation is a span with `otel.library.name == 'cx_guardrails.client'`.
- `tags['guardrails.triggered'] == 'true'` when it triggered (a policy detected a violation), `== 'false'` when it passed. Blocking is up to the app: the SDK raises an error on a trigger, which the app can catch or turn off, so a trigger is not proof that the request was blocked. When the error is raised, the guardrails session span (`cx.guardrails.session`) is marked `ERROR`, so blocks count in the error rate.
- `$l.operationName` starts with `guardrails.prompt` or `guardrails.response`, which tells the target.
- Per-policy results may also appear as `gen_ai.{prompt|response}.guardrails.{policy}.triggered` (`'true'` for triggered, `'false'` for passed), with `{policy}` such as `pii` or `prompt_injection`, and as `gen_ai.{prompt|response}.guardrails.custom.{n}.{triggered,category}` for custom guardrails. Filter on these for one specific guardrail. The generic `guardrails.triggered` carries no category.
- **Security guardrails:** the `pii` and `prompt_injection` guardrails, and custom guardrails whose `category` is `security`.
- Prebuilt guardrails: **Prompt Injection, PII, Toxicity**, plus **custom** guardrails.
- Guardrail spans are AI spans: they count in the AI span count, the error rate, time to response, the issue rate and guardrail actions; use the GenAI plus guardrails filter for those (data-model.md).
- A **guardrail action** is a guardrail span with `guardrails.triggered == 'true'`. **Guardrail action rate** = guardrail actions / AI spans, over the same filter and window.
- A **guarded app** is an app with the Guardrails SDK integrated, read from configuration (`guardrailsIntegrated`), not from spans.

## What an issue is

An **issue** on a target (prompt or response) is any of:

- a **built-in evaluation** on that target flagged `label == 'p1'`;
- a **custom evaluation** (`evaluations.custom.{0..9}`) on that target with `triggered == 'true'`;
- a **guardrail** that triggered on that target.

A trace has an issue (total, either target) if any of its spans has one. The **issue rate** is trace-level: traces with an issue divided by all traces (Q9). The **issue count** is span-level: `count_if(prompt_issue || response_issue)`. To break issues down, group the same detection by eval category or by application. For security issues, use only the Security detection (Issue class above).

A **risky user** is a user with at least one security issue in the window: a Security eval type flagged `p1`, a custom evaluation with category `security` that triggered, or a security guardrail that triggered. Rank users by the number of their traces with a security issue (Q13). Guardrail spans do not always carry the user, so attach the user per trace, not per span.

To check a quality or hallucination flag, pre-filter on the `p1` label if you like, but **confirm by reading the messages** (playbooks.md). When no evaluation or guardrail tags exist, the policies are not enabled; content questions can still be answered by reading the conversations.

## Configuration is not telemetry

These come from the AI Center configuration, not from spans, so never compute them with a span query:

- the AI application inventory and each app's guarded status (`guardrailsIntegrated`);
- which policies exist, which are configured and enabled per app, and evaluation coverage across apps;
- the custom evaluation library and which custom policies are linked to which app;
- the team's custom model pricing.

A prebuilt evaluation can be fetched by its ID; a custom policy has no fetch by ID, so list the custom policies and match by `id` or name. Show the user names (application and subsystem, evaluation name), never UUIDs; a UUID is only used internally, taken from the matching list result.
