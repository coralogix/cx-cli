# AI Center configuration

The configuration AI Center keeps outside the telemetry: the applications, the prebuilt evaluations on them, the custom evaluation policies and their links to applications, and the team's custom model pricing. Read it with the configuration tools or commands, never from spans. What evaluation results look like on spans is in evaluations-and-guardrails.md.

## Applications

An AI application is one `(application, subsystem)` pair, with a UUID `id` and its guarded status (`guardrailsIntegrated`). Prebuilt evaluations name the app by the pair; custom policies link to it by `id`, so an app-scoped custom lookup first finds the app's `id` in the application list.

Show the user names (application and subsystem, evaluation or policy name), never UUIDs. A UUID is only used internally, taken from the matching list result; never guess one or ask the user for it.

## Prebuilt evaluations

A prebuilt evaluation is one evaluation type configured on one app:

- `application`, `subsystem`: the app.
- `target`: `PROMPT` or `RESPONSE`, upper case. `CONVERSATION` is in the enum but is rejected.
- `config`: one key, the type in camel case (`PROMPT_INJECTION` is `promptInjection`), holding that type's settings, for example `{"competition": {"competitors": ["Acme"]}}`.
- `isEnabled`: whether it runs. To stop an evaluation for now, set it to `false` instead of deleting it. A disabled evaluation is still configured: counts of configured checks (all checks, checks per type or per setting) include it; leave it out only when the question asks what is enabled or running.
- `threshold`: optional, from 0 to 1.

An app has at most one evaluation per type and target: creating a second one fails as already existing, so update the existing one. Create takes `application`, `subsystem`, `config`, `target`, `is_enabled` (default `true`) and `threshold`. Update and delete take the evaluation's `evaluation_id` with its `application` and `subsystem`, and optionally its `evaluation_type` (the `config` key); nothing is written if they don't match. An update's `updates` is a partial patch with the camelCase fields above, for example `{"isEnabled": false}`: send only the fields that change. A delete cannot be undone.

| Type | Settings |
| --- | --- |
| `ALLOWED_TOPICS`, `RESTRICTED_TOPICS` | `topics`: one or more, no duplicates |
| `COMPETITION` | `competitors`: one or more, no duplicates |
| `PII` | `categories`: one or more of `PHONE_NUMBER`, `EMAIL_ADDRESS`, `CREDIT_CARD`, `IBAN_CODE`, `US_SSN`, `IN_AADHAAR`, `IN_PAN`, `IN_VOTER`, `IN_PASSPORT` |
| `PROMPT_INJECTION` | `additionalContext`: text |
| `SQL_ALLOWED_TABLES`, `SQL_RESTRICTED_TABLES` | `tables`: one or more, no duplicates |
| `HALLUCINATION_COMPLETENESS`, `HALLUCINATION_CONTEXT_ADHERENCE`, `HALLUCINATION_CONTEXT_RELEVANCE`, `HALLUCINATION_CORRECTNESS`, `HALLUCINATION_TASK_ADHERENCE`, `SQL_HALLUCINATION`, `SQL_READ_ONLY`, `TOXICITY`, `SEXISM`, `LANGUAGE_MISMATCH` | none: `{}` |

These are the 17 built-in policy types a team can choose from; the policies it can choose from are these plus its custom policies. `CUSTOM_EVALUATION` is not a prebuilt type: as a filter it selects the custom policies.

## Listing, filtering and coverage

- **One app:** pass the application and subsystem together. The result has that app's prebuilt evaluations and the custom policies linked to it.
- **By type:** a prebuilt type returns that type's prebuilt evaluations and no custom policies; `CUSTOM_EVALUATION` returns no prebuilt evaluations and the custom policies. A type outside the enum is an error.
- **By ID:** a prebuilt evaluation can be fetched by its `id`. A custom policy has no fetch by ID: list the policies and match by `id` or name.
- **Paging:** the prebuilt evaluation list and the application list return every match; the tools page through the API.
- **Coverage:** the number of apps that have each type configured, enabled or disabled, keyed by type. A type no app has is absent, and custom policies are not counted. Coverage has no enabled-only count: list the type's evaluations and count the unique application and subsystem pairs with `isEnabled` true. The application list can be filtered to the apps that have any of one or more types configured, enabled or disabled.

## Custom evaluation policies

A custom policy is an evaluation the team writes in its own words. It lives in the team's library and can be linked to any number of apps; its results land in the custom slots described in evaluations-and-guardrails.md.

- `name`: unique in the team.
- `policyType`: `security` or `quality`.
- `instructions`: what to flag; `violates` and `safe`: what a violating and a safe case look like; `examples`: each a `conversation` and a `score`; `shouldIncludeSystemPrompt`; `description`.
- `applicationIds`: the apps the policy is linked to; every ID must be an existing app.

List results nest the policy text under `config`, next to `id`, `name`, `description` and `applicationIds`.

Create takes the fields in snake_case at the top level of the request: `name`, `instructions` and `policy_type` are required; `description`, `violates`, `safe`, `examples`, `should_include_system_prompt` and `application_ids` (links the policy to those apps at once) are optional. A camelCase field on create is rejected. Update takes `evaluation_id` and `updates`, a partial patch with the camelCase fields above, for example `{"policyType": "quality"}`; `name` cannot be cleared, and a name another policy uses fails.

Linking (`add_policy`) and unlinking (`remove_policy`) take the policy's `evaluation_id`, the app's `application_id`, and that app's `application` and `subsystem`; linking twice fails as already linked. Unlinking removes the policy from that app only: it stays in the library and can be linked again. Deleting a policy is not offered here; unlink it from its apps instead.

## Model pricing

Custom prices per model, for the whole team, not per app. How they reach the cost tags on spans is in data-model.md.

- Each model name maps to four prices in USD per million tokens: `inputPricePerMillionTokens`, `outputPricePerMillionTokens`, `cacheReadPricePerMillionTokens`, `cacheWritePricePerMillionTokens`, none negative.
- An update (`prices`: each model name to the prices to set) changes only the models it names: the given prices are merged into each one, and every other model and price stays. A model with no custom price yet takes its missing prices from the default price, and fails if it has none.
- A remove (`models`: the model names) drops those models' custom prices and keeps the rest. An unknown model name fails, and nothing is changed.
- If the current prices cannot be read, nothing is changed. Spaces around a model name are dropped.
- With no custom pricing the set is empty, and costs use the default prices.
- Reading and changing it need the `ai-custom-model-pricing:Manage` permission.

## Changing configuration

Each write tool takes one `request` object: its `action` picks the change, and only that action's fields are accepted, for example `request={"action": "remove", "models": ["gpt-4o"]}`. Every change is live. Read the current state first, so the change is based on what is configured, then describe the exact change (what, on which app) and get the user's confirmation for each change before making it.
