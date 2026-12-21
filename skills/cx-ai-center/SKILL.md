---
name: cx-ai-center
description: >
  Use this skill for any question or action about the user's AI/GenAI applications or agents —
  their behavior, prompts/responses, quality, hallucinations, guardrails, security, cost/tokens,
  tool calls, interactions (distinct traces) of an application, MCP server calls,
  errors, evaluations/policies, model pricing, or configuration — including comparing or tracking
  agents over time. It covers both analyzing AI telemetry (GenAI spans) and managing AI Center
  config via the `cx ai-center` commands.
metadata:
  version: "0.1.0"
---

# AI Center Skill

## When to use

Questions or actions about the user's own GenAI applications and agents in AI Center: interactions, prompts and responses, quality, hallucinations, sentiment, evaluations, guardrails, tokens, cost, latency, errors, comparing apps or periods, and managing applications, evaluations and policies, policy-to-app links and model pricing. Not for AI coding assistants (the `cx-coding-agents` skill).

Two sources, matched to the question:

- **Configuration** (`cx ai-center` commands): the AI application inventory, configured evaluations and policies, coverage, custom evaluations and model pricing. None of this lives in spans.
- **Telemetry** (GenAI spans, queried with `cx spans '<DataPrime>'`): what users asked, how the model answered, cost, tokens, latency, errors, tool calls, and evaluation and guardrail verdicts.

*"Which apps lack guardrails"* is configuration; *"what are users asking my chatbot"* is telemetry. Some questions need both, for example *"is my chatbot's PII policy catching PII?"* (is the policy enabled, plus the PII verdicts and the messages).

## Rules that always apply

1. **Apply the GenAI filter on every query** ([data-model.md](references/data-model.md)). Only root cause pulls the whole trace. AI-span metrics (span counts, error rate, time to response, guardrail actions, issues) use the GenAI plus guardrails filter, because an AI span includes guardrail spans.
2. **For content questions read the conversations**, not only the verdict tags. For everything else compute from tags and aggregations.
3. **150-trace read cap:** read at most 150 traces or conversations per question (100 by default) and report matched vs read ("312 interactions matched; I read 100"). Never sample an exact metric or a named target.
4. **Scope before you scan:** indexed fields and a tight time window first; discover an unknown field with one cheap `cx search-fields` call or a `limit 5` sample.
5. **To count interactions, conversations or sessions, find the app's own ID first** (`cx search-fields "interaction id" --dataset spans`, one search per entity name), then report the count by that ID next to the trace count, labelled ([data-model.md](references/data-model.md)).
6. **Resolve the exact (`applicationName`, `subsystemName`) pair** with `cx ai-center applications list` before scoping a query.
7. **Answer only what is asked.** Compose a minimal, scoped query, ground every number in a query or command result, cite the `traceID` of every interaction you reference, and show names, not UUIDs. For a breakdown ("each model", "per application", "which users"), the answer table has exactly one row per value of the grouping dimension in scope (a row whose measured value is empty or 0 stays, shown empty or 0): **every** such row however many there are (never an "other" row, "and N more", a top-N cut the question did not ask for, or rows left only in a file), and **no** row outside the scope (a null or `unknown` value the definition drops, an evaluator of another class than the one asked). Write every value in full in its own row or cell (no patterns, ranges or shared "base set" shorthand). Mention anything left out in one sentence after the table, never as a row.
8. **Confirm before writes.** Describe the operation, get the user's approval, then run it with `--yes` (see Destructive Operation Safety).
9. **One row per X (output contract).** When asked for each X, the answer table has exactly one row per X in scope, including X with a zero value; never summarize, group or fold rows into a sentence.
   Example: asked for each app, with apps A, B and C where C has 0, the answer table has three rows, A, B and C, with C showing 0.

## Which file to read

| Question is about | Read |
| --- | --- |
| Where data lives, counting units, filters, attributes and their types, metric definitions, exact expressions (cost, tokens, user, model), message formats | [references/data-model.md](references/data-model.md) |
| Evaluations, guardrails, policies, issues, issue rate | [references/evaluations-and-guardrails.md](references/evaluations-and-guardrails.md) |
| Composing a query; recipes for reading conversations, listing traces, issue detection, tool names, agent chains | [references/query-library.md](references/query-library.md) |
| Sentiment, frustration, topics, hallucination, root cause, agent drift, walkthroughs, comparisons, model switch | [references/playbooks.md](references/playbooks.md) |
| Zero results, missing tags, configuration-only data, data that is not available | [references/troubleshooting.md](references/troubleshooting.md) |
| Insights: areas, dashboards, reading the insights response | [references/insights.md](references/insights.md) |
| Configuration: evaluation types and their settings, filters, coverage, custom policies, model pricing, rules for changing them | [references/configuration.md](references/configuration.md) |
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
- `cx search-fields "<name or description>" --dataset spans` finds which field holds a value or an app name; `-s value` searches by value content.

**Shell quoting.** DataPrime uses single quotes for string literals, and the queries use `$d`, `$l` and `$m`. Either wrap the query in double quotes and escape every `$` (`\$d.traceID`, `\$l.applicationName`), or keep the query in a file and pass it with `cx spans "$(cat query.dp)"`, which needs no escaping:

```bash
cat > /tmp/q.dp <<'EOF'
source spans
| filter $l.applicationName == 'my-app' && $l.subsystemName == 'my-sub'
| filter (tags['gen_ai.system']:string != null || tags['gen_ai.provider.name']:string != null) && tags['mcp.method.name']:string == null && !(['cursor-agent','codex_cli_rs','codex_exec','codex-app-server','github-copilot','copilot-chat','gemini-cli','qwen-code','claude-code','claude-code-desktop','openclaw','clawdbot','openclaw-gateway','opencode','goose','hermes-agent','mistral-vibe','augment-cosmos'].arrayContains($l.serviceName))
| aggregate distinct_count($d.traceID) as interactions
EOF
cx spans "$(cat /tmp/q.dp)" --start now-1d --end now -o json
```

## Insights

For insights or "anything I should look at?", run `cx ai-center insights --area <area> -o json` (area `ai-apps`, `ai-app-drilldown`, `ai-spm`, `code-agents` or `compliance`). [references/insights.md](references/insights.md) says which area and dashboard to use and how to read the result.

---

## Destructive Operation Safety

All write operations (`create`, `update`, `delete`, `add`, `remove`)
require interactive confirmation. `ai-center` is a **risky** command, so writes are also
gated by `allow_risky_commands` in `~/.cx/config.toml`. To skip the prompt in scripts, pass
`--yes`.

**IMPORTANT: NEVER pass `--yes` without explicit user approval.** Before executing any write:
1. Describe the exact operation to the user (what will be created/modified/deleted/linked).
2. Wait for the user to confirm.
3. Only then execute with `--yes`.

Read operations (`list`, `get`, `coverage`, `model-pricing get`) do
not require confirmation and can be run freely.

### Read-Only Mode
Use `--read-only` (or `CX_READ_ONLY=1`) to block every write at the CLI level, safe for
exploration.

### Agent Mode
When running inside an AI agent (Claude Code, Cursor, Codex, and others), cx detects it and, instead of
showing a confirmation prompt that would hang forever (no human is there to type y/n), stops
immediately with an error telling you to get the user's approval, then re-run with `--yes`.

### No delete commands (by design)
The CLI intentionally exposes **no delete** for custom-evaluation policies, AI applications, or
the whole model-pricing map, even though the AI v3 API has those delete endpoints, `cx ai-center`
does not surface them.
- **Custom-evaluation policy:** can't be deleted; to take it off an app, detach with
  `custom-evaluations remove` (the policy object survives and can be re-attached).
- **Model pricing:** no whole-map delete. It's **team-wide** (not per-app). `model-pricing update`
  changes only the models in its file, and `model-pricing remove --model <name>` drops single
  models; every other model keeps its override.


---

## CLI Commands

**Show names to the user; use UUIDs only internally.** When presenting results, refer to apps
and evaluations by their human names (application/subsystem, evaluation name), not raw UUIDs.
The UUID is only needed to *call* a by-id or write command; resolve it yourself from the
matching `list` command (never guess or make the user paste a UUID).

**Configuration details:** [references/configuration.md](references/configuration.md) has the evaluation types and their settings (the `config` of `evaluations create`), the filter rules, custom policies and model pricing. Custom policies change with `cx ai-center custom-evaluations create`, `update`, `add` and `remove`, and pricing with `cx ai-center model-pricing update` and `remove`.

### Applications (inventory + guarded status)

| Command | Purpose |
|---------|---------|
| `cx ai-center applications list` | List AI apps incl. `guardrailsIntegrated` (guarded) status |
| `cx ai-center applications list --evaluation-type <TYPE>` | Filter to apps using a prebuilt eval type (repeatable; `--help` lists the values, `CUSTOM_EVALUATION` is not one) |
| `cx ai-center applications list --page-size <N> --page-offset <N>` | Paginate |
| `cx ai-center applications get <application-id>` | One application by UUID |

### Evaluations (configured policies on apps)

`evaluations list` returns prebuilt **and** custom evaluations: with `-o json` it is
`{prebuilt_evaluations: [...], custom_evaluations: [...]}`; text output prints two tables.

| Command | Purpose |
|---------|---------|
| `cx ai-center evaluations list` | All prebuilt evaluations + every custom policy |
| `cx ai-center evaluations list --application <app> --subsystem <sub>` | One app's prebuilt evaluations + the custom policies linked to it (pass both) |
| `cx ai-center evaluations list --evaluation-type <TYPE>` | Filter by type: `<TYPE>` is one of the API enum values `--help` lists (e.g. `PII`, `TOXICITY`, `PROMPT_INJECTION`; the keys from `coverage`), uppercase only. A prebuilt type returns no custom policies; `CUSTOM_EVALUATION` returns only custom ones |
| `cx ai-center evaluations get <evaluation-id>` | One evaluation by UUID |
| `cx ai-center evaluations create --from-file eval.json` | Create/enable an evaluation *(write)* |
| `cx ai-center evaluations update <evaluation-id> --from-file patch.json` | Partial update *(write)* |
| `cx ai-center evaluations delete <evaluation-id>` | Remove an evaluation from its app *(write)* |

### Custom evaluations (policies) & application links

List them with `evaluations list` (above).

| Command | Purpose |
|---------|---------|
| `cx ai-center custom-evaluations create --from-file policy.json` | Create a custom policy *(write)* |
| `cx ai-center custom-evaluations update <id> --from-file patch.json` | Partial update *(write)* |
| `cx ai-center custom-evaluations add <evaluation-id> <application-id>` | Attach a policy to an app *(write)* |
| `cx ai-center custom-evaluations remove <evaluation-id> <application-id>` | Detach (reversible) *(write)* |

> **By-id is prebuilt-only.** `evaluations get <id>` fetches a **prebuilt/configured** evaluation.
> Custom policies have **no** get-by-id: find one in `custom_evaluations` of `evaluations list`
> (optionally `--evaluation-type CUSTOM_EVALUATION` or scoped to an app) and match by `id`/name.

### Coverage & model pricing

| Command | Purpose |
|---------|---------|
| `cx ai-center coverage` | Map of each evaluation type to the number of apps using it (coverage / gap analysis) |
| `cx ai-center model-pricing get` | Team's custom per-model pricing overrides |
| `cx ai-center model-pricing update --from-file change.json` | Change the listed models' prices; other models stay (team-wide, new data only) *(write)* |
| `cx ai-center model-pricing remove --model <name> [--model <name> ...]` | Remove those models' overrides; other models stay *(write)* |

The `--from-file` bodies for `evaluations` and `custom-evaluations` match the AI v3 API
shape verbatim; use `-` to read JSON from stdin. For `evaluations create`, `target` is
**required** and must be uppercase (`PROMPT` or `RESPONSE`); for `custom-evaluations create`,
`name`, `instructions`, and `policyType` are required. **Exception:** `model-pricing update` takes
just the raw `model→price` map of the models to change, with no outer `prices` envelope. Each
price object holds any of the four fields (USD per **one million** tokens):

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

`update` reads the current overrides, overwrites only the fields given for each listed model, and
writes the full map back; other models and fields stay. A model with no override yet takes its
missing fields from its default price; if it has no default, give all four fields or the command
fails and writes nothing. `remove` fails and writes nothing if a name is not a current override
(the error lists the current ones); removing the last model leaves no overrides.
`model-pricing get` returns the wrapper `{ "pricing": { "id", "companyId", "prices": { … } } }` — the
per-model overrides live under `prices` (empty when none are set).

---

## Common workflows

### Inventory & guardrail gaps
```bash
# Which apps are NOT guarded?
cx ai-center applications list -o json | jq '[.[] | select(.guardrailsIntegrated==false)]'
```

### Configured policies for one app
```bash
cx ai-center evaluations list --application <app> --subsystem <sub>
```

### Enable a policy on an app (write, confirm first!)
```bash
# 1. Describe to the user; 2. get approval; 3. then:
cx ai-center evaluations create --from-file eval.json --yes
# eval.json: { "application": "...", "subsystem": "...", "target": "PROMPT", "config": { "<type>": {...} }, "isEnabled": true }
# `target` is REQUIRED and must be UPPERCASE: "PROMPT" or "RESPONSE" (the API rejects lowercase / a missing target).
```

### Read the actual conversations (telemetry, not config)
1. `cx ai-center applications list` to get the exact app pair.
2. Step 1 of the capped sample in [references/query-library.md](references/query-library.md) with `cx spans` to get at most 100 trace IDs.
3. The transcript extraction query for the app's convention over those IDs, then follow [references/playbooks.md](references/playbooks.md).

---

## Related Skills

- `cx-telemetry-querying`: general logs/spans/metrics/DataPrime querying (the engine behind
  the `cx spans` queries used here).
- `cx-olly`: the conversational AI assistant (`cx olly ask`).
