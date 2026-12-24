---
name: cx-alerts
description: This skill should be used when the user asks to "manage alerts", "create alert", "list alerts", "delete alert", "check alert status", "enable alert", "disable alert", "investigate firing alerts", "check which alerts are active", "find alerting rules", "set up an alert", "configure alerting", "mute an alert", "silence an alert", "see alert definitions", "check alert priority", "why did my alert fire", "why didn't my alert trigger", "alert doesn't match Log Explorer", "debug an alert", "do I have duplicate alerts", "I was paged twice", or wants to manage or debug Coralogix alert definitions using the cx CLI.
metadata:
  version: "0.1.0"
---

# Alert Management Skill

Use this skill to list, inspect, create, delete, enable, and disable Coralogix alert definitions using the `cx alerts` CLI commands.

## CLI Commands

| Command | Purpose | Key flags |
|---|---|---|
| `cx alerts list` | List all alert definitions | `--name <filter>` |
| `cx alerts get <id>` | Get a single alert definition by ID | - |
| `cx alerts create` | Create an alert from a JSON definition | `--from-file <path>` (default: stdin) |
| `cx alerts delete <id>` | Delete an alert | - |
| `cx alerts enable <id>` | Enable an alert | - |
| `cx alerts disable <id>` | Disable an alert | - |
| `cx alerts events` | List events; use alert-version scoped endpoint when filtering | `--alert-version-id`, `--start`, `--end` |
| `cx alerts event-stats` | Get alert event statistics | - |
| `cx alerts suppression-rules list` | List suppression rules | - |
| `cx alerts suppression-rules get <id>` | Get a suppression rule | - |
| `cx alerts suppression-rules create` | Create a suppression rule | `--from-file <path>` |
| `cx alerts suppression-rules update` | Update a suppression rule | `--from-file <path>` |
| `cx alerts suppression-rules delete <id>` | Delete a suppression rule | - |

**Output format:** append `-o json` or `-o toon` to `list`, `get`, and `create` commands for machine-readable output.

**Multi-profile:** use `-p <profile>` (repeatable) to target multiple profiles simultaneously.

## Alert Types Reference

Coralogix supports 12 alert types:

| Type enum | Human name | Description |
|---|---|---|
| `ALERT_DEF_TYPE_LOGS_IMMEDIATE` | Logs Immediate | Trigger on every matching log entry |
| `ALERT_DEF_TYPE_LOGS_THRESHOLD` | Logs Threshold | Trigger when log count exceeds a threshold in a time window |
| `ALERT_DEF_TYPE_LOGS_ANOMALY` | Logs Anomaly | ML-based anomaly detection on log volume |
| `ALERT_DEF_TYPE_LOGS_RATIO_THRESHOLD` | Logs Ratio Threshold | Trigger on ratio between two log queries |
| `ALERT_DEF_TYPE_LOGS_NEW_VALUE` | Logs New Value | Trigger when a new value appears in a field |
| `ALERT_DEF_TYPE_LOGS_UNIQUE_COUNT` | Logs Unique Count | Trigger on unique value count threshold |
| `ALERT_DEF_TYPE_LOGS_TIME_RELATIVE_THRESHOLD` | Logs Time Relative | Compare current vs past time window |
| `ALERT_DEF_TYPE_METRIC_THRESHOLD` | Metric Threshold | Trigger when a PromQL expression crosses a threshold |
| `ALERT_DEF_TYPE_METRIC_ANOMALY` | Metric Anomaly | ML-based anomaly detection on metrics |
| `ALERT_DEF_TYPE_TRACING_IMMEDIATE` | Tracing Immediate | Trigger on every matching span |
| `ALERT_DEF_TYPE_TRACING_THRESHOLD` | Tracing Threshold | Trigger when span count exceeds a threshold |
| `ALERT_DEF_TYPE_FLOW` | Flow | Sequence-based alert combining multiple conditions |

## Priority Levels

Always ask the user what priority to use when creating alerts:

| Priority | Use case |
|---|---|
| P1 | Critical - pages on-call immediately |
| P2 | High - needs attention within the hour |
| P3 | Medium - investigate during business hours |
| P4 | Low - informational, check when convenient |
| P5 | Info - logging/tracking only |

## Notifications: Cases by Default

Two separate things decide where an alert's notifications go:

1. **Routing labels** (`entityLabels`) decide which Notification Center routers pick the alert up. They work the same way in both modes.
2. **The mode** decides who sends the notification. It is set by one field: whether `notificationGroup.router` exists.

Cases are opened in both modes; the mode only changes where notifications come from.

| Mode | Stored as | Who notifies |
|---|---|---|
| **Cases** (default) | no `notificationGroup.router` | The alert sends no notifications itself; its Cases do, through router rules with `entityType: "CASES"` |
| Alerts (only when asked) | `notificationGroup.router` present | The alert sends its own notifications, through router rules with `entityType: "ALERTS"` |

### Rules for the payload

Field details and JSON examples are in `references/alert-schemas.md` (Routing labels, Notification Group, Case Settings).

- **Default:** routing labels when the user wants notifications, `notificationGroup` with **only `groupByKeys`** when the user wants one case per group (otherwise leave it out), and **no `incidentsSettings`**. The API fills in Cases-mode defaults.
- **Routing labels** go in `entityLabels` as `routing.team`, `routing.service` and `routing.environment`. **The `routing.` prefix is required:** a bare `team` key is an ordinary label that no router matches, and nothing reports an error. Set only the labels the user gives; one is enough.
- **Case grouping:** when the alert groups by something, ask whether each group should open its own case. If yes, set `"notificationGroup": {"groupByKeys": [...]}` with keys taken from the alert's own group-by keys (for metric alerts, only from the PromQL `by (...)` clause). Otherwise leave it out: the alert then opens one combined case for all groups.
- **Never add `notificationGroup.router`** unless the user explicitly asks for alert-based notifications, and tell them the notifications will then come from the alert rather than from its Cases.
- **Don't add `notificationGroup.destinations` or `webhooks`.** They are older direct notifications sent by the alert itself. To send this alert's cases straight to a connector, use `caseSettings.destinations`.
- **Copying an alert:** if you build the payload from `cx alerts get <id> -o json`, keep its `routing.*` labels and `notificationGroup.groupByKeys` but delete `notificationGroup.router`, `notificationGroup.destinations`, `notificationGroup.webhooks` and `incidentsSettings` unless the user wants them. A Logs Unique Count alert allows only one group-by key; if the source has more, ask the user which one to keep rather than picking one.
- DataPrime (analytics) alerts notify through Cases only; the web editor offers no alert-based notifications for them.
- Setting up the routers themselves is in `cx-observability-setup`.

## Create Workflow

1. Ask the user what they want to alert on (logs, metrics, traces) and, if it groups by a field, whether each group should open its own case (see Rules for the payload)
2. Ask for priority (P1–P5)
3. Build the JSON payload with `alertDefProperties` - use the **API wire format** (see `references/alert-schemas.md` for all enum values). Keep it in **Cases mode**: routing labels if wanted, `notificationGroup` with only `groupByKeys` if wanted, no `incidentsSettings` (see Notifications above)
4. **Tip:** use `cx alerts get <existing-id> -o json` to get a working template, modify it, and pipe into create - but remove the alert-mode notification fields from the copy first (keep `routing.*` labels and `notificationGroup.groupByKeys`)
5. Create using: `echo '<json>' | cx alerts create` or `cx alerts create --from-file alert.json`
6. Verify with `cx alerts list --name "<alert name>"`

**Important structural note:** The `type` field is a **string enum** (e.g. `"ALERT_DEF_TYPE_LOGS_THRESHOLD"`), and the alert type config (e.g. `"logsThreshold": {...}`) is a **sibling** field at the same level - NOT nested inside `type`.

### Example: Logs Threshold Alert

Every logs-threshold rule needs an `override` block (the API returns 400 `Required` at `rules.0.override` without it). `override.priority` is that rule's priority; with one rule, use the alert's `priority`.

```json
{
  "alertDefProperties": {
    "name": "High Error Rate",
    "description": "Alert when error logs exceed threshold",
    "priority": "ALERT_DEF_PRIORITY_P2",
    "type": "ALERT_DEF_TYPE_LOGS_THRESHOLD",
    "enabled": true,
    "logsThreshold": {
      "logsFilter": {
        "simpleFilter": {
          "luceneQuery": "severity:ERROR",
          "labelFilters": {
            "applicationName": [
              { "operation": "LOG_FILTER_OPERATION_TYPE_IS_OR_UNSPECIFIED", "value": "my-app" }
            ]
          }
        }
      },
      "rules": [{
        "condition": {
          "conditionType": "LOGS_THRESHOLD_CONDITION_TYPE_MORE_THAN_OR_UNSPECIFIED",
          "threshold": 100,
          "timeWindow": {
            "logsTimeWindowSpecificValue": "LOGS_TIME_WINDOW_VALUE_MINUTES_5_OR_UNSPECIFIED"
          }
        },
        "override": { "priority": "ALERT_DEF_PRIORITY_P2" }
      }]
    }
  }
}
```

### Example: Metric Threshold Alert

```json
{
  "alertDefProperties": {
    "name": "CPU Usage Critical",
    "priority": "ALERT_DEF_PRIORITY_P1",
    "type": "ALERT_DEF_TYPE_METRIC_THRESHOLD",
    "enabled": true,
    "metricThreshold": {
      "metricFilter": { "promql": "avg(cpu_usage_percent)" },
      "rules": [{
        "condition": {
          "conditionType": "METRIC_THRESHOLD_CONDITION_TYPE_MORE_THAN_OR_UNSPECIFIED",
          "threshold": 90,
          "ofTheLast": { "metricTimeWindowSpecificValue": "METRIC_TIME_WINDOW_VALUE_MINUTES_5" },
          "forOverPct": 100
        },
        "override": { "priority": "ALERT_DEF_PRIORITY_P1" }
      }],
      "missingValues": { "replaceWithZero": true }
    }
  }
}
```

### Example: Logs Immediate Alert

```json
{
  "alertDefProperties": {
    "name": "OOM Killer Detected",
    "description": "Alert immediately when OOM killer runs",
    "priority": "ALERT_DEF_PRIORITY_P1",
    "type": "ALERT_DEF_TYPE_LOGS_IMMEDIATE_OR_UNSPECIFIED",
    "enabled": true,
    "logsImmediate": {
      "logsFilter": {
        "simpleFilter": {
          "luceneQuery": "\"Out of memory\" OR \"OOM\"",
          "labelFilters": {}
        }
      }
    }
  }
}
```

## Investigation Workflow

### Find firing alerts

```bash
# List all alerts and look for ALERTING status
cx alerts list -o json | jq '.[] | select(.status == "ALERTING")'

# Filter by name
cx alerts list --name "error"
```

### Inspect a specific alert

```bash
cx alerts get <alert-id>
cx alerts get <alert-id> -o json
```

### Debug an alert or find duplicates

Read [`references/alert-debugging.md`](references/alert-debugging.md) to diagnose **why** an alert triggered, resolved or did not trigger, whether it is still firing, why alert results differ from Log Explorer or a metric query, how missing data affected it, or whether duplicate alerts paged the user. It covers threshold evaluation (`forOverPct`, `missingValues`), Lucene differences between alerts and Log Explorer, the `cx_alert_evaluation` and `cx_alert_evaluation_status` metrics, and finding duplicate alerts. When you use it, only report and suggest: do not run any `cx` command that changes state (alerts, suppression rules, routers, connectors or case actions such as acknowledge, resolve or mute), whether or not it asks for `--yes`, unless the user asks for that change and confirms the exact command.

### Disable a noisy alert (temporary mute)

```bash
cx alerts disable <alert-id>
# Later, re-enable:
cx alerts enable <alert-id>
```

## Suppression Rules

Manage alert suppression rules that mute alerts during maintenance windows or known noisy periods.

| Command | Purpose |
|---|---|
| `cx alerts suppression-rules list` | List all suppression rules |
| `cx alerts suppression-rules get <id>` | Get a suppression rule by ID |
| `cx alerts suppression-rules create --from-file` | Create a suppression rule |
| `cx alerts suppression-rules update --from-file` | Update a suppression rule |
| `cx alerts suppression-rules delete <id>` | Delete a suppression rule |

A rule has two IDs: `unique_identifier` is its stable, addressable ID (use it for get/update/delete), while `id` is the rule version ID that changes on every update.

### Request body shape

`create` and `update` take the rule wrapped in an `alertSchedulerRule` object.

```json
{
  "alertSchedulerRule": {
    "uniqueIdentifier": "<rule-id>",
    "name": "maintenance-window",
    "filter": { "whatExpression": "source logs | filter true", "alertUniqueIds": { "value": [] } },
    "schedule": {
      "scheduleOperation": "SCHEDULE_OPERATION_MUTE",
      "oneTime": { "timeframe": { "startTime": "2026-08-10T19:30:00", "endTime": "2026-08-10T20:30:00", "timezone": "UTC" } }
    }
  }
}
```

```bash
# List suppression rules - the ID column is the unique_identifier
cx alerts suppression-rules list -o json

# Inspect one rule
cx alerts suppression-rules get <unique-identifier> -o json

# Create from a definition file (must use the alertSchedulerRule wrapper)
cx alerts suppression-rules create --from-file suppression-rule.json

# Delete
cx alerts suppression-rules delete <unique-identifier> --yes
```

## Show it to the user

When the user asks to see or show data, draw it in the terminal.

- `cx alerts get <alert-id> -o visualize`

With the Coralogix plugin (`coralogix`) in Claude Code, the chart shows under the tool call. Set `CLICOLOR_FORCE=1` when you run it, for example `CLICOLOR_FORCE=1 cx logs 'limit 10' -o visualize`, so that the chart keeps its colours.

If you do not know that the plugin is installed, act as without the plugin. Without the plugin, Claude Code folds the tool output. Copy the chart into your answer as a code block. Do not tell the user to expand the tool output. Do not set `CLICOLOR_FORCE=1`, because the colour codes only add tokens.

Without the plugin, do not copy a trend with more than 1 line into your answer. Without colours, the lines are hard to tell apart. Draw the totals as bars, or draw the main series alone, and give the Coralogix link for the full trend.

If the query returns no data, do not draw a chart. Tell the user that there is no data.

To read the numbers yourself, run the same command with `-o json`. Give the user the Coralogix link that the command prints. Use `--start` and `--end` to set the time range. Use `--open` to open the view in the browser. `-o visualize` only reads data.

## Key Principles

- **Always ask for priority** (P1–P5) when creating alerts - never assume
- **Cases mode by default** - route with `routing.*` labels and set case grouping with `notificationGroup.groupByKeys`; never set `notificationGroup.router`, `destinations`, `webhooks` or `incidentsSettings` unless the user explicitly asks for alert-based notifications
- **One PromQL query per metric alert, without many `or` parts** - never join more than three PromQL sub-queries with `or` in one alert. The query runs on every evaluation, and all of its parts run at the same time, so it is very heavy and can time out or be rejected. Make one alert per PromQL query. A default of zero (`... or vector(0)`) is fine.
- **Use `--name` filter** for large accounts with many alerts
- **Use `-o json` with `jq`** for filtering and transformation
- **Use `--from-file -`** to pipe JSON from stdin when constructing alerts programmatically
- **Verify after create** - always list or get the alert after creation to confirm
- **Disable, don't delete** - prefer disabling alerts over deletion for auditability
- **Link to a specific alert** - `cx alerts list` prints only one "View in
  Coralogix" link, to the alerts overview page, not a per-alert link. To
  link a user to one specific alert, build `<base>/alerts/<alert_id>`,
  where `<base>` is the console URL already seen in a `View in Coralogix:
  <base>/...` line printed by any `cx alerts` command this session - never
  fabricate `<base>` yourself.

---

## Additional Resources

### Reference Files

- **[`references/alert-debugging.md`](references/alert-debugging.md)** - Diagnosing alert behavior: metric threshold evaluation, Lucene differences between alerts and Log Explorer, the `cx_alert_evaluation*` metrics, `system/alerts.history`, and finding duplicate or overlapping alert definitions
- **[`references/alert-schemas.md`](references/alert-schemas.md)** - Complete JSON schema reference for all 12 alert types: field names, enum values (condition types, time windows, filter operations), common sub-objects (logs filter, tracing filter, routing labels, `caseSettings`, alert-mode notification groups, activity schedules), and important gotchas
- **[`references/dataprime-reference.md`](references/dataprime-reference.md)** - DataPrime query language reference for log-based and span-based alert conditions (filter syntax, operators, severity values)
- **[`references/logs-querying.md`](references/logs-querying.md)** - Log data model, field discovery, and query patterns for building log alert conditions
- **[`references/promql-guidelines.md`](references/promql-guidelines.md)** - PromQL reference for metric-based alert conditions (counters, gauges, histograms, threshold patterns)
- **[`references/spans-querying.md`](references/spans-querying.md)** - Span data model, duration units, and query patterns for building tracing alert conditions

### Related Skills

- **`cx-cases`** - triage the cases that group alert events into investigations
- **`cx-slos`** - the SLO definitions whose error-budget burn raises alerts
- **`cx-observability-setup`** - setting up notification routing and webhook integrations for alerts
- **`cx-telemetry-querying`** - investigate the telemetry behind a firing alert
