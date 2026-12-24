---
name: cx-telemetry-querying
description: |
  Use this skill for any question involving telemetry data: "investigate an issue",
  "debug a problem", "find out why something is slow", "check error rates",
  "analyze user behavior", "understand a production incident",
  "query telemetry data", "look at logs", "search logs", "find errors",
  "find stack traces", "de-minify a stack trace", "map a RUM error to source code", "filter by severity",
  "check traces", "examine spans", "investigate request latency",
  "debug service-to-service calls", "look up a trace ID",
  "analyze RUM data", "query rum.events", "check frontend performance", "frontend errors",
  "Core Web Vitals", "JavaScript exceptions",
  "query metrics", "check CPU usage", "run a PromQL query",
  "check error rate", "look up a metric", "check memory usage",
  "how do I write a DataPrime query", "DataPrime syntax",
  or wants to answer questions using observability data from logs, metrics, traces, RUM, or APM.
metadata:
  version: "0.2.2"
---

# Telemetry Querying Skill

Use this skill as the entry point for any investigation, debugging, or data question that may be answered from telemetry data. It helps you decide **where** the relevant signal lives (metrics, logs, traces, RUM) and tells you **which reference files to load** before querying.

## Loading References

Before querying, load the reference files for the chosen pillar:

| Pillar | Load these files |
|---|---|
| Logs | `references/dataprime-reference.md` + `references/logs-querying.md` |
| Spans / Traces | `references/dataprime-reference.md` + `references/spans-querying.md` |
| Metrics | `references/promql-guidelines.md` + `references/metrics-querying.md` |
| RUM (frontend) | `references/dataprime-reference.md` + `references/rum-querying.md` + `references/rum-fields.md` |
| DataPrime syntax only | `references/dataprime-reference.md` |

**RUM hard rule:** always query RUM with `cx dataprime query --source rum.events` first (fields directly under `$d.*`), even if you haven't loaded the reference files. Only if that returns no rows (after widening the range) fall back to legacy RUM logs: `cx logs` with `$l.subsystemname == 'cx_rum'` and fields under `$d.cx_rum.*`. Say which source the answer came from.

---

## Safety

All query commands (`cx logs`, `cx spans`, `cx metrics`, `cx dataprime`, `cx search-fields`, `cx datasets`) are read-only and work in `--read-only` mode. They never modify data and can be run freely without `--yes`.

---

## Quick Routing Guide

Use this table for obvious cases where one pillar is the clear first choice:

| Question Type | First Choice | Fallback |
|---|---|---|
| UI behavior, page load, frontend errors | RUM | Traces (if backend-related) |
| Endpoint latency, throughput, error rates | Metrics | Traces (for per-request detail) |
| Service-to-service dependencies, request flow | Traces | Logs (for debug output) |
| Specific error messages, stack traces | Logs | Traces (for request context) |
| Infrastructure health (CPU, memory, disk) | Metrics | - |
| Business events (purchases, signups) | Depends - see Discovery Workflow | - |

For **ambiguous questions** (e.g., "How much money did users spend last week?"), the signal could live in any pillar. Follow the Discovery Workflow below.

---

## Discovery Workflow

When the answer could reside in multiple pillars, run discovery in parallel to find the best source.

### Step 1: Search Metrics

Check if a relevant metric exists:

```bash
cx metrics search --name '*transaction*'
cx metrics search --name '*payment*'
cx metrics search --name '*revenue*'
cx metrics search --description "total purchase amount"
```

If a matching metric is found, load `references/promql-guidelines.md` + `references/metrics-querying.md` and continue.

### Step 2: Search Log and Span Fields

Use semantic field search to find relevant DataPrime paths:

```bash
cx search-fields "transaction amount" --dataset logs
cx search-fields "payment total" --dataset spans
cx search-fields "purchase value" --dataset logs --limit 10
```

If you know a concrete value that should appear in the data but don't know which field holds it, use value search instead. It returns the matching field keys alongside sample values, which also lets you infer the field's type (string, numeric, enum, etc.):

```bash
cx search-fields "payment_failed" -s value --dataset logs
cx search-fields "grpc.status.UNAVAILABLE" -s value --dataset spans
cx search-fields "eu-west-1" -s value --dataset all
```

When you know part of a field's name, list the fields a dataset actually has with `cx datasets fields`. It works on any dataset (`--dataset logs`, `--dataset spans`, `--dataset system/engine.queries`) and returns each field as a DataPrime keypath with its types, ready to paste into a query. Then check real values with `cx datasets field-values` before writing a filter:

```bash
cx datasets fields --contains amount --start now-24h
cx datasets fields --prefix '$d.kubernetes' --dataset spans
cx datasets fields --prefix '$l' --prefix '$m'
cx datasets field-values '$d.payment.status' --label-filter applicationName=checkout
```

Repeating `--exact`, `--prefix` or `--contains` means any of the values; different flags must all hold. Some combinations are rejected with an error that names the problem; split them into separate searches. The time range is at most 7 days.

Use `cx search-fields` to find fields by meaning or by a value they hold; use `cx datasets fields` to find them by name.

**Requirements:** `cx search-fields` and `cx datasets` need a Coralogix API key or OAuth on the active profile. If credentials are missing, prompt the user to run `cx profiles add <name>`.

If matching fields are found:
- For **logs**: load `references/dataprime-reference.md` + `references/logs-querying.md`
- For **spans**: load `references/dataprime-reference.md` + `references/spans-querying.md`

### Step 3: Search the Codebase

When discovery results are ambiguous or you need to validate what a metric/field actually represents, search the codebase:

- Look for metric registration code (e.g., `prometheus.NewCounter`, `metrics.record`)
- Look for log statements that emit the field (e.g., `logger.info("transaction", ...)`)
- Look for span attributes (e.g., `span.setAttribute("purchase.amount", ...)`)

This confirms the semantic meaning and helps you choose the right pillar.

### Step 4: Choose and Query

Based on discovery results, pick the pillar with the clearest signal, load its reference files (see [Loading References](#loading-references)), then query.

Keep the time range of one log or span query to 7 days or less. For a longer range, split it into consecutive windows of 7 days or less and run them one at a time.

- **Safe to combine:** plain row queries (`filter`, `choose`), `count()`, `sum()`, `min()`, `max()`, and `groupby` with those aggregates, when the query has no `limit`. Concatenate the rows, add the counts and sums per group, and take the min of the mins and the max of the maxes.
- **A `limit` applies to each window, not to the whole range.** For a plain row query, run the windows newest first, stop once you have enough rows, and cut the combined rows to the limit yourself. Never add up an aggregate that was computed after a `limit`, such as `limit 10 | count()`: each window would report up to 10 and the total would be wrong.
- **Not safe to combine:** `avg()`, `percentile()`, `median()`, `stddev()`, `variance()`, `distinct_count()`, `approx_count_distinct()`, `top`, and any query that sorts and then takes a limit. An average of per-window averages is wrong, the same value can appear in several windows, and the top N of each window is not the top N overall. For these, narrow the range with a tighter filter, or run one window and tell the user the answer covers only that window.

Narrow the range first when the question allows it.

### Step 5: Show the Evidence

Before you write the answer, draw the 2 or 3 main findings: run the query that proves each one again with `cx … -o visualize`, so the user sees the chart (see [Show it to the user](#show-it-to-the-user)). Draw a chart for a finding, not for each query. To read numbers yourself, use `-o toon`, not `-o json` and a script.

---

## Fallback and Pivoting

**If your initial route yields no results, pivot to another pillar.**

Example pivot paths:
- Metrics empty → try traces (per-request data) or logs (event records)
- Logs empty → try traces (structured span attributes) or metrics (aggregated counters)
- Traces empty → try logs (text-based debug output)

Do not stop after one failed attempt. Try at least two pillars before concluding the data does not exist.

---

## CLI Commands Reference

| Command | Purpose | When to Use |
|---|---|---|
| `cx schema` | Output the full command tree as JSON | Discover all available commands and their flags |
| `cx metrics search --name <pattern>` | Find metrics by name | First step for metrics discovery |
| `cx metrics search --description <text>` | Semantic metric search | When you know what you want but not the name |
| `cx search-fields "<text>" --dataset logs` | Find log fields by description | Discovery for log-based questions |
| `cx search-fields "<text>" --dataset spans` | Find span fields by description | Discovery for trace-based questions |
| `cx search-fields "<value>" -s value --dataset logs` | Find log fields that contain a known value | When you know a value but not which log field holds it — also reveals field type from the returned values |
| `cx search-fields "<value>" -s value --dataset spans` | Find span fields that contain a known value | When you know a value but not which span attribute holds it |
| `cx search-fields "<value>" -s value --dataset all` | Same, across logs and spans | When you want to search across both logs and spans at once |
| `cx datasets fields --contains <text>` | List a dataset's fields by name, with their DataPrime types | When you know part of the field name, or for datasets other than logs and spans |
| `cx datasets field-values '<keypath>'` | Show sample values of one field | Before filtering on a field, to see its real values and spelling |
| `cx spans "filter $l.serviceName == '<service>'" --limit 10` | Search spans by service | When investigating a specific service |
| `cx dataprime list` | List DataPrime commands/functions | When building log or span queries |
| `cx dashboards search "<description>"` | Find existing dashboards by natural-language description | Before creating a new dashboard — check if one already exists |
| `cx dashboards query-search --description "<text>"` | Find dashboard widgets whose queries cover a topic | Discover how a topic is already being monitored |
| `cx dashboards query-search --field "<field-path>"` | Find widgets that reference a specific field | Reuse existing PromQL/DataPrime patterns for a known field |

---

## Examples

### Example 1: Business Question (Ambiguous Source)

**Question:** "How much money did people spend on the platform last week?"

**Approach:**
1. Search metrics: `cx metrics search --name '*revenue*'` and `cx metrics search --name '*transaction*'`
2. Search log fields: `cx search-fields "transaction amount" --dataset logs`
3. Search span fields: `cx search-fields "payment total" --dataset spans`
4. If a metric like `payment_total_usd` exists, load metrics references and run a range query
5. If only logs have the data, load logs references and use DataPrime aggregation
6. If traces have `purchase.amount` attribute, load spans references

### Example 2: Latency Question (Clear First Choice)

**Question:** "What's the average latency of the checkout route?"

**Approach:**
1. First try metrics: `cx metrics search --name '*checkout*latency*'` or `cx metrics search --name '*http*duration*'`
2. If a histogram metric exists, load metrics references and use `histogram_quantile`
3. If no metric, fall back to traces: load spans references and aggregate span durations

### Example 3: Frontend Performance (RUM)

**Question:** "Why is the dashboard page loading slowly for users?"

**Approach:**
1. This is clearly a RUM question - load `references/rum-querying.md` + `references/rum-fields.md` + `references/dataprime-reference.md`
2. Query web vitals and page load times with `cx dataprime query --source rum.events '...'`
3. If RUM shows backend calls are slow, pivot to spans references for the API calls

### Example 4: Error Investigation (Logs + Traces)

**Question:** "Why are users getting 500 errors on the payment endpoint?"

**Approach:**
1. Check error rate metrics → load metrics references
2. Search for error logs → load logs references
3. Get traces for failed requests → load spans references
4. Cross-reference: find trace IDs in logs, then fetch full traces for root cause
5. Show the evidence: the error trend with `cx logs '… | groupby …' -o visualize`, and the slowest failed trace with `cx spans --trace <id> -o visualize`

---

## Show it to the user

When the user asks to see or show data, draw it in the terminal. In an investigation, draw the 2 or 3 main findings with `-o visualize` before you write the answer, also when the user does not ask for it.

- `cx logs '<dataprime query>' -o visualize`
- `cx spans '<dataprime query>' -o visualize`
- `cx spans --trace <trace-id> -o visualize` (use 8 or more characters of the ID)
- `cx metrics query-range '<promql>' -o visualize` (lines over time)
- `cx metrics query '<promql>' -o visualize` (the value now: a stat tile or bars)
- `cx views get <view-id> -o visualize`

With the Coralogix plugin (`coralogix`) in Claude Code, the chart shows under the tool call. Set `CLICOLOR_FORCE=1` when you run it, for example `CLICOLOR_FORCE=1 cx logs 'limit 10' -o visualize`, so that the chart keeps its colours.

If you do not know that the plugin is installed, act as without the plugin. Without the plugin, Claude Code folds the tool output. Copy the chart into your answer as a code block. Do not tell the user to expand the tool output. Do not set `CLICOLOR_FORCE=1`, because the colour codes only add tokens.

Without the plugin, do not copy a trend with more than 1 line into your answer. Without colours, the lines are hard to tell apart. Draw the totals as bars, or draw the main series alone, and give the Coralogix link for the full trend.

If the query returns no data, do not draw a chart. Tell the user that there is no data.

To read the numbers yourself, run the same command with `-o json`. Give the user the Coralogix link that the command prints. Use `--start` and `--end` to set the time range. Use `--open` to open the view in the browser. `-o visualize` only reads data.

## Beyond Investigation

Not every question is answered by querying data. If the user's intent is operational rather than investigative, route to the appropriate workflow skill:

| User Intent | Route To |
|---|---|
| Reducing costs, checking usage, TCO policies | `cx-cost-optimization` |
| Triaging a case, who got paged, case timeline | `cx-cases` |
| SLO status, error budget, service-level targets | `cx-slos` |
| Setting up monitoring, webhooks, notifications | `cx-observability-setup` |
| Configuring parsing rules, enrichments, E2M | `cx-data-pipeline` |
| Access audit, API keys, user management | `cx-platform-admin` |
| Creating or managing dashboards | `cx-dashboards` |
| Finding or searching existing dashboards | `cx-search-dashboard` |

---


## Key Principles

- **Load references before querying**: check the [Loading References](#loading-references) table first
- **Discover before querying**: always run search/discovery to find the right source
- **Parallel discovery**: for ambiguous questions, search metrics, logs, and spans concurrently
- **Validate with code**: when unsure what a metric or field represents, check the codebase
- **Pivot on failure**: if one pillar is empty, try another before giving up
- **Show the key evidence as a chart**: before the answer, draw the 2 or 3 main findings with `-o visualize`
- **Check stderr warnings on logs, spans, RUM, and other DataPrime queries**: they are JSON lines and can mean the results are incomplete (see the Warnings section in `dataprime-reference.md`)
