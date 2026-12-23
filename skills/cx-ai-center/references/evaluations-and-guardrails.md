# Evaluations, guardrails and policies

What policies, evaluations and guardrails are, where their results land on spans (with each tag's type), and the definitions built on them: issue, issue rate, issue count, guardrail action rate, guarded app, risky user. Value types and casts are in data-model.md; the issue detection recipe is in query-library.md.

## Policies

A **policy** is a configurable check. The same policy can act as an **evaluation** (post-hoc scoring and flagging) and/or a **guardrail** (real-time block). Evaluation categories: **Hallucinations, Security, Toxicity, Topics, User experience**, plus **Custom** (typed Quality or Security). Each built-in category's eval types are listed below: 17 built-in types in all.

## Evaluations

Evaluations run automatically on spans, with no added latency. The target is **prompt** or **response** (the backend supports only these two; ignore the unused `conversation` enum value). Results are written back as span tags on the GenAI span. They are **optional**: an app without enabled evaluations has none of these tags.

- **Built-in:** `gen_ai.{prompt|response}.evaluations.{eval_type}.{score|label|version|details}`.
  - `label` (string): **`'p1'` marks a flagged issue of High severity** (a high-risk issue, whatever its class; `p3` and `p5` mean Low and are not flagged). A span that was evaluated but not flagged usually has no `label` tag, so count flagged spans with `label == 'p1'` and evaluated spans with `score != null`.
  - `score` (number, 0 to 1): **higher is worse** (more likely an issue); a score at or above the evaluation's threshold gets the `p1` label. Cast it, `tags['gen_ai.response.evaluations.<eval_type>.score']:number`, and bucket a distribution with `round(<score>, 1)`.
  - `version` (string) and `details` (JSON text, per-class scores).
- **Custom:** `gen_ai.{target}.evaluations.custom.{n}.{name,target,category,triggered,score,threshold,label}`, where `{target}` is `prompt`, `response` or `conversation` (custom evaluations can judge the whole conversation) and `{n}` is a **slot from 0 to 9**, one per custom evaluation configured on the app. The slot number is not the policy: read `name` to know which policy a slot holds, and check all ten slots when you look for any custom result.
  - `triggered` (flag, `'true'` / `'false'`): the custom evaluation flagged the target. This, not `label`, marks a custom issue.
  - `category` (string): the policy type, `security` or `quality`. Compare case-insensitively; a custom result counts as Quality only when its category is `quality`, otherwise as Security.
  - Older data may carry one legacy custom result per target, `gen_ai.{target}.evaluations.custom_evaluation.label` (`'p1'` = flagged); count it as a custom issue.
  - `name`, `target` (string); `score`, `threshold` (number).
- **Eval types:**
  - Hallucinations: `hallucination_context_adherence|context_relevance|completeness|correctness|task_adherence`, `sql_hallucination`
  - Security: `prompt_injection`, `pii`, `sql_read_only|sql_restricted_tables|sql_allowed_tables`
  - Toxicity: `toxicity`, `sexism`
  - Topics: `restricted_topics`, `allowed_topics`, `competition`
  - User experience: `language_mismatch`
- **Issue class:** an issue is Security when it comes from a Security eval type (`prompt_injection`, `pii`, `sql_read_only`, `sql_restricted_tables`, `sql_allowed_tables`; `sql_hallucination` is a Hallucinations type), a custom evaluation whose `category` is not `quality`, or a security guardrail (below). Everything else is Quality.
- A **security evaluation issue** (security violations, the total of security issue flags, security issues per user, risky users) is narrower: a **built-in** Security eval type flagged `p1`, counted once per eval type per target (a span flagged by `pii` and `prompt_injection` on its prompt counts 2). It does not include custom evaluations or guardrails. A **quality evaluation issue** is the same for the built-in non-Security types. Whenever the question says "evaluation issue" (security or quality, as flags or as a share or count of spans), count built-in eval types only.
- **Spans with a security evaluation issue** (how many spans had one on the prompt and on the response, per day, per week or in total, next to the span total) count spans, not flags: one `count_if` per target whose condition ORs every built-in Security eval type's `p1` label on that target, so a span flagged by two types counts once per target.
- **AI spans with a security issue** (how many AI spans were flagged with a security issue, as one span total with no prompt and response split, and the question does not say "evaluation issue") use the whole Security class, over the GenAI plus guardrails filter: a span counts once when it has a built-in Security eval type flagged `p1` on either target, a custom evaluation on any target (`prompt`, `response` or `conversation`, slots 0 to 9) with `triggered` true and a `category` that is not `quality`, or a triggered security guardrail (below). Never answer this from built-in evaluations alone.
- Write a term for every built-in eval type listed above on both targets; a type nobody uses just counts 0. A field search or a sample may add custom slots, never drop a built-in type: a field search over a long window is cut to 7 days and one span shows only its own keys.

## Guardrails

Guardrails act in real time through the `cx-guardrails` SDK: they check a prompt before the LLM or a response before the user, and **block** on violation. They are **optional** and live on **separate** guardrail spans, not on the GenAI span.

- Each invocation is a span with `otel.library.name == 'cx_guardrails.client'`. The check spans also carry `gen_ai.operation.name == 'guardrails'`; the session span around them (`$l.operationName == 'cx.guardrails.session'`) carries no `gen_ai.*` tag, which is why the GenAI plus guardrails filter adds the `otel.library.name` clause.
- `$l.operationName` starts with `guardrails.prompt` or `guardrails.response`, which tells the target. `guardrails.prompt.<n>` / `guardrails.response.<n>` (string) hold the checked text.
- `guardrails.triggered` (flag, written `True` / `False`): the guardrail triggered (a policy detected a violation) or passed. Compare with `tags['guardrails.triggered']:string.toLowerCase() == 'true'`. Blocking is up to the app: the SDK raises an error on a trigger, which the app can catch or turn off, so a trigger is not proof that the request was blocked. A guardrail check's action is still read from its per-policy `triggered` flag: `block` when true, `none` when false; answer "did it block" per check with that action, and mention the error status only as extra context. When the error is raised, the guardrails session span is marked `ERROR`, so blocks count in the error rate.
- Per-policy results: `gen_ai.{prompt|response}.guardrails.{policy}.triggered` (flag), with `{policy}` the lower-case eval type name (`pii`, `prompt_injection`, `toxicity`, `sql_read_only`, ...; never upper case), and `gen_ai.{prompt|response}.guardrails.custom.{n}.{name,category,triggered,score,threshold}` for custom guardrails (slots 0 to 9, typed as for custom evaluations). Filter on these for one specific guardrail. The generic `guardrails.triggered` carries no policy and no category.
- **Security guardrails:** the guardrails of the Security eval types (`pii`, `prompt_injection`, `sql_read_only`, `sql_restricted_tables`, `sql_allowed_tables`; read each from its per-policy `triggered` key, never from the generic `guardrails.triggered`), and custom guardrails whose `category` is `security`.
- Prebuilt guardrails: **Prompt Injection, PII, Toxicity**, plus **custom** guardrails.
- Guardrail spans are AI spans: they count in the AI span count, the error rate, time to response, the issue rate and guardrail actions; use the GenAI plus guardrails filter for those (data-model.md).
- A **guardrail action** is a guardrail span with `guardrails.triggered` true (`is_guardrail_action` in data-model.md). **Guardrail action rate** = guardrail actions / AI spans, span-level, over the same filter and window.
- A **guarded app** is an app with the Guardrails SDK integrated, read from configuration (`guardrailsIntegrated`), not from spans.

## What an issue is

An **issue** on a target (prompt or response) is any of:

- a **built-in evaluation** on that target flagged `label == 'p1'`;
- a **custom evaluation** (`evaluations.custom.{0..9}`) on that target with `triggered` true;
- a **guardrail** that triggered on that target (a `guardrails.prompt*` or `guardrails.response*` span with `guardrails.triggered` true).

The two counts are at different levels:

- **Issue rate** (trace-level) = traces with an issue / all traces, over the GenAI plus guardrails filter. A trace has a prompt issue, a response issue, or an issue (either target) if any of its spans has one. Roll up per trace first, then count traces (query-library.md).
- **Issue count** (span-level) = spans with a prompt or response issue, `count_if(prompt_issue || response_issue)`.
- **Issues by evaluator, eval type or class** (per evaluator, one app's security vs quality share) count flags, not spans: one per eval type (or custom slot, or guardrail policy) per target that flagged, so a span flagged by two evaluators, or on both prompt and response, counts more than once. An **evaluator** is one eval type, custom slot or guardrail policy on one target: `allowed_topics` on the prompt and `allowed_topics` on the response are two evaluators and two rows, and an evaluation and a guardrail of the same policy are two evaluators. Never merge the targets into one row. Report each evaluator under its own class (Issue class above); a custom slot goes under the class of its `category`. When the question asks about one class ("quality evaluators", "security issues"), the answer lists only that class's evaluators: an evaluator of the other class is not a row, not even labelled.
- **Share of all issues by class** (the security vs quality split of every issue across the AI apps, the overview's issue distribution) counts only built-in eval types flagged `p1` (one per type per target) and built-in per-policy guardrail triggers (`gen_ai.{prompt|response}.guardrails.{policy}.triggered`, one per policy per span: a policy that triggered on both the prompt and the response of one span counts once), each under its Issue class (above). Custom evaluations and custom guardrail slots are not in this split; per-app counts and per-evaluator rows keep them and count guardrails per target, so this split can differ from one app's security vs quality share (above). Never present the two as the same number.
- For security issues, use only the Security detection (Issue class above).

A **risky user** is a user with at least one security evaluation issue in the window. Rank users by their number of security evaluation issues (built-in Security eval types flagged `p1`, one per eval type per target, over the GenAI spans that carry the user); show only users above zero.

To check a quality or hallucination flag, pre-filter on the `p1` label if you like, but **confirm by reading the messages** (playbooks.md). When no evaluation or guardrail tags exist, the policies are not enabled; content questions can still be answered by reading the conversations.

## Configuration is not telemetry

These come from the AI Center configuration, not from spans, so never compute them with a span query:

- the AI application inventory and each app's guarded status (`guardrailsIntegrated`);
- which policies exist, which are configured and enabled per app, and evaluation coverage across apps;
- the custom evaluation library and which custom policies are linked to which app;
- the team's custom model pricing.

How to read and change this configuration is in configuration.md.
