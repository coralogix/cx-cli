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
| `cx docs search <query>` | Find doc pages for a question or keywords. Searches page titles, descriptions and section text. |
| `cx docs fetch <suffix>` | Download one whole page as markdown. Pass the suffix from search; `suffix#anchor` is also accepted. |

### Flags

| Flag | Commands | Description |
|------|----------|-------------|
| `--limit` | `search` | Max results, 1–20 (default 5) |
| `-o json` / `-o toon` | both | Machine-readable output |

### Examples

```bash
cx docs search "explore spans"
cx docs search "how do I send alert notifications to Slack?" --limit 10
cx docs search "team keys" -o json
cx docs fetch user-guides/data_exploration/spans
```

`cx docs search --help` shows the format of a hit line. Each hit names the page and up to two of its sections, each with its `#anchor`. In `-o json`, each hit has `rank`, `title`, `suffix`, `sections` (a list of `{title, anchor}`, empty when none) and `description` (null when absent).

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

1. **`cx docs search`** with the user's question in plain words, or with keywords.
2. Pick the most relevant hit. Its sections (after `›`, up to two) are where to start reading.
3. **`cx docs fetch`** on that hit's suffix. It returns the whole page; read under the sections' headings. A section can match on a single word, so when neither answers, check the page's other headings.
4. Answer from the fetched content. Fetch additional pages only when needed.

```
User: "How do I view spans in Explore?"

1. cx docs search "how do I view spans in Explore?"
2. cx docs fetch user-guides/data_exploration/spans
3. Summarize: Explore → spans dataset → Spans/Traces/Flows tabs → drilldown
```

## Tips

### `cx docs search`

- Plain-words questions work, and so do keywords.
- Whole words match, ignoring case and punctuation: no stemming, no typo tolerance, no synonyms. Common words (`how`, `the`, `my`) are ignored. Use the words the docs use: `OpenTelemetry`, not `OTel`.
- A section such as "What you need" or "Related resources" only says where the words matched; the page itself is still the answer.
- API reference pages (`api-reference/`) rank last unless the query has an API word: `api`, `apis`, `endpoint(s)`, `curl`, `http(s)`, `bearer`, `payload`, `request body`, `grpc`, `openapi`, or a 4xx/5xx status code. The phrase "API key" does not count as one. Other API pages, such as `developer-portal/apis/`, are not moved.
- Increase `--limit` when the first hits are ambiguous.
- Results use **path suffixes** under `/docs/` (not full URLs) — pass them directly to **`cx docs fetch`**.

### `cx docs fetch`

- Pass the **suffix** from **`cx docs search`** (e.g. `user-guides/data_exploration/spans`, or `user-guides/data_exploration/spans/explore-spans#step-1-open-explore`). It returns the whole page. Full URLs are rejected.
- **`cx docs fetch` one page at a time** — pick the best match first.
- Links inside a fetched page are full URLs. Drop the `https://coralogix.com/docs/` prefix to fetch one.

## Troubleshooting

| Problem | Action |
|---------|--------|
| **No search matches** | Matching uses whole words and ignores common words, with no typo tolerance: `"kubernets"` finds nothing, `"kubernetes"` does. Try other words, such as the feature's name in the docs. |
| **Fetched page is too narrow** | Search for the parent topic or run a second search with related terms. |
| **User wants their actual data** | Switch to `cx logs`, `cx spans`, `cx metrics`, or alerts — docs describe the product, not tenant contents. |

## Related

- **Telemetry queries:** [cx-telemetry-querying](../cx-telemetry-querying/SKILL.md)
- **Alerts:** [cx-alerts](../cx-alerts/SKILL.md)
- **Dashboards:** [cx-dashboards](../cx-dashboards/SKILL.md)
