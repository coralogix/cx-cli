---
name: coralogix-docs
description: |
  Search and read official Coralogix platform documentation using **`cx docs search`** and **`cx docs fetch`**.
  Use when the user asks how Coralogix features work, how to configure or use the UI, set up integrations
  (OpenTelemetry, agents, collectors, webhooks), manage API keys, explore spans/traces/logs in the product,
  configure alerts/SLOs/dashboards, or needs authoritative product docs — not live tenant telemetry.
metadata:
  version: "0.2.0"
---

# Coralogix docs (`cx docs search`, `cx docs fetch`)

These commands read **official Coralogix product documentation** from [coralogix.com/docs](https://coralogix.com/docs). They answer **how the platform works** and **how to configure or use it**. They do **not** query your tenant's logs, spans, metrics, or alerts.

No Coralogix API key is required.

## CLI commands

| Command | Purpose |
|---------|---------|
| `cx docs search <query>` | Find doc pages by keywords. Searches page titles, descriptions and section text. |
| `cx docs fetch <suffix>` | Download one whole page as markdown. Pass the suffix from search. |

### Flags

| Flag | Commands | Description |
|------|----------|-------------|
| `--limit` | `search` | Max results, 1–20 (default 5) |
| `-o json` / `-o toon` | both | Machine-readable output |

### Examples

```bash
cx docs search "explore spans"
cx docs search "Slack alert notifications" --limit 10
cx docs search "API keys" -o json
cx docs fetch user-guides/data_exploration/spans
```

Each hit has a `rank`, the page's `title`, up to two matching `sections` (`title` and `anchor`), the `suffix` to fetch and a `description`.

## When to use these commands

Use **`cx docs search`** + **`cx docs fetch`** when the user wants:

| Topic | Example questions |
|-------|-------------------|
| **UI / workflows** | "How do I view spans in Coralogix?", "Where is Explore spans?" |
| **Ingestion & integrations** | OpenTelemetry setup, agent/collector config, Send Your Data API keys |
| **Platform features** | Alerts, SLOs, dashboards, enrichments, parsing rules, retention |
| **Concepts & architecture** | How tracing works, trace-log correlation, data model |
| **Account & access** | API keys, SSO, roles, regions |

**Prefer these commands over guessing** when the answer depends on current Coralogix product behavior or UI navigation.

## When **not** to use these commands

| User need | Use instead |
|-----------|-------------|
| **Query live logs** | `cx logs` — [cx-telemetry-querying](../cx-telemetry-querying/SKILL.md) |
| **Query live spans/traces** | `cx spans` — [cx-telemetry-querying](../cx-telemetry-querying/SKILL.md) |
| **DataPrime syntax / commands** | `cx dataprime list` / `cx dataprime show` — [cx-telemetry-querying](../cx-telemetry-querying/SKILL.md) |
| **Alerts & cases in the tenant** | `cx alerts`, `cx cases` — [cx-alerts](../cx-alerts/SKILL.md), [cx-cases](../cx-cases/SKILL.md) |
| **Metrics (PromQL)** | `cx metrics` — [cx-telemetry-querying](../cx-telemetry-querying/SKILL.md) |
| **Discover field paths in tenant data** | `cx search-fields` |

## Standard workflow

1. **`cx docs search`** with 2–4 keywords for what you need to find out. Don't paste the user's question.
2. Pick the most relevant hit.
3. **`cx docs fetch`** on its suffix. It returns the whole page.
4. Answer from the fetched content. Fetch additional pages only when needed.

```
User: "My metric alert resolves too early, because the data arrives late. What can I do?"

1. cx docs search "metric alert delay"
2. cx docs fetch user-guides/alerting/custom-evaluation-delay
3. Answer: raise the alert's custom evaluation delay
```

## Tips

### `cx docs search`

- Search with **2–4 keywords**, not full sentences.
- Whole words match, ignoring case: no stemming, no typo tolerance, no synonyms. Spell names out: `OpenTelemetry`, not `OTel`.
- API reference pages (`api-reference/`) rank last unless the query has an API word such as `api`, `endpoint` or `curl`.
- When the first hits don't fit, search again in other words, or increase `--limit`.
- Results use **path suffixes** under `/docs/` (not full URLs) — pass them directly to **`cx docs fetch`**.

### `cx docs fetch`

- Pass the **suffix** from **`cx docs search`** (e.g. `user-guides/data_exploration/spans`).
- **`cx docs fetch` one page at a time** — pick the best match first.
- To follow a `https://coralogix.com/docs/` link inside a fetched page, pass it to **`cx docs fetch`** as is.

## Troubleshooting

| Problem | Action |
|---------|--------|
| **No search matches** | None of the words are in the docs. Check the spelling, spell out acronyms, or use another word for the same thing. |
| **Fetched page is too narrow** | Search for the parent topic or run a second search with related terms. |
| **User wants their actual data** | Switch to `cx logs`, `cx spans`, `cx metrics`, or alerts — docs describe the product, not tenant contents. |

## Related

- **Telemetry queries:** [cx-telemetry-querying](../cx-telemetry-querying/SKILL.md)
- **Alerts:** [cx-alerts](../cx-alerts/SKILL.md)
- **Dashboards:** [cx-dashboards](../cx-dashboards/SKILL.md)
