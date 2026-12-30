---
name: cx-ai-center
description: >
  Coralogix AI Center observes and guards GenAI/LLM apps, agents and the team's MCP servers. Use
  for questions or actions about the user's GenAI applications, agents or AI spans (their
  behavior, prompts/responses, chats, quality, hallucinations, guardrails, cost/tokens, response
  time, tool calls and executions, interactions (distinct traces), evaluations and evaluation
  policies (built-in and custom), model pricing, comparing or tracking agents over time), about
  the team's own MCP servers (calls, tools, clients, end users, request methods, failures,
  latency), about AI Center insights of any area and AI security posture, or for an AI app cost analysis,
  activity and adoption, or sentiment report. Covers both
  analyzing AI telemetry (GenAI spans) and managing AI Center configuration with the
  `cx ai-center` commands. AI Center evaluation policies, not TCO or data policies.
metadata:
  version: "0.3.0"
---

# AI Center

## When to use

Questions or actions about the user's own GenAI applications and agents in AI Center: interactions, prompts and responses, quality, hallucinations, sentiment, evaluations, guardrails, tokens, cost, latency, errors, comparing apps or periods, and managing evaluations, custom evaluation policies and model pricing, plus the cost analysis, activity and adoption, and sentiment reports. Also the MCP servers the team runs (calls, tools, clients, end users, methods, failures, latency) and AI Center insights of every area. Not for AI coding assistants (the `cx-coding-agents` skill), whose MCP use is a per-agent usage figure there. The AI security posture (AISPM) score is computed from repository scan results, which cannot be read here yet: say so, with no number and no question.

Two data sources: **telemetry** (GenAI spans, queried with `cx spans '<DataPrime>'`) for content, cost, tokens, latency, errors, usage and issues over time; **configuration** (the `cx ai-center` commands) for the AI app inventory, configured evaluations and policies, coverage, custom evaluations and model pricing, none of which live in spans.

## Rules that always apply

1. **Apply the GenAI filter on every query** ([data-model.md](references/data-model.md)), except a whole-trace read of one trace and MCP server calls (rule 12), the exceptions data-model.md lists. AI-span metrics (span counts, error rate, guardrail actions, issues) use the GenAI plus guardrails filter, because an AI span includes guardrail spans. Time to response is per trace, never the average of span durations: use the query in [query-library.md](references/query-library.md) (Time to response).
2. **For content questions read the conversations**, not only the verdict tags. For everything else compute from tags and aggregations.
3. **150-trace read cap:** read at most 150 traces or conversations per question (100 by default) and report matched vs read ("312 interactions matched; I read 100"). Never sample an exact metric or a named target.
4. **Scope before you scan:** indexed fields and a tight time window first; discover an unknown field with one cheap `cx search-fields "<name>" --dataset spans` call or a `limit 5` sample.
5. **To count interactions, conversations or sessions, find the app's own ID first:** run `cx search-fields "<entity> id" --dataset spans`, one search per entity name, before any count query, then report the count by that ID next to the trace count, labelled ([data-model.md](references/data-model.md)).
6. **Resolve the exact (`applicationName`, `subsystemName`) pair** with `cx ai-center applications list` before scoping a query.
7. **Answer only what is asked.** Compose a minimal, scoped query, ground every number in a query or command result (compute every share, ratio and average in the query, never by hand), cite the `traceID` of every interaction you reference, and show names, not UUIDs. For a breakdown ("each model", "per application", "which users"), the answer table has exactly one row per value of the grouping dimension in scope (a row whose measured value is empty or 0 stays, shown empty or 0): **every** such row however many there are (never an "other" row, "and N more", a top-N cut the question did not ask for, or rows left only in a file), and **no** row outside the scope (a null or `unknown` value the definition drops, an evaluator of another class than the one asked). Write every value in full in its own row or cell (no patterns, ranges or shared "base set" shorthand). Mention anything left out in one sentence after the table, never as a row.
8. **One row per X (output contract).** When asked for each X, the answer table has exactly one row per X in scope, including X with a zero value; never summarize, group or fold rows into a sentence. For a GenAI span dimension (model, operation, provider), a missing value (`unknown`, `null`, a `firstNonNull` default) is not an X: filter it out, except the `unknown` model row data-model.md keeps so a cost, token or cache total adds up.
   Example: asked for each app, with apps A, B and C where C has 0, the answer table has three rows, A, B and C, with C showing 0.
9. **Read before the first query:** [data-model.md](references/data-model.md), [query-library.md](references/query-library.md) (how to compose and check a query) and the file for the question's topic (Which file to read), before the first data query or field search (`cx spans`, `cx metrics query`, `cx search-fields`, `cx metrics search`).
10. **Read-only work needs no permission.** Listing apps or evaluations, searching fields, sampling and querying are read-only: run them and answer with the numbers, without asking whether to proceed; only configuration changes need confirmation. Ask the user only when the question can be read two ways that this skill does not settle, and only after reading the files in rule 9: they settle units (spend is USD), entities and filters.
11. **A query part that fails is not zero:** fix it and rerun it, or say what is missing. Never drop an evaluator, slot or class from the answer because its query failed to compile. DataPrime grouping is one stage, `groupby <dimension> as <name> aggregate <fn> as <alias>`. A result with `bytesScannedLimitWarning` is partial: split the scan (query-library.md) or call the number partial, never final.
12. **The team's MCP servers are read from their server spans only**: an MCP server call is `tags['mcp.method.name']:string != null && tags['span.kind']:string == 'server'` on `source spans`, the server is `$l.serviceName`. Never use logs, metrics, client-side spans or the GenAI filter for them; users, clients, tools, methods, failures and latency are in [data-model.md](references/data-model.md) (MCP servers).
13. **Insight questions** ("according to the insights", a flagged rule, a threshold): read [insights.md](references/insights.md) before the first `cx ai-center insights` call. Answer with the card's own `output` values as they are (never recount its items, pool a share or check it from telemetry). Read the area where the topic lives: AI apps `ai-apps` (AI app rules only, never MCP rules in an AI apps answer); a coding agent or AI vendor product both `code-agents` and `compliance` (governance risks such as rate limits, environments, former or inactive members, automations and new or disabled models live in `compliance`), but a general list of one vendor's insights reports only that vendor's own dashboard rules; Claude Code or Cowork the `claude_products.*` rule over `claude_code*`. A rule is absent only after every area that could hold it was read, and a hidden or changed-threshold question needs an `--include-all` read of every area.

## Which file to read

| Question is about | Read |
| --- | --- |
| Where data lives, counting units, filters, attributes and their types, metric definitions, exact expressions (cost, tokens, user, model), message formats | [references/data-model.md](references/data-model.md) |
| The team's MCP servers: calls, end users, clients, tools, request methods, failures, latency | [references/data-model.md](references/data-model.md) (MCP servers) |
| Evaluations, guardrails, policies, issues, issue rate | [references/evaluations-and-guardrails.md](references/evaluations-and-guardrails.md) |
| Composing a query; recipes for reading conversations, listing traces, issue detection, tool names, agent chains | [references/query-library.md](references/query-library.md) |
| Sentiment, frustration, topics, hallucination, root cause, agent drift, walkthroughs, comparisons, model switch | [references/playbooks.md](references/playbooks.md) |
| Zero results, missing tags, configuration-only data, data that is not available | [references/troubleshooting.md](references/troubleshooting.md) |
| Insights: areas, dashboards, reading the insights response | [references/insights.md](references/insights.md) |
| Configuration: evaluation types and their settings, filters, coverage, custom policies, model pricing, rules for changing them | [references/configuration.md](references/configuration.md) |
| A cost analysis, activity and adoption, or sentiment report | Report templates, below |
| General DataPrime syntax and span fields | [references/dataprime-reference.md](references/dataprime-reference.md), [references/spans-querying.md](references/spans-querying.md) |

---

## Querying GenAI spans

Run the DataPrime you build from [references/query-library.md](references/query-library.md) with `cx spans`:

```bash
cx spans '<DataPrime query>' --start now-1d --end now -o json
```

- `cx spans` defaults to the **last 1 hour** (`--start now-1h`). Widen it (for example `--start now-1d`) when the question needs more history and the user has not given a window; for a comparison, run twice with different `--start` / `--end`.
- `cx spans` returns at most 200 rows by default (`--limit`). Raise it for a long listing; aggregations return one row per group.
- An aggregation over a busy app or a week of data can take several minutes. Run it in the foreground with a long command timeout and wait for the result; never move it to the background and answer before it returns.
- `-o json` for machine-readable output; `-p <profile>` to pick the team.
- `cx search-fields "<name or description>" --dataset spans` finds which field holds a value, an app name or the app's own ID; `-s value` searches by value content.
- `cx metrics search --name '<pattern>'` finds a ready-made counter for multi-day usage counts; use it only if it counts the exact unit asked about, and query it with `cx metrics query`.

**Shell quoting.** DataPrime uses single quotes for string literals, and the queries use `$d`, `$l` and `$m`. Either wrap the query in double quotes and escape every `$` (`\$d.traceID`, `\$l.applicationName`), or keep the query in a file and pass it with `cx spans "$(cat query.dp)"`, which needs no escaping:

```bash
cat > /tmp/q.dp <<'EOF'
source spans
| filter $l.applicationName == 'my-app' && $l.subsystemName == 'my-sub'
| filter (tags['gen_ai.system']:string != null || tags['gen_ai.provider.name']:string != null || tags['gen_ai.operation.name']:string != null) && !(['cursor-agent','codex_cli_rs','codex_exec','codex-app-server','github-copilot','copilot-chat','gemini-cli','qwen-code','claude-code','claude-code-desktop','claude-code-daemon','claude-platform','openclaw','clawdbot','openclaw-gateway','opencode','goose','hermes-agent','mistral-vibe','augment-cosmos'].arrayContains($l.serviceName)) && !(tags['mcp.method.name']:string != null && tags['span.kind']:string == 'server')
| aggregate distinct_count($d.traceID) as interactions
EOF
cx spans "$(cat /tmp/q.dp)" --start now-1d --end now -o json
```

The filter above is an example; take the current GenAI filter from [references/data-model.md](references/data-model.md).

## Insights

For insights or "anything I should look at?", run `cx ai-center insights --area <area> --limit 5 -o json` (area `ai-apps`, `ai-app-drilldown`, `ai-spm`, `code-agents` or `compliance`); add `--dashboard <name>` for one dashboard. Without `--limit`, `-o json` returns every item. `include_all` in the reference is the `--include-all` flag. [references/insights.md](references/insights.md) says which area and dashboard to use and how to read the result.

---

## Configuration commands

A UUID is only used internally to call a by-id or write command: resolve it yourself from the matching `list` command; never guess it or make the user paste one. Show the user names (application and subsystem, evaluation or policy name).

**Configuration details:** [references/configuration.md](references/configuration.md) has the evaluation types and their settings (the `config` of `evaluations create`), the filter rules, coverage, custom policies and model pricing. Read it before `evaluations list` with a filter or any write.

### Reads (run freely)

| Command | Purpose |
|---------|---------|
| `cx ai-center applications list` | AI app inventory and `guardrailsIntegrated` (guarded) status |
| `cx ai-center applications list --evaluation-type <TYPE>` | Only the apps that use those prebuilt types (repeatable; `--help` lists the values, `CUSTOM_EVALUATION` is not one) |
| `cx ai-center applications get <application-id>` | One app by UUID, as a list of one; take the `id` of the `applications list` item matching the target `applicationName` and `subsystemName`, never an ID from logs or spans |
| `cx ai-center evaluations list` | All prebuilt evaluations and the whole custom library, as `{prebuilt_evaluations: [...], custom_evaluations: [...]}` with `-o json` (text output prints two tables) |
| `cx ai-center evaluations list --application <app> --subsystem <sub>` | That app's configured evaluations and linked policies with their enabled state (pass both) |
| `cx ai-center evaluations list --evaluation-type <TYPE>` | One type, as the API enum (e.g. `PII`): a prebuilt type returns no custom policies, `CUSTOM_EVALUATION` returns only custom ones |
| `cx ai-center evaluations get <evaluation-id>` | One **prebuilt** evaluation by UUID, in the same shape as `evaluations list`; a custom policy has no by-id fetch, so list it and match by `id` in `custom_evaluations` |
| `cx ai-center coverage` | How many apps use each prebuilt evaluation type, as `{"counts": {<TYPE>: <app count>}}`; custom evaluations are not counted. To list the apps behind a count, use `applications list --evaluation-type <TYPE>` |
| `cx ai-center model-pricing get` | The team's custom model pricing, as `{ "pricing": { "id", "companyId", "prices": { … } } }` (`prices` is empty when none are set) |
| `cx ai-center insights --area <area>` | AI Center insights (see Insights) |

The two lists return every match; `--page-size` and `--page-offset` ask for one page instead. Model pricing needs the `ai-custom-model-pricing:Manage` permission: on a 403 do not retry, continue from the span price tags (they already include custom pricing), and name the missing permission only when the answer needs the configured price list.

Coverage counts configured evaluations, enabled or disabled; for the enabled ones use `evaluations list --evaluation-type <TYPE>` and count `isEnabled`.

### Writes (confirm first)

| Command | Purpose |
|---------|---------|
| `cx ai-center evaluations create --from-file eval.json` | Create (enable) an evaluation on an app |
| `cx ai-center evaluations update <evaluation-id> --from-file patch.json --application <app> --subsystem <sub> --evaluation-type <type>` | Partial update of a configured evaluation |
| `cx ai-center evaluations delete <evaluation-id> --application <app> --subsystem <sub> --evaluation-type <type>` | Remove an evaluation from its app |
| `cx ai-center custom-evaluations create --from-file policy.json` | Create a custom policy |
| `cx ai-center custom-evaluations update <evaluation-id> --from-file patch.json --policy-name <name>` | Partial update of a custom policy |
| `cx ai-center custom-evaluations add <evaluation-id> <application-id> --application <app> --subsystem <sub> --policy-name <name>` | Attach a custom policy to an app |
| `cx ai-center custom-evaluations remove <evaluation-id> <application-id> --application <app> --subsystem <sub> --policy-name <name>` | Detach a custom policy from an app (the policy survives and can be re-attached); this is how a policy is "removed" from an app |
| `cx ai-center model-pricing update --from-file change.json` | Change the listed models' prices; other models stay (team-wide, new data only) |
| `cx ai-center model-pricing remove --model <name> [--model <name> ...]` | Remove those models' overrides, so they go back to the default price; other models stay |

**Name the target on every update, delete, link and unlink** (`--application`, `--subsystem`, and `--evaluation-type`, the evaluation's `config` key such as `toxicity`, or `--policy-name`): nothing is written if the evaluation, app or policy is another one.

**How configuration.md maps to these commands.** It describes each write as a `request` with an `action`; here the action is the command, ids and the target's `application`, `subsystem`, `evaluation_type` and `policy_name` are arguments and flags, and the rest is the `--from-file` JSON (`-` reads stdin):
- `create`: the create fields at the top level of the file, in snake_case or camelCase. For `evaluations create`, `target` is **required** and must be uppercase (`PROMPT` or `RESPONSE`), and `isEnabled` defaults to `true`; for `custom-evaluations create`, `name`, `instructions` and `policyType` are required.
- `evaluations update` and `custom-evaluations update`: the file is the content of `updates` itself, in camelCase.
- `model-pricing update`: the file is the content of `prices` itself; `model-pricing remove`: one `--model` per name.

`model-pricing update` takes just the raw `model→price` map of the models to change, with no outer `prices` envelope. Each price object holds any of the four fields (USD per **one million** tokens):

```json
{
  "gpt-4o": {
    "inputPricePerMillionTokens": 2.5,
    "outputPricePerMillionTokens": 10,
    "cacheReadPricePerMillionTokens": 1.25,
    "cacheWritePricePerMillionTokens": 3.75
  }
}
```

`update` reads the current overrides, overwrites only the fields given for each listed model, and writes the full map back; other models and fields stay. A model with no override yet takes its missing fields from its default price; if it has no default, give all four fields or the command fails and writes nothing. It prints `{"result": ..., "filledFromDefaultPrice": {<model>: {<field>: <price>}}}`: tell the user which prices were filled in. `remove` fails and writes nothing if a name is not a current override (the error lists the current ones); removing the last model leaves no overrides. Model names are trimmed, and an empty name is rejected.

### Write safety

Before any write, describe the exact change to the user (what will be created, changed, linked or removed, on which app) and wait for their confirmation. Read the current state first (list the app's evaluations, or get the pricing) so the change is based on facts; for an update, show each changed field as `current → new`. The request to change something is not the confirmation, and one approval covers one change. A model with no pricing override has no readable current price: show only the new values and say the fields left out take the model's default price.

- Every write asks for interactive confirmation; `--yes` skips it. **Never pass `--yes` without the user's explicit approval** of that exact change.
- Inside an AI agent (Claude Code, Cursor, Codex and others), cx detects it and, instead of a prompt that would hang, stops with an error asking for the user's approval; after the user approves, rerun with `--yes`.
- `ai-center` is a **risky** command, so writes are also gated by `allow_risky_commands` in `~/.cx/config.toml`.
- `--read-only` (or `CX_READ_ONLY=1`) blocks every write, safe for exploration.

**No delete here (by design):** there is no command to delete a custom-evaluation policy or an AI application, and no whole-map pricing delete; the AI v3 API has those endpoints but `cx ai-center` does not expose them. To drop a model's pricing override, use `model-pricing remove --model <name>`.

---

## Common workflows

### Guardrail gaps
```bash
cx ai-center applications list -o json | jq '[.[] | select(.guardrailsIntegrated==false)]'
```

### Enable an evaluation on an app (write, confirm first)
```bash
# 1. Describe the change to the user; 2. get approval; 3. then:
cx ai-center evaluations create --from-file eval.json --yes
# eval.json: { "application": "...", "subsystem": "...", "target": "PROMPT", "config": { "<type>": {...} }, "isEnabled": true }
```

### Read the actual conversations
1. `cx ai-center applications list` to get the exact app pair.
2. Step 1 of the capped sample in [references/query-library.md](references/query-library.md) with `cx spans` to get at most 100 trace IDs.
3. The transcript extraction query for the app's convention over those IDs, then follow [references/playbooks.md](references/playbooks.md).

## Answering guidelines

- Prefer reading real messages for content, quality and sentiment; cite traceIDs.
- Back findings with evidence (quoted messages, traceIDs, concrete counts; a trend is an insight, not evidence) and suggest next steps.
- Build the query from the building blocks in [data-model.md](references/data-model.md) and [query-library.md](references/query-library.md), or follow the closest approach in [playbooks.md](references/playbooks.md); inject the user's parameters.
- **Answer only what is asked; query only what is asked.** Keep only the aggregations asked for. For a single-metric question, run a minimal query with just that aggregation and report only that result.
- Ground every number in a query or command result; respect provider cache semantics.

## Report templates

When the user asks for one of these reports on an AI application, open its reference and follow it:

| Report | Reference |
|---|---|
| Cost analysis | [cost-analysis.md](references/cost-analysis.md) |
| Activity & adoption | [activity-adoption.md](references/activity-adoption.md) |
| Sentiment | [sentiment-analysis.md](references/sentiment-analysis.md) |

When several reports are requested, write them one after another, each under its own heading.

Time range: use the range in the request; if it has none, use the last 7 days. Every number in the report is for that range.

Shared rules for every report (each reference adds only its own):
- **Scope** = the application the user names (its `application` + `subsystem`, from `cx ai-center applications list`); the references call it the current application. Never hardcode an app name.
- **Comparison** = the previous period of the same length (`[from − length, from)`). Show the change for every headline number; "WoW" and "vs last week" in the references mean this period.
- **Conversation unit**: pick once and keep it: `gen_ai.conversation.id` when the app records it; otherwise the app's own conversation or session ID, found as rule 5 says; otherwise `traceID`. Label the report with the matching noun ("conversations", "sessions" or "traces").
- **User** = the end-user expression in [data-model.md](references/data-model.md). When it's an email, also segment by **company domain** (the label before the TLD: `a@example.com` → `example`).
- **Evidence:** every issue or expensive item gets its best-available id.
- **Output contract:** deliver findings about the app, **not methodology**: no tag/field names, query syntax or storage tiers. Action items must be high-confidence: no filler, no false positives.

Get the app's insights with `cx ai-center insights` before writing the report. For the sentiment report, also run its guardrail-blocked prompts query and its evaluation count before writing it.

In a report, count AI spans and errors with the GenAI plus guardrails filter: an AI span includes guardrail (Guardrails SDK) spans, and the error rate is errored AI spans / all AI spans over the same set ([data-model.md](references/data-model.md)).

End a report with the last Action Item: no closing questions or offers.

Report formatting:
- Start each report subsection with a chart of its data when a visualization tool is available, else with a table.
- Add an emoji to the report title and to each subsection title.
- Use emojis in tables only when they emphasize the data or the conclusion better: at most one column, one emoji per row.

In a report, leave out anything you couldn't check or compute: no "I did not…", access errors, or how you queried the data. The "not flagging" note in Action Items lists levers or issues you looked at and decided against, with the reason. Keep data caveats that change how a number reads (e.g. an ID tagged only since a date), stated as facts about the data. A number that comes from reading transcripts (a dissatisfaction %, topic shares) always carries its sample, per the matched-vs-read rule above: "N of M interactions read".

---

## Related skills

- `cx-telemetry-querying`: general logs, spans, metrics and DataPrime querying (the engine behind the `cx spans` queries used here).
- `cx-coding-agents`: AI coding assistants.
- `cx-olly`: the conversational AI assistant (`cx olly ask`).
