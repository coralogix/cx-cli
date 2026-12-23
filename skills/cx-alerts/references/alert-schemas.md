# Alert Definition Schemas Reference

Complete JSON schema reference for all Coralogix alert types, using the **actual REST API wire format**. Use this when constructing `alertDefProperties` payloads for `cx alerts create`.

> **Tip:** The easiest way to create a new alert is to fetch an existing one with `cx alerts get <id> -o json`, modify the JSON, and pipe it into `cx alerts create --from-file -`.

## Common Structure

Every alert definition has this top-level shape. The alert type config (e.g. `logsThreshold`) is a **sibling** of `type`, `name`, `priority`, etc. - NOT nested inside `type`.

```json
{
  "alertDefProperties": {
    "name": "My Alert (required)",
    "description": "What this alert monitors",
    "priority": "ALERT_DEF_PRIORITY_P3",
    "type": "ALERT_DEF_TYPE_LOGS_THRESHOLD",
    "enabled": true,
    "groupByKeys": [],
    "entityLabels": {},
    "phantomMode": false,
    "activeOn": { ... },
    "notificationGroup": { "groupByKeys": [] },
    "caseSettings": { ... },
    "logsThreshold": { ... }
  }
}
```

**Notifications:** routing labels in `entityLabels` decide which routers pick the alert up, in either mode. The mode is set only by `notificationGroup.router`: leave it out for **Cases mode** (the default). In Cases mode, `notificationGroup` holds at most `groupByKeys` (one case per group vs one combined case) and `incidentsSettings` is left out. `notificationGroup.router`, `destinations`, `webhooks` and `incidentsSettings` are **Alerts-mode** fields; only use them when the user explicitly asks for alert-based notifications. See the sections below.

### Priority values

| Wire value | Meaning |
|---|---|
| `ALERT_DEF_PRIORITY_P1` | Critical |
| `ALERT_DEF_PRIORITY_P2` | High |
| `ALERT_DEF_PRIORITY_P3` | Medium |
| `ALERT_DEF_PRIORITY_P4` | Low |
| `ALERT_DEF_PRIORITY_P5_OR_UNSPECIFIED` | Info |

### Type values

| Wire value | Alert type config key |
|---|---|
| `ALERT_DEF_TYPE_LOGS_IMMEDIATE_OR_UNSPECIFIED` | `logsImmediate` |
| `ALERT_DEF_TYPE_LOGS_THRESHOLD` | `logsThreshold` |
| `ALERT_DEF_TYPE_LOGS_ANOMALY` | `logsAnomaly` |
| `ALERT_DEF_TYPE_LOGS_RATIO_THRESHOLD` | `logsRatioThreshold` |
| `ALERT_DEF_TYPE_LOGS_NEW_VALUE` | `logsNewValue` |
| `ALERT_DEF_TYPE_LOGS_UNIQUE_COUNT` | `logsUniqueCount` |
| `ALERT_DEF_TYPE_LOGS_TIME_RELATIVE_THRESHOLD` | `logsTimeRelativeThreshold` |
| `ALERT_DEF_TYPE_METRIC_THRESHOLD` | `metricThreshold` |
| `ALERT_DEF_TYPE_METRIC_ANOMALY` | `metricAnomaly` |
| `ALERT_DEF_TYPE_METRIC_SUDDEN_CHANGE` | `metricSuddenChange` (preview) |
| `ALERT_DEF_TYPE_METRIC_FORECAST_DRIFT` | `metricForecastDrift` (preview) |
| `ALERT_DEF_TYPE_METRIC_OUT_OF_SYNC` | `metricOutOfSync` (preview) |
| `ALERT_DEF_TYPE_TRACING_IMMEDIATE` | `tracingImmediate` |
| `ALERT_DEF_TYPE_TRACING_THRESHOLD` | `tracingThreshold` |
| `ALERT_DEF_TYPE_FLOW` | `flow` |
| `ALERT_DEF_TYPE_ANALYTICS_RESULT_COUNT` | `analyticsResultCount` (preview) |
| `ALERT_DEF_TYPE_ANALYTICS_THRESHOLD` | `analyticsThreshold` (preview) |

---

## Common Sub-Objects

### Activity Schedule (`activeOn`)

```json
{
  "dayOfWeek": ["DAY_OF_WEEK_MONDAY_OR_UNSPECIFIED", "DAY_OF_WEEK_TUESDAY"],
  "startTime": { "hours": 8, "minutes": 0 },
  "endTime": { "hours": 18, "minutes": 0 }
}
```

Day values: `DAY_OF_WEEK_MONDAY_OR_UNSPECIFIED`, `DAY_OF_WEEK_TUESDAY`, `DAY_OF_WEEK_WEDNESDAY`, `DAY_OF_WEEK_THURSDAY`, `DAY_OF_WEEK_FRIDAY`, `DAY_OF_WEEK_SATURDAY`, `DAY_OF_WEEK_SUNDAY`

### Routing labels (`entityLabels`) — both modes

```json
{
  "routing.team": "payments",
  "routing.service": "checkout",
  "routing.environment": "production"
}
```

Only these three keys route, and the `routing.` prefix is required: a bare `team` key is an ordinary label that no router matches (no error is reported). A router's `routingLabels` hold the same values without the prefix (`{"team": "payments"}`), and a router picks the alert up when all of its `routingLabels` match the alert's routing labels; see a router's labels with `cx notifications routers get <id>` (`list` does not show them). `routing.group` is a deprecated key the web editor still displays; routers cannot match on it, so don't set it. Each router rule has an `entityType`: `CASES` rules handle Cases-mode alerts, `ALERTS` rules handle alerts with `notificationGroup.router`. A value may be a template such as `{{ groups.service | default(value="na") }}` only when that key is in `notificationGroup.groupByKeys`. Other `entityLabels` keys are free-form labels.

### Case Settings (`caseSettings`) — Cases mode

Optional. Settings for the cases this alert creates. In Cases mode the alert sends no notifications itself: the case does, through the routers its routing labels match and through `destinations` here.

```json
{
  "destinations": [
    { "connectorId": "uuid", "presetId": "uuid", "condition": "true" }
  ]
}
```

- `destinations[]` — connectors notified directly about the case (max 100). `presetId` is optional. `condition` is required: `"true"` notifies on every case trigger, otherwise a notification-center routing condition such as `(caseMetadata.notificationReason not in ["caseUnacknowledged","casePriorityChanged"])`. Two destinations with the same connector, preset and condition are rejected. These connectors are notified in addition to whatever the routers send. Find IDs with `cx notifications connectors list` and `cx notifications presets list`.
- `autoResolveMode` — `ALERT_DEF_CASE_AUTO_RESOLVE_MODE_UNSPECIFIED`, `_ENABLED`, `_DISABLED`. Leave unset unless the user asks.
- `enrichmentQueries` — optional enrichment query for the case (max 1). Leave empty unless the user asks.

### Incident Settings (`incidentsSettings`) — Alerts mode only

**Do not set this when creating alerts in Cases mode.** It is the alert-level notify-on and retriggering period used by alert-based notifications.

```json
{
  "minutes": 60,
  "notifyOn": "NOTIFY_ON_TRIGGERED_ONLY_UNSPECIFIED"
}
```

`notifyOn` values: `NOTIFY_ON_TRIGGERED_ONLY_UNSPECIFIED`, `NOTIFY_ON_TRIGGERED_AND_RESOLVED`

### Notification Group (`notificationGroup`)

**`groupByKeys` — both modes.** Decides how the alert's groups become Cases (or notifications): list keys for one per group, or leave it empty (or the whole object out) for one combined case. The keys must be a subset of the alert's `groupByKeys`; for metric alerts those are the PromQL query's `by (...)` labels. The API rejects other keys (for SLO alerts, when it checks the SLO), but does not check metric alerts, so a key outside the query's `by` clause is accepted without an error. In Cases mode this is the only field to set: `{"groupByKeys": ["service"]}`. Sudden Change, Forecast Drift and Out of Sync alerts reject it (see Fast-Anomaly metric alerts below).

**`router`, `destinations`, `webhooks` — Alerts mode only.** `router` is the mode switch: when it is present the alert sends its own notifications through router rules with `entityType: "ALERTS"`. Cases are opened in both modes. `router.id` pins one router. `destinations` and `webhooks` are older direct notifications sent by the alert itself. Only set any of these when the user explicitly asks for alert-based notifications; to notify a connector about this alert's cases, use `caseSettings.destinations` instead.

```json
{
  "groupByKeys": [],
  "destinations": [
    {
      "connectorId": "uuid",
      "presetId": "uuid",
      "notifyOn": "NOTIFY_ON_TRIGGERED_AND_RESOLVED"
    }
  ],
  "webhooks": [
    {
      "integration": { "integrationId": 123 },
      "minutes": 15,
      "notifyOn": "NOTIFY_ON_TRIGGERED_ONLY_UNSPECIFIED"
    }
  ],
  "router": {
    "id": "uuid",
    "notifyOn": "NOTIFY_ON_TRIGGERED_ONLY_UNSPECIFIED"
  }
}
```

### Logs Filter (`logsFilter`)

Used by all log-based alert types:

```json
{
  "simpleFilter": {
    "luceneQuery": "severity:ERROR AND service:api",
    "labelFilters": {
      "applicationName": [
        { "operation": "LOG_FILTER_OPERATION_TYPE_IS_OR_UNSPECIFIED", "value": "my-app" }
      ],
      "subsystemName": [
        { "operation": "LOG_FILTER_OPERATION_TYPE_STARTS_WITH", "value": "backend" }
      ],
      "severities": ["LOG_SEVERITY_WARNING", "LOG_SEVERITY_ERROR", "LOG_SEVERITY_CRITICAL"]
    }
  }
}
```

**Label filter operations:** `LOG_FILTER_OPERATION_TYPE_IS_OR_UNSPECIFIED`, `LOG_FILTER_OPERATION_TYPE_INCLUDES`, `LOG_FILTER_OPERATION_TYPE_STARTS_WITH`, `LOG_FILTER_OPERATION_TYPE_ENDS_WITH`

**Severities:** `LOG_SEVERITY_VERBOSE_UNSPECIFIED`, `LOG_SEVERITY_DEBUG`, `LOG_SEVERITY_INFO`, `LOG_SEVERITY_WARNING`, `LOG_SEVERITY_ERROR`, `LOG_SEVERITY_CRITICAL`

### Tracing Filter (`tracingFilter`)

Used by tracing-based alert types:

```json
{
  "simpleFilter": {
    "latencyThresholdMs": "1000",
    "tracingLabelFilters": {
      "applicationName": [
        { "operation": "TRACING_FILTER_OPERATION_TYPE_IS_OR_UNSPECIFIED", "values": ["my-app"] }
      ],
      "serviceName": [
        { "operation": "TRACING_FILTER_OPERATION_TYPE_IS_OR_UNSPECIFIED", "values": ["api-gateway"] }
      ],
      "operationName": [],
      "subsystemName": [],
      "spanFields": [
        {
          "key": "http.status_code",
          "filterType": {
            "operation": "TRACING_FILTER_OPERATION_TYPE_IS_OR_UNSPECIFIED",
            "values": ["500"]
          }
        }
      ]
    }
  }
}
```

**Tracing filter operations:** `TRACING_FILTER_OPERATION_TYPE_IS_OR_UNSPECIFIED`, `TRACING_FILTER_OPERATION_TYPE_INCLUDES`, `TRACING_FILTER_OPERATION_TYPE_STARTS_WITH`, `TRACING_FILTER_OPERATION_TYPE_ENDS_WITH`, `TRACING_FILTER_OPERATION_TYPE_IS_NOT`

### Undetected Values Management

```json
{
  "triggerUndetectedValues": true,
  "autoRetireTimeframe": "AUTO_RETIRE_TIMEFRAME_HOUR_1"
}
```

Values: `AUTO_RETIRE_TIMEFRAME_NEVER_OR_UNSPECIFIED`, `AUTO_RETIRE_TIMEFRAME_MINUTES_5`, `AUTO_RETIRE_TIMEFRAME_MINUTES_10`, `AUTO_RETIRE_TIMEFRAME_HOUR_1`, `AUTO_RETIRE_TIMEFRAME_HOURS_2`, `AUTO_RETIRE_TIMEFRAME_HOURS_6`, `AUTO_RETIRE_TIMEFRAME_HOURS_12`, `AUTO_RETIRE_TIMEFRAME_HOURS_24`

---

## Alert Type Schemas

Each section shows only the alert-type-specific config block. This block is placed as a sibling of `type`, `name`, `priority`, etc. inside `alertDefProperties`.

### 1. Logs Threshold (`logsThreshold`)

Trigger when log count crosses a threshold in a time window.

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
        "override": { "priority": "ALERT_DEF_PRIORITY_P1" }
      }],
      "notificationPayloadFilter": [],
      "undetectedValuesManagement": null,
      "evaluationDelayMs": 0
    }
  }
}
```

**conditionType:** `LOGS_THRESHOLD_CONDITION_TYPE_MORE_THAN_OR_UNSPECIFIED`, `LOGS_THRESHOLD_CONDITION_TYPE_LESS_THAN`

**logsTimeWindowSpecificValue:** `LOGS_TIME_WINDOW_VALUE_MINUTES_5_OR_UNSPECIFIED`, `LOGS_TIME_WINDOW_VALUE_MINUTES_10`, `LOGS_TIME_WINDOW_VALUE_MINUTES_15`, `LOGS_TIME_WINDOW_VALUE_MINUTES_20`, `LOGS_TIME_WINDOW_VALUE_MINUTES_30`, `LOGS_TIME_WINDOW_VALUE_HOUR_1`, `LOGS_TIME_WINDOW_VALUE_HOURS_2`, `LOGS_TIME_WINDOW_VALUE_HOURS_4`, `LOGS_TIME_WINDOW_VALUE_HOURS_6`, `LOGS_TIME_WINDOW_VALUE_HOURS_12`, `LOGS_TIME_WINDOW_VALUE_HOURS_24`, `LOGS_TIME_WINDOW_VALUE_HOURS_36`

### 2. Logs Immediate (`logsImmediate`)

Trigger instantly on every matching log entry. No rules or time windows.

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
      },
      "notificationPayloadFilter": []
    }
  }
}
```

### 3. Logs Anomaly (`logsAnomaly`)

ML-based anomaly detection on log volume.

```json
{
  "alertDefProperties": {
    "name": "Unusual Log Volume",
    "priority": "ALERT_DEF_PRIORITY_P3",
    "type": "ALERT_DEF_TYPE_LOGS_ANOMALY",
    "enabled": true,
    "logsAnomaly": {
      "logsFilter": { "simpleFilter": { "luceneQuery": "*", "labelFilters": {} } },
      "rules": [{
        "condition": {
          "conditionType": "LOGS_ANOMALY_CONDITION_TYPE_MORE_THAN_USUAL_OR_UNSPECIFIED",
          "minimumThreshold": 10,
          "timeWindow": {
            "logsTimeWindowSpecificValue": "LOGS_TIME_WINDOW_VALUE_HOUR_1"
          }
        }
      }],
      "anomalyAlertSettings": { "percentageOfDeviation": 50 },
      "notificationPayloadFilter": [],
      "evaluationDelayMs": 0
    }
  }
}
```

**conditionType:** `LOGS_ANOMALY_CONDITION_TYPE_MORE_THAN_USUAL_OR_UNSPECIFIED`

### 4. Logs Ratio Threshold (`logsRatioThreshold`)

Alert based on ratio between two log queries.

```json
{
  "alertDefProperties": {
    "name": "Error Rate Ratio",
    "priority": "ALERT_DEF_PRIORITY_P2",
    "type": "ALERT_DEF_TYPE_LOGS_RATIO_THRESHOLD",
    "enabled": true,
    "logsRatioThreshold": {
      "numerator": { "simpleFilter": { "luceneQuery": "severity:ERROR", "labelFilters": {} } },
      "numeratorAlias": "Errors",
      "denominator": { "simpleFilter": { "luceneQuery": "*", "labelFilters": {} } },
      "denominatorAlias": "All Logs",
      "rules": [{
        "condition": {
          "conditionType": "LOGS_RATIO_CONDITION_TYPE_MORE_THAN_OR_UNSPECIFIED",
          "threshold": 0.1,
          "timeWindow": {
            "logsRatioTimeWindowSpecificValue": "LOGS_RATIO_TIME_WINDOW_VALUE_MINUTES_5_OR_UNSPECIFIED"
          }
        }
      }],
      "groupByFor": "LOGS_RATIO_GROUP_BY_FOR_BOTH_OR_UNSPECIFIED",
      "ignoreInfinity": true,
      "notificationPayloadFilter": []
    }
  }
}
```

**conditionType:** `LOGS_RATIO_CONDITION_TYPE_MORE_THAN_OR_UNSPECIFIED`, `LOGS_RATIO_CONDITION_TYPE_LESS_THAN`

**groupByFor:** `LOGS_RATIO_GROUP_BY_FOR_BOTH_OR_UNSPECIFIED`, `LOGS_RATIO_GROUP_BY_FOR_NUMERATOR_ONLY`, `LOGS_RATIO_GROUP_BY_FOR_DENUMERATOR_ONLY`

**logsRatioTimeWindowSpecificValue:** `LOGS_RATIO_TIME_WINDOW_VALUE_MINUTES_5_OR_UNSPECIFIED`, `..._MINUTES_10`, `..._MINUTES_15`, `..._MINUTES_30`, `..._HOUR_1`, `..._HOURS_2`, `..._HOURS_4`, `..._HOURS_6`, `..._HOURS_12`, `..._HOURS_24`, `..._HOURS_36`

### 5. Logs Time Relative Threshold (`logsTimeRelativeThreshold`)

Compare current log volume to a past time period.

```json
{
  "alertDefProperties": {
    "name": "Spike vs Yesterday",
    "priority": "ALERT_DEF_PRIORITY_P3",
    "type": "ALERT_DEF_TYPE_LOGS_TIME_RELATIVE_THRESHOLD",
    "enabled": true,
    "logsTimeRelativeThreshold": {
      "logsFilter": { "simpleFilter": { "luceneQuery": "severity:ERROR", "labelFilters": {} } },
      "rules": [{
        "condition": {
          "conditionType": "LOGS_TIME_RELATIVE_CONDITION_TYPE_MORE_THAN_OR_UNSPECIFIED",
          "threshold": 1.5,
          "comparedTo": "LOGS_TIME_RELATIVE_COMPARED_TO_SAME_HOUR_YESTERDAY"
        }
      }],
      "ignoreInfinity": true,
      "notificationPayloadFilter": []
    }
  }
}
```

**conditionType:** `LOGS_TIME_RELATIVE_CONDITION_TYPE_MORE_THAN_OR_UNSPECIFIED`, `LOGS_TIME_RELATIVE_CONDITION_TYPE_LESS_THAN`

**comparedTo:** `LOGS_TIME_RELATIVE_COMPARED_TO_PREVIOUS_HOUR_OR_UNSPECIFIED`, `..._SAME_HOUR_YESTERDAY`, `..._SAME_HOUR_LAST_WEEK`, `..._YESTERDAY`, `..._SAME_DAY_LAST_WEEK`, `..._SAME_DAY_LAST_MONTH`

### 6. Logs Unique Count (`logsUniqueCount`)

Alert when unique value count in a field crosses a threshold.

```json
{
  "alertDefProperties": {
    "name": "Too Many Unique IPs",
    "priority": "ALERT_DEF_PRIORITY_P3",
    "type": "ALERT_DEF_TYPE_LOGS_UNIQUE_COUNT",
    "enabled": true,
    "logsUniqueCount": {
      "logsFilter": { "simpleFilter": { "luceneQuery": "*", "labelFilters": {} } },
      "uniqueCountKeypath": "remote_addr",
      "maxUniqueCountPerGroupByKey": "1000",
      "rules": [{
        "condition": {
          "maxUniqueCount": "500",
          "timeWindow": {
            "logsUniqueValueTimeWindowSpecificValue": "LOGS_UNIQUE_VALUE_TIME_WINDOW_VALUE_MINUTES_5"
          }
        }
      }],
      "notificationPayloadFilter": []
    }
  }
}
```

**logsUniqueValueTimeWindowSpecificValue:** `LOGS_UNIQUE_VALUE_TIME_WINDOW_VALUE_MINUTE_1_OR_UNSPECIFIED`, `..._MINUTES_5`, `..._MINUTES_10`, `..._MINUTES_15`, `..._MINUTES_20`, `..._MINUTES_30`, `..._HOURS_1`, `..._HOURS_2`, `..._HOURS_4`, `..._HOURS_6`, `..._HOURS_12`, `..._HOURS_24`, `..._HOURS_36`

**groupByKeys:** at most one key. A create with two or more returns 400 "Logs Unique Count alerts support at most one group-by key". Older alerts that already have two or more keys can still be replaced with the same keys, but a copy of one cannot be created as-is: ask the user which single key to keep, and use it for `notificationGroup.groupByKeys` too.

### 7. Logs New Value (`logsNewValue`)

Alert when a value not previously seen appears in a field.

```json
{
  "alertDefProperties": {
    "name": "New IP Address",
    "priority": "ALERT_DEF_PRIORITY_P3",
    "type": "ALERT_DEF_TYPE_LOGS_NEW_VALUE",
    "enabled": true,
    "logsNewValue": {
      "logsFilter": { "simpleFilter": { "luceneQuery": "*", "labelFilters": {} } },
      "rules": [{
        "condition": {
          "keypathToTrack": "ip_address",
          "timeWindow": {
            "logsNewValueTimeWindowSpecificValue": "LOGS_NEW_VALUE_TIME_WINDOW_VALUE_HOURS_24"
          }
        }
      }],
      "notificationPayloadFilter": []
    }
  }
}
```

**logsNewValueTimeWindowSpecificValue:** `LOGS_NEW_VALUE_TIME_WINDOW_VALUE_HOURS_12_OR_UNSPECIFIED`, `..._HOURS_24`, `..._HOURS_48`, `..._HOURS_72`, `..._WEEK_1`, `..._MONTH_1`, `..._MONTHS_2`, `..._MONTHS_3`

### 8. Metric Threshold (`metricThreshold`)

Trigger when a PromQL expression crosses a threshold.

```json
{
  "alertDefProperties": {
    "name": "CPU Usage Critical",
    "priority": "ALERT_DEF_PRIORITY_P1",
    "type": "ALERT_DEF_TYPE_METRIC_THRESHOLD",
    "enabled": true,
    "metricThreshold": {
      "metricFilter": {
        "promql": "avg(cpu_usage_percent{service=\"api\"})"
      },
      "rules": [{
        "condition": {
          "conditionType": "METRIC_THRESHOLD_CONDITION_TYPE_MORE_THAN_OR_UNSPECIFIED",
          "threshold": 90,
          "ofTheLast": {
            "metricTimeWindowSpecificValue": "METRIC_TIME_WINDOW_VALUE_MINUTES_5"
          },
          "forOverPct": 100
        },
        "override": { "priority": "ALERT_DEF_PRIORITY_P1" }
      }],
      "missingValues": { "replaceWithZero": true }
    }
  }
}
```

**conditionType:** `METRIC_THRESHOLD_CONDITION_TYPE_MORE_THAN_OR_UNSPECIFIED`, `..._MORE_THAN_OR_EQUALS`, `..._LESS_THAN`, `..._LESS_THAN_OR_EQUALS`

**override:** required on every rule, same as Logs Threshold (the API returns 400 `Required` at `rules.0.override` without it).

**ofTheLast:** exactly one of:
- `metricTimeWindowSpecificValue`: one of the `METRIC_TIME_WINDOW_VALUE_*` values listed under Metric Anomaly below.
- `metricTimeWindowDynamicDuration`: a duration string such as `"5m"`, `"1h"` or `"1h 5m"`, within 1-2160 minutes. Not allowed on Metric Anomaly.

**missingValues:** required, and exactly one of `{"replaceWithZero": true}` or `{"minNonNullValuesPct": <0-100>}`. Setting both returns a 400.

**forOverPct:** percentage of data points that must breach (0-100).

### 9. Metric Anomaly (`metricAnomaly`)

ML-based anomaly detection on metrics.

```json
{
  "alertDefProperties": {
    "name": "Unusual Request Rate",
    "priority": "ALERT_DEF_PRIORITY_P3",
    "type": "ALERT_DEF_TYPE_METRIC_ANOMALY",
    "enabled": true,
    "metricAnomaly": {
      "metricFilter": {
        "promql": "rate(http_requests_total[5m])"
      },
      "rules": [{
        "condition": {
          "conditionType": "METRIC_ANOMALY_CONDITION_TYPE_MORE_THAN_USUAL_OR_UNSPECIFIED",
          "threshold": 10,
          "ofTheLast": {
            "metricTimeWindowSpecificValue": "METRIC_TIME_WINDOW_VALUE_HOUR_1"
          },
          "forOverPct": 100,
          "minNonNullValuesPct": 50
        }
      }],
      "anomalyAlertSettings": { "percentageOfDeviation": 50 },
      "evaluationDelayMs": 0
    }
  }
}
```

**conditionType:** `METRIC_ANOMALY_CONDITION_TYPE_MORE_THAN_USUAL_OR_UNSPECIFIED`, `METRIC_ANOMALY_CONDITION_TYPE_LESS_THAN_USUAL`

**metricTimeWindowSpecificValue (ofTheLast):** `METRIC_TIME_WINDOW_VALUE_MINUTES_1_OR_UNSPECIFIED`, `..._MINUTES_5`, `..._MINUTES_10`, `..._MINUTES_15`, `..._MINUTES_20`, `..._MINUTES_30`, `..._HOUR_1`, `..._HOURS_2`, `..._HOURS_4`, `..._HOURS_6`, `..._HOURS_12`, `..._HOURS_24`, `..._HOURS_36`

### Fast-Anomaly metric alerts (preview)

Sections 10-12 are statistical metric alerts. Each one computes a band around the value of its PromQL query and triggers when the value leaves the band. They need no training: they work from the first evaluation. What they share:

- **Preview, per company.** A company without the `alerts-fast-anomaly` feature gets an error that Fast-Anomaly alerts are not enabled for this company; the user must ask support to enable it.
- **Cases only.** Leave `notificationGroup` out. The API returns 400 if `notificationGroup` has `groupByKeys`, `destinations`, `webhooks` or `router`, so these alerts cannot open one case per group. Routing labels (`entityLabels`) and `caseSettings` work as usual.
- **One rule, no override.** `rules` holds exactly one rule, and the rule has only `condition`. The alert triggers with its own `priority`.
- **No threshold.** Every condition field is optional, so `"condition": {}` is valid. A read returns the values in effect.
- **PromQL.** The query must not contain `cx_expression_var_` (a prefix the alert reserves). Group-by keys are taken from the query's `by (...)` clause when `groupByKeys` is left empty.
- **`smoothing`** (optional, default `false`): smooth the query before evaluating it, which ignores short spikes.

**sensitivity:** `FAST_ANOMALY_SENSITIVITY_HIGH` (narrowest band, triggers most often), `FAST_ANOMALY_SENSITIVITY_BALANCED` (default), `FAST_ANOMALY_SENSITIVITY_LOW` (widest band)

**window** (the lookback the band is computed from): `FAST_ANOMALY_WINDOW_1H`, `..._3H`, `..._6H`, `..._12H` (default), `..._24H`, `..._3D`, `..._7D`

### 10. Metric Sudden Change (`metricSuddenChange`)

Trigger when a metric jumps outside its own recent behavior. The band is the mean of the window, widened by its standard deviation times the sensitivity.

```json
{
  "alertDefProperties": {
    "name": "Checkout latency sudden change",
    "priority": "ALERT_DEF_PRIORITY_P2",
    "type": "ALERT_DEF_TYPE_METRIC_SUDDEN_CHANGE",
    "enabled": true,
    "metricSuddenChange": {
      "metricFilter": {
        "promql": "histogram_quantile(0.99, sum by (le, service) (rate(http_server_duration_bucket{service=\"checkout\"}[5m])))"
      },
      "rules": [{
        "condition": {
          "conditionType": "METRIC_SUDDEN_CHANGE_CONDITION_TYPE_SPIKES",
          "sensitivity": "FAST_ANOMALY_SENSITIVITY_HIGH",
          "window": "FAST_ANOMALY_WINDOW_6H"
        }
      }],
      "smoothing": true
    }
  }
}
```

**Required:** `metricFilter`, `rules` (exactly one rule with a `condition`).

**conditionType:** `METRIC_SUDDEN_CHANGE_CONDITION_TYPE_SPIKES` (above the band), `METRIC_SUDDEN_CHANGE_CONDITION_TYPE_DROPS` (below the band), `METRIC_SUDDEN_CHANGE_CONDITION_TYPE_SPIKES_OR_DROPS` (default)

### 11. Metric Forecast Drift (`metricForecastDrift`)

Trigger when a metric drifts from its own trend, before it crosses a fixed line. The band is a linear forecast from the window, plus or minus a margin relative to the forecast.

This example sets only the required fields; the condition gets its defaults (`ABOVE_OR_BELOW`, `BALANCED`, `12H`) and `smoothing` is `false`.

```json
{
  "alertDefProperties": {
    "name": "Disk usage drift",
    "priority": "ALERT_DEF_PRIORITY_P3",
    "type": "ALERT_DEF_TYPE_METRIC_FORECAST_DRIFT",
    "enabled": true,
    "metricForecastDrift": {
      "metricFilter": {
        "promql": "avg by (instance) (node_filesystem_avail_bytes)"
      },
      "rules": [{ "condition": {} }]
    }
  }
}
```

**Required:** `metricFilter`, `rules` (exactly one rule with a `condition`).

**conditionType:** `METRIC_FORECAST_DRIFT_CONDITION_TYPE_ABOVE` (above the band), `METRIC_FORECAST_DRIFT_CONDITION_TYPE_BELOW` (below the band), `METRIC_FORECAST_DRIFT_CONDITION_TYPE_ABOVE_OR_BELOW` (default)

### 12. Metric Out of Sync (`metricOutOfSync`)

Trigger when two metrics that usually move together stop doing so. Each query is scaled to its own range over the window, and the alert watches the gap between them. It evaluates only the label sets that both queries return, and its group-by keys come from query A (`metricFilter`).

```json
{
  "alertDefProperties": {
    "name": "Ingest vs. indexed out of sync",
    "priority": "ALERT_DEF_PRIORITY_P2",
    "type": "ALERT_DEF_TYPE_METRIC_OUT_OF_SYNC",
    "enabled": true,
    "metricOutOfSync": {
      "metricFilter": {
        "promql": "sum by (cluster) (rate(ingest_events_total[5m]))"
      },
      "metricFilterB": {
        "promql": "sum by (cluster) (rate(indexed_events_total[5m]))"
      },
      "rules": [{
        "condition": {
          "conditionType": "METRIC_OUT_OF_SYNC_CONDITION_TYPE_A_AHEAD",
          "window": "FAST_ANOMALY_WINDOW_24H"
        }
      }]
    }
  }
}
```

**Required:** `metricFilter` (query A), `metricFilterB` (query B), `rules` (exactly one rule with a `condition`).

**conditionType:** `METRIC_OUT_OF_SYNC_CONDITION_TYPE_A_AHEAD` (query A moves ahead of query B), `METRIC_OUT_OF_SYNC_CONDITION_TYPE_B_AHEAD` (query B moves ahead of query A), `METRIC_OUT_OF_SYNC_CONDITION_TYPE_EITHER` (default)

### 13. Tracing Immediate (`tracingImmediate`)

Trigger instantly on matching trace spans.

```json
{
  "alertDefProperties": {
    "name": "Slow API Call",
    "priority": "ALERT_DEF_PRIORITY_P2",
    "type": "ALERT_DEF_TYPE_TRACING_IMMEDIATE",
    "enabled": true,
    "tracingImmediate": {
      "tracingFilter": {
        "simpleFilter": {
          "latencyThresholdMs": "1000",
          "tracingLabelFilters": {
            "serviceName": [
              {
                "operation": "TRACING_FILTER_OPERATION_TYPE_IS_OR_UNSPECIFIED",
                "values": ["api-gateway"]
              }
            ],
            "applicationName": [],
            "operationName": [],
            "subsystemName": [],
            "spanFields": []
          }
        }
      },
      "notificationPayloadFilter": []
    }
  }
}
```

### 14. Tracing Threshold (`tracingThreshold`)

Trigger when span count crosses a threshold.

```json
{
  "alertDefProperties": {
    "name": "High Span Volume",
    "priority": "ALERT_DEF_PRIORITY_P3",
    "type": "ALERT_DEF_TYPE_TRACING_THRESHOLD",
    "enabled": true,
    "tracingThreshold": {
      "tracingFilter": {
        "simpleFilter": {
          "latencyThresholdMs": "0",
          "tracingLabelFilters": {
            "serviceName": [
              {
                "operation": "TRACING_FILTER_OPERATION_TYPE_IS_OR_UNSPECIFIED",
                "values": ["api-gateway"]
              }
            ],
            "applicationName": [],
            "operationName": [],
            "subsystemName": [],
            "spanFields": []
          }
        }
      },
      "rules": [{
        "condition": {
          "conditionType": "TRACING_THRESHOLD_CONDITION_TYPE_MORE_THAN_OR_UNSPECIFIED",
          "spanAmount": 100,
          "timeWindow": {
            "tracingTimeWindowSpecificValue": "TRACING_TIME_WINDOW_VALUE_MINUTES_5_OR_UNSPECIFIED"
          }
        }
      }],
      "notificationPayloadFilter": []
    }
  }
}
```

**conditionType:** `TRACING_THRESHOLD_CONDITION_TYPE_MORE_THAN_OR_UNSPECIFIED`

**tracingTimeWindowSpecificValue:** `TRACING_TIME_WINDOW_VALUE_MINUTES_5_OR_UNSPECIFIED`, `..._MINUTES_10`, `..._MINUTES_15`, `..._MINUTES_20`, `..._MINUTES_30`, `..._HOUR_1`, `..._HOURS_2`, `..._HOURS_4`, `..._HOURS_6`, `..._HOURS_12`, `..._HOURS_24`, `..._HOURS_36`

### 15. SLO Threshold (`sloThreshold`)

Monitor error budget consumption or burn rate. Exactly one of `errorBudget` or `burnRate` must be set.

#### Error Budget variant:

```json
{
  "alertDefProperties": {
    "name": "SLO Budget Low",
    "priority": "ALERT_DEF_PRIORITY_P2",
    "type": "ALERT_DEF_TYPE_SLO_THRESHOLD",
    "enabled": true,
    "sloThreshold": {
      "sloDefinition": { "sloId": "uuid" },
      "errorBudget": {
        "rules": [{
          "condition": { "threshold": 50 },
          "override": { "priority": "ALERT_DEF_PRIORITY_P1" }
        }]
      }
    }
  }
}
```

#### Burn Rate variant:

```json
{
  "alertDefProperties": {
    "name": "SLO Burn Rate High",
    "priority": "ALERT_DEF_PRIORITY_P1",
    "type": "ALERT_DEF_TYPE_SLO_THRESHOLD",
    "enabled": true,
    "sloThreshold": {
      "sloDefinition": { "sloId": "uuid" },
      "burnRate": {
        "rules": [{
          "condition": { "threshold": 2.0 },
          "override": { "priority": "ALERT_DEF_PRIORITY_P1" }
        }],
        "single": {
          "timeDuration": { "duration": "1", "unit": "DURATION_UNIT_HOURS" }
        }
      }
    }
  }
}
```

`unit` values: `DURATION_UNIT_UNSPECIFIED`, `DURATION_UNIT_HOURS`

---

## Important Notes

- **groupByKeys for metric alerts**: Leave empty to let the API infer from the PromQL `by` clause. If provided, keys must be in **alphabetical order** (the API infers alphabetically, not in query order).
- **Priority**: Always ask the user -- never pick a default.
- **override in rules**: The rule's own priority, using the same `ALERT_DEF_PRIORITY_*` enum values. The create API rejects a logs-threshold rule without it (400 `Required` at `rules.0.override`), so always set it. With one rule, use the alert's `priority`. `ALERT_DEF_PRIORITY_P5_OR_UNSPECIFIED` means P5 (info); it does not inherit the alert-level priority. Rules in one alert must have different priorities (the API returns 400 "Different condition rules cannot have the same priority"). Sudden Change, Forecast Drift and Out of Sync rules have no `override`: those alerts use their own `priority`.
- **notificationPayloadFilter**: List of log/span field paths to include in notifications (e.g. `["obj.field"]`).
- **Cases mode**: when copying an existing alert, keep its `routing.*` labels but do not copy `notificationGroup.router`, `destinations`, `webhooks` or `incidentsSettings` unless the user explicitly wants alert-based notifications. Sudden Change, Forecast Drift and Out of Sync alerts take no `notificationGroup` at all, `groupByKeys` included.
- **Best practice**: Fetch an existing alert with `cx alerts get <id> -o json` to see the exact response shape, then use it as a template for creating new alerts.
