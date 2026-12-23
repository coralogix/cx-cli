# Coralogix Dashboard JSON - Widget Templates

Copy these templates when generating a dashboard. **Always replace every UUID** (`id.value`, query `id`) with a freshly generated UUID, and adapt queries to the target service.

For query-language rules:

- Dashboard-specific gotchas (`${__range}` vs `${__rate_interval}`, `promqlQueryType`, widget filters): [`query-syntax.md`](query-syntax.md).
- Full DataPrime syntax: `cx-dataprime` skill → `skills/cx-dataprime/references/dataprime-reference.md`.
- Full PromQL reference: `cx-metrics-query` skill → `skills/cx-metrics-query/references/promql-guidelines.md`.

> A stat (one number, no arc) is a `dynamic` widget with a `stat` visualization, for metrics, logs, spans and DataPrime alike (see *Widget: dynamic*). A typed `gauge` draws an arc from `min` to `max`, so use it only for a value with a known range: a percentage, or use of a known capacity. On a total such as bytes ingested or a request count the arc means nothing.

> Every query below must pass live verification via `cx metrics query` / `cx logs` / `cx spans` before deploy - see SKILL.md Phase 5.

---

## Top-level skeleton

```json
{
  "id": "<21-char-nanoid>",
  "name": "<Service> - <Purpose>",
  "layout": {
    "sections": [
      { "id": {"value": "<uuid>"}, "rows": [ ... ], "options": { "custom": { "name": "Section name", "collapsed": false, "color": {"predefined": "SECTION_PREDEFINED_COLOR_UNSPECIFIED"} } } }
    ]
  },
  "variables": [],
  "variablesV2": [],
  "filters": [ /* see "Top-level filters" below */ ],
  "relativeTimeFrame": "172800s",
  "annotations": [],
  "off": {},
  "actions": []
}
```

A row always looks like:

```json
{
  "id": {"value": "<uuid>"},
  "appearance": {"height": 19},
  "widgets": [ /* 1–2 charts or tables per row; up to 4 stat or gauge widgets */ ]
}
```

A row of stat widgets can be lower: `"appearance": {"height": 12}`.

Every widget type accepts an optional `"description": "<one sentence>"` next to `title`, for what the title leaves open: what is counted, what is excluded.

---

## Widget: gauge (value with a known range)

Use for a headline number from a metrics query that has a known range: a percentage, a success rate, use of a known capacity. A total or count with no upper bound is a metrics stat (*Widget: dynamic* → "One row, one number").

Gauge `min` and `max` must be numeric and `min < max`. This API constraint applies even when `thresholdType` is `THRESHOLD_TYPE_ABSOLUTE`; use a real range such as `0..100` for percentages, a known capacity/limit when available, or a max above the highest threshold.

```json
{
  "id": {"value": "<uuid>"},
  "title": "Success Rate",
  "definition": {
    "gauge": {
      "query": {
        "metrics": {
          "promqlQuery": {
            "value": "100 * sum(increase(foo_success_total[${__range}])) / clamp_min(sum(increase(foo_success_total[${__range}])) + sum(increase(foo_failure_total[${__range}])), 1)"
          },
          "aggregation": "AGGREGATION_UNSPECIFIED",
          "filters": [],
          "editorMode": "METRICS_QUERY_EDITOR_MODE_TEXT",
          "promqlQueryType": "PROM_QL_QUERY_TYPE_INSTANT"
        }
      },
      "min": 0,
      "max": 100,
      "showInnerArc": true,
      "showOuterArc": true,
      "unit": "UNIT_PERCENT",
      "thresholds": [
        {"from": 0,  "color": "var(--c-visualization-red-05)"},
        {"from": 80, "color": "var(--c-visualization-yellow-05)"},
        {"from": 95, "color": "var(--c-visualization-green-05)"}
      ],
      "dataModeType": "DATA_MODE_TYPE_HIGH_UNSPECIFIED",
      "thresholdBy": "THRESHOLD_BY_UNSPECIFIED",
      "decimal": 2,
      "thresholdType": "THRESHOLD_TYPE_ABSOLUTE",
      "legend": {"isVisible": true, "columns": [], "groupByQuery": true, "placement": "LEGEND_PLACEMENT_AUTO"},
      "legendBy": "LEGEND_BY_GROUPS",
      "displaySeriesName": false,
      "decimalPrecision": false
    }
  }
}
```

A count of errors or DLQ messages has no upper bound, so it is a stat, not a gauge: see the error-count thresholds under *Widget: dynamic* → "One row, one number".

**For a DataPrime-driven count (e.g. error log count):** don't put DataPrime in a typed `gauge`. Use a `dynamic` widget with a `stat` visualization ("One row, one number" under *Widget: dynamic*).

---

## Widget: pieChart

Use for small-cardinality breakdowns (≤8 slices) from a metrics query.

```json
{
  "id": {"value": "<uuid>"},
  "title": "Messages Per Env",
  "definition": {
    "pieChart": {
      "query": {
        "metrics": {
          "promqlQuery": {"value": "sum by (subsystem_name) (increase(foo_total[${__range}]))"},
          "filters": [],
          "groupNames": ["subsystem_name"],
          "editorMode": "METRICS_QUERY_EDITOR_MODE_TEXT",
          "promqlQueryType": "PROM_QL_QUERY_TYPE_INSTANT",
          "aggregation": "AGGREGATION_UNSPECIFIED"
        }
      },
      "maxSlicesPerChart": 8,
      "minSlicePercentage": 1,
      "stackDefinition": {"maxSlicesPerStack": 4},
      "labelDefinition": {"labelSource": "LABEL_SOURCE_INNER", "isVisible": true, "showName": true, "showValue": true, "showPercentage": true},
      "showLegend": true,
      "unit": "UNIT_UNSPECIFIED",
      "colorScheme": "classic",
      "dataModeType": "DATA_MODE_TYPE_HIGH_UNSPECIFIED",
      "decimal": 2,
      "legend": {"isVisible": true, "columns": [], "groupByQuery": true, "placement": "LEGEND_PLACEMENT_AUTO"},
      "hashColors": false,
      "decimalPrecision": false,
      "showTotal": false
    }
  }
}
```

---

## Widget: lineChart

Use for anything over time from a metrics query (rates, latencies, counts per bucket).

A range vector here uses `${__rate_interval}` (with `rate`) or `${__interval}` (with `increase`): see [`query-syntax.md`](query-syntax.md) §1.

```json
{
  "id": {"value": "<uuid>"},
  "title": "Latency P95 by Stage",
  "definition": {
    "lineChart": {
      "legend": {"isVisible": true, "columns": [], "groupByQuery": true, "placement": "LEGEND_PLACEMENT_AUTO"},
      "tooltip": {"showLabels": false, "type": "TOOLTIP_TYPE_ALL"},
      "queryDefinitions": [
        {
          "id": "<uuid>",
          "query": {
            "metrics": {
              "promqlQuery": {"value": "histogram_quantile(0.95, sum by (le, stage) (rate(foo_latency_bucket[${__rate_interval}])))"},
              "filters": [],
              "editorMode": "METRICS_QUERY_EDITOR_MODE_TEXT",
              "seriesLimitType": "METRICS_SERIES_LIMIT_TYPE_BY_SERIES_COUNT"
            }
          },
          "seriesNameTemplate": "{{stage}}",
          "seriesCountLimit": "20",
          "unit": "UNIT_SECONDS",
          "scaleType": "SCALE_TYPE_LINEAR",
          "isVisible": true,
          "colorScheme": "classic",
          "resolution": {"bucketsPresented": 96},
          "dataModeType": "DATA_MODE_TYPE_HIGH_UNSPECIFIED",
          "decimal": 2,
          "hashColors": false,
          "decimalPrecision": false,
          "intervalResolution": {"auto": {"minimumInterval": "15s", "maximumDataPoints": 96}}
        }
      ],
      "stackedLine": "STACKED_LINE_UNSPECIFIED",
      "connectNulls": false
    }
  }
}
```

- For counts (not latency) use `"unit": "UNIT_UNSPECIFIED"`. For a latency metric in milliseconds use `"UNIT_MILLISECONDS"`; see *Unit enum quick-reference*.
- `seriesNameTemplate` names each line after a label of the result: `"{{stage}}"`, or `"{{service_name}} {{status}}"` for two grouping labels. Set it whenever the query has a `by (...)` clause; otherwise the legend shows the raw label set.
- Multiple lines in the same panel: add more objects to `queryDefinitions` (each with its own `id`), and give each a `"name"` (`"p50"`, `"p95"`, `"p99"`) next to `id` and a `seriesNameTemplate` that starts with the same text (`"p95"`, or `"p95 {{stage}}"` when grouped). Otherwise the legend shows `Query 1`, `Query 2`. Keep `"groupByQuery": true` in the `legend`: the `name` is then the heading over that query's lines.

---

## Widget: dynamic

The widget for tables and for charts over a logs, spans or DataPrime query. A `dynamic` widget has one or more `queryDefinitions` and a `visualization` that says how to draw the result. Never emit the legacy `dataTable` widget.

- **Set `visualization` to the chart the data calls for.** A `table` visualization is the neutral default and is right only for raw rows the user wants to read. Do not ship a wall of tables.
- **A visualization maps the query's output columns.** Alias every projection and aggregation in the query (`aggregate count() as error_count`) and reference the alias in the visualization's fields.
- **A `queryDefinitions[].id` is a plain string**, unlike widget and row ids, which are `{"value": ...}`.
- **Set `dataModeType` to `DATA_MODE_TYPE_ARCHIVE`** on logs, spans and DataPrime queries (see "Tier (`dataModeType`) quick-reference" below). Metrics queries are not tiered.

| Query returns | `visualization` |
|---|---|
| One row, one number | `stat`, or `gauge` when the value has a known range (percent, capacity) |
| One number per category, not a top-N list | `verticalBars` or `horizontalBars` (long labels); `pieChart` only when the values add up to a whole (counts, never latencies, percentiles or rates) |
| One number per time bucket | `timeSeriesLinesMulti` (`timeSeriesBars` for counts per bucket) |
| Series per time bucket per category | `timeSeriesLinesMulti` with `categoryFields` set |
| Raw log or span rows; top-N lists (`topk`, `top`, any ranked listing) | `table` |

A top-N result is one number per category, so it also fits the bar and pie rows. It is still a `table`: set `visualization: {"table": ...}` explicitly rather than leaving the choice open. A pie of a top-N is wrong (the slices are not parts of a whole), and for latencies or rates it is meaningless.

**Raw rows** (e.g. last errors). Show the log text as `$d as body`, the whole user data. Don't pick one field such as `$d.message`: the field name differs per team, and a missing field renders as `null`:

```json
{
  "id": {"value": "<uuid>"},
  "title": "Last errors",
  "definition": {
    "dynamic": {
      "queryDefinitions": [
        {
          "id": "<uuid>",
          "query": {"dataprime": {"dataprimeQuery": {"text": "source logs | filter $m.severity == ERROR || $m.severity == CRITICAL | orderby $m.timestamp desc | choose $m.timestamp as timestamp, $m.severity as severity, $l.subsystemname as service, $d as body"}, "dataModeType": "DATA_MODE_TYPE_ARCHIVE"}}
        }
      ],
      "visualization": {"table": {"columns": [{"field": {"keypath": ["timestamp"], "scope": "DATASET_SCOPE_USER_DATA"}}, {"field": {"keypath": ["severity"], "scope": "DATASET_SCOPE_USER_DATA"}}, {"field": {"keypath": ["service"], "scope": "DATASET_SCOPE_USER_DATA"}}, {"field": {"keypath": ["body"], "scope": "DATASET_SCOPE_USER_DATA"}}], "settings": {"rowStyle": "ROW_STYLE_ONE_LINE"}}}
    }
  }
}
```

**Metrics-backed table** (e.g. top accounts by count). Every column of a PromQL result is `DATASET_SCOPE_USER_DATA`, labels included, and the value column is `value` (not the legacy `#value`). A column that does not match is silently dropped, and if none match the table ignores the stored order:

```json
{
  "id": {"value": "<uuid>"},
  "title": "Top Accounts by Message Count",
  "definition": {
    "dynamic": {
      "queryDefinitions": [
        {
          "id": "<uuid>",
          "query": {"metrics": {"promqlQuery": {"value": "sort_desc(topk(10, sum by (account_id) (increase(foo_total[${__range}]))))"}, "promqlQueryType": "PROM_QL_QUERY_TYPE_INSTANT", "editorMode": "METRICS_QUERY_EDITOR_MODE_TEXT"}}
        }
      ],
      "visualization": {"table": {
        "columns": [{"field": {"keypath": ["account_id"], "scope": "DATASET_SCOPE_USER_DATA"}}, {"field": {"keypath": ["value"], "scope": "DATASET_SCOPE_USER_DATA"}}],
        "rules": [
          {"id": {"value": "<uuid>"}, "name": "Account", "ruleScope": {"field": {"keypath": ["account_id"], "scope": "DATASET_SCOPE_USER_DATA"}}, "properties": [{"id": {"value": "<uuid>"}, "definition": {"columnDisplayName": "Account"}}]},
          {"id": {"value": "<uuid>"}, "name": "Messages", "ruleScope": {"field": {"keypath": ["value"], "scope": "DATASET_SCOPE_USER_DATA"}}, "properties": [{"id": {"value": "<uuid>"}, "definition": {"columnDisplayName": "Messages"}}]}
        ]
      }}
    }
  }
}
```

**Row order.** A table shows rows in the order the query returns them, and `topk` returns its rows in no set order. Wrap a ranked PromQL query in `sort_desc(...)` (`sort(...)` for lowest first), as above. A DataPrime table ends with `| orderby <alias> desc`. A joined table sets `settings.columnSort` instead (see *Joined table* below), because the join does not keep the order of any one query.

**Column headers.** A table heads each column with its key: a PromQL label name (`cx_alert_def_name`), `value`, or `<query-id>_value` in a joined table. Give each such column a readable header with a `columnDisplayName` rule, as above: one rule per column, scoped to the column's keypath. List in `columns` only what the reader needs: leave out IDs that repeat a name already shown. A DataPrime table can instead alias its columns in the query (`groupby $l.subsystemname as subsystem`).

**Joined table** (several metrics per container, service or host, one row each). Use one `metrics` query per value column, all grouped by the same label. The table joins the rows on that label:

```json
{
  "id": {"value": "<uuid>"},
  "title": "Container resources",
  "definition": {
    "dynamic": {
      "queryDefinitions": [
        {
          "id": "<memory-query-uuid>",
          "name": "Memory limit",
          "query": {"metrics": {"promqlQuery": {"value": "sum by (container_id) (k8s_container_memory_limit_By{container_id!=\"\"})"}, "promqlQueryType": "PROM_QL_QUERY_TYPE_INSTANT", "editorMode": "METRICS_QUERY_EDITOR_MODE_TEXT"}}
        },
        {
          "id": "<cpu-query-uuid>",
          "name": "CPU request",
          "query": {"metrics": {"promqlQuery": {"value": "sum by (container_id) (k8s_container_cpu_request__cpu_{container_id!=\"\"})"}, "promqlQueryType": "PROM_QL_QUERY_TYPE_INSTANT", "editorMode": "METRICS_QUERY_EDITOR_MODE_TEXT"}}
        }
      ],
      "visualization": {"table": {
        "columns": [
          {"field": {"keypath": ["container_id"], "scope": "DATASET_SCOPE_USER_DATA"}},
          {"field": {"keypath": ["<memory-query-uuid>_value"], "scope": "DATASET_SCOPE_USER_DATA"}},
          {"field": {"keypath": ["<cpu-query-uuid>_value"], "scope": "DATASET_SCOPE_USER_DATA"}}
        ],
        "rules": [
          {"id": {"value": "<uuid>"}, "name": "Container", "ruleScope": {"field": {"keypath": ["container_id"], "scope": "DATASET_SCOPE_USER_DATA"}}, "properties": [
            {"id": {"value": "<uuid>"}, "definition": {"columnDisplayName": "Container"}}
          ]},
          {"id": {"value": "<uuid>"}, "name": "Memory limit", "ruleScope": {"field": {"keypath": ["<memory-query-uuid>_value"], "scope": "DATASET_SCOPE_USER_DATA"}}, "properties": [
            {"id": {"value": "<uuid>"}, "definition": {"columnDisplayName": "Memory limit"}},
            {"id": {"value": "<uuid>"}, "definition": {"units": {"unit": "UNIT_BYTES_IEC", "decimalPrecision": 2, "allowAbbreviation": true}}}
          ]},
          {"id": {"value": "<uuid>"}, "name": "CPU request", "ruleScope": {"field": {"keypath": ["<cpu-query-uuid>_value"], "scope": "DATASET_SCOPE_USER_DATA"}}, "properties": [
            {"id": {"value": "<uuid>"}, "definition": {"columnDisplayName": "CPU request"}},
            {"id": {"value": "<uuid>"}, "definition": {"thresholds": {
              "type": "THRESHOLD_TYPE_ABSOLUTE",
              "values": [
                {"from": 0,   "color": "var(--c-visualization-green-600)"},
                {"from": 0.1, "color": "var(--c-visualization-yellow-600)"},
                {"from": 0.2, "color": "var(--c-visualization-red-600)"}
              ]
            }}}
          ]}
        ],
        "settings": {
          "rowStyle": "ROW_STYLE_ONE_LINE",
          "columnSort": {"field": {"keypath": ["<memory-query-uuid>_value"], "scope": "DATASET_SCOPE_USER_DATA"}, "orderDirection": "ORDER_DIRECTION_DESC"},
          "columnWidths": [{"columnName": "UserData/container_id", "width": 320}]
        }
      }}
    }
  }
}
```

- **Value column key.** With two or more metrics queries, each value column is `<query-id>_value`: the `id` of its `queryDefinitions[]` entry plus `_value`. Use that key in `columns`, in `ruleScope` and in `columnSort`. Plain `value` matches nothing here, and `cx dashboards check` does not report it. With one metrics query in the widget, the column stays `value`.
- **Join key.** Rows join on the text columns that every query returns under the same name. Group every query by the same labels, and rename a label that differs with `label_replace`. When the queries share no such column, the table is empty.
- **Rows.** A row that one query lacks still shows, with that cell empty. Exclude series without the label (`{container_id!=""}`): they cannot join, so each adds a row of its own. For a top-N, limit every query, not only the ranked one: `<other query> and on (container_id) topk(10, <ranked query>)`.
- **DataPrime.** One query with several aggregates (`aggregate count() as requests, count_if(...) as errors`) needs no join. If you do join DataPrime queries, give each value its own alias and use the alias as the key.

**Units, thresholds, sort and widths.** These work in every `table`, with one query or several:

- A rule styles the columns its `ruleScope` matches. Each entry in `properties` sets exactly one thing (`columnDisplayName`, `units`, `thresholds`, `alignment`, ...), so a column with a header and a unit has two entries.
- `units` takes `unit`, `decimalPrecision` (an integer) and `allowAbbreviation`: `true` shows `134217728` in `UNIT_BYTES_IEC` as `128MiB`.
- `thresholds` colours the cell. With `THRESHOLD_TYPE_ABSOLUTE`, `from` is the value itself. With `THRESHOLD_TYPE_RELATIVE`, `from` is a percentage of the range `min`..`max`, so set both: `"min": 0, "max": 1` and `"from": 10` start the colour at `0.1`.
- `settings.columnSort` sorts by one column. `orderDirection` is `ORDER_DIRECTION_ASC` or `ORDER_DIRECTION_DESC`. Omit `columnSort` for a table with no sort.
- `settings.columnWidths` is in pixels. Its `columnName` is the column key with the prefix `UserData/`, unlike the keypaths elsewhere.

**One number per time bucket** (error count over time). The field mapping sits in `queryDisplaySettings[]`, keyed by the query definition's `id` (`<query-uuid>`, the same value in both places). The single-query `timeSeriesLines` is deprecated:

```json
{
  "id": {"value": "<uuid>"},
  "title": "Errors over time",
  "definition": {
    "dynamic": {
      "queryDefinitions": [
        {
          "id": "<query-uuid>",
          "query": {"dataprime": {"dataprimeQuery": {"text": "source logs | filter $m.severity == ERROR | groupby roundTime($m.timestamp, 5m) as bucket aggregate count() as error_count"}, "dataModeType": "DATA_MODE_TYPE_ARCHIVE"}}
        }
      ],
      "visualization": {"timeSeriesLinesMulti": {"queryDisplaySettings": [{"queryId": "<query-uuid>", "temporalField": {"keypath": ["bucket"], "scope": "DATASET_SCOPE_USER_DATA"}, "valueFields": [{"keypath": ["error_count"], "scope": "DATASET_SCOPE_USER_DATA"}]}]}}
    }
  }
}
```

**Several queries in one dynamic chart.** Add one `queryDefinitions[]` entry per query, each with its own `id` and `name`, and one `queryDisplaySettings[]` entry per `id`. The `legend` sits inside the visualization object and groups the series under the query names:

```json
"visualization": {"timeSeriesLinesMulti": {
  "legend": {"isVisible": true, "columns": [], "groupByQuery": true, "placement": "LEGEND_PLACEMENT_AUTO"},
  "queryDisplaySettings": [...]
}}
```

**One number per category** (errors by service):

```json
{
  "id": {"value": "<uuid>"},
  "title": "Errors by service",
  "definition": {
    "dynamic": {
      "queryDefinitions": [
        {
          "id": "<uuid>",
          "query": {"dataprime": {"dataprimeQuery": {"text": "source logs | filter $m.severity == ERROR | groupby $l.subsystemname as service aggregate count() as error_count"}, "dataModeType": "DATA_MODE_TYPE_ARCHIVE"}}
        }
      ],
      "visualization": {"horizontalBars": {"categoryFields": [{"keypath": ["service"], "scope": "DATASET_SCOPE_USER_DATA"}], "valueField": {"keypath": ["error_count"], "scope": "DATASET_SCOPE_USER_DATA"}}}
    }
  }
}
```

**One row, one number** (total errors). For a metrics total, the query is a `metrics` query as in the metrics-backed table above, and the value field is `value`: `"valueFields": [{"keypath": ["value"], "scope": "DATASET_SCOPE_USER_DATA"}]`, with a `unit` such as `UNIT_BYTES`.

```json
{
  "id": {"value": "<uuid>"},
  "title": "Total errors",
  "definition": {
    "dynamic": {
      "queryDefinitions": [
        {
          "id": "<uuid>",
          "query": {"dataprime": {"dataprimeQuery": {"text": "source logs | filter $m.severity == ERROR | aggregate count() as error_count"}, "dataModeType": "DATA_MODE_TYPE_ARCHIVE"}}
        }
      ],
      "visualization": {"stat": {"valueFields": [{"keypath": ["error_count"], "scope": "DATASET_SCOPE_USER_DATA"}]}}
    }
  }
}
```

A stat query returns one column, the one the stat shows. Helper columns (`aggregate count() as requests, count_if(...) as errors | create error_rate from ...`) make the tile draw a legend over the number and colour it by the wrong threshold: end such a query with `| choose error_rate`.

A stat takes a unit and thresholds like a gauge does. For a latency in milliseconds that turns yellow at 1 second and red at 2:

```json
"visualization": {"stat": {
  "valueFields": [{"keypath": ["p95_ms"], "scope": "DATASET_SCOPE_USER_DATA"}],
  "unit": "UNIT_MILLISECONDS",
  "decimalPrecision": 0,
  "thresholds": [
    {"from": 0,    "color": "var(--c-visualization-green-05)"},
    {"from": 1000, "color": "var(--c-visualization-yellow-05)"},
    {"from": 2000, "color": "var(--c-visualization-red-05)"}
  ],
  "thresholdType": "THRESHOLD_TYPE_ABSOLUTE",
  "thresholdBy": "THRESHOLD_BY_BACKGROUND"
}}
```

For a count of bad things (errors, DLQ messages), keep the default unit (`UNIT_UNSPECIFIED`), green at 0, yellow from 1, red from 10:

```json
"visualization": {"stat": {
  "valueFields": [{"keypath": ["error_count"], "scope": "DATASET_SCOPE_USER_DATA"}],
  "thresholds": [
    {"from": 0,  "color": "var(--c-visualization-green-05)"},
    {"from": 1,  "color": "var(--c-visualization-yellow-05)"},
    {"from": 10, "color": "var(--c-visualization-red-05)"}
  ],
  "thresholdType": "THRESHOLD_TYPE_ABSOLUTE",
  "thresholdBy": "THRESHOLD_BY_BACKGROUND"
}}
```

Span durations (`$m.duration`) are in microseconds: either divide by 1000 in the query and use `UNIT_MILLISECONDS`, or keep the raw value and use `UNIT_MICROSECONDS`.

The bar and time-series visualizations take `unit` too: at the top level of `horizontalBars` / `verticalBars` / `timeSeriesBars`, and per entry of `queryDisplaySettings[]` in `timeSeriesLinesMulti`.

---

## Opt-in per-series color overrides

Add `colorOverrides` only when the user explicitly requests a custom color for a series. Use this example for a request to color `failure` red dashboard-wide. Add the field to the dashboard object alongside `layout`.

```json
{
  "colorOverrides": {
    "failure": {"preset": "SERIES_COLOR_RED_600"}
  }
}
```

For a chart or query override, add the same map to the object at the corresponding path in the widget's `definition`.

| Chart | Object containing `colorOverrides` |
|---|---|
| Bar, horizontal bar, or pie | `barChart`, `horizontalBarChart`, or `pieChart` |
| Line chart | Each selected `lineChart.queryDefinitions[]` entry |
| Dynamic multi-query lines | The `dynamic.visualization.timeSeriesLinesMulti.queryDisplaySettings[]` entry whose `queryId` matches the query definition's `id` |
| Other supported dynamic charts | The selected `dynamic.visualization` object under `timeSeriesLines`, `timeSeriesBars`, `pieChart`, `horizontalBars`, `horizontalBarsMulti`, `verticalBars`, or `verticalBarsMulti` |

- Match keys exactly, including case. Use the original series name before any name template. For an existing Semantic color scheme, use the value of the group-by field used for coloring when available. Use observed query values or the keys from a saved override on the same chart to confirm the match.
- A matching chart or query preset takes precedence over a dashboard preset. The chart falls back to its automatic coloring when neither scope supplies a matching preset. A missing `preset` or `SERIES_COLOR_UNSPECIFIED` counts as no preset at that scope.
- Use a published `SeriesColor` enum name for `preset`, such as `SERIES_COLOR_RED_600`, `SERIES_COLOR_GREEN_600`, or `SERIES_COLOR_BLUE_500`. Remove a key to clear its override at that scope. A matching override at another scope can still apply.

[Widget color guide](https://coralogix.com/docs/user-guides/custom-dashboards/widgets/legend-configuration-for-widgets/#per-series-color-override) · [Dashboard API v5](https://coralogix.com/docs/api-reference/v5/dashboard-service/)

---

## Top-level filters

Add one entry per slicing dimension the user named. Users fill in `values` at view time.

A filter narrows only widgets of its own source: the `metrics` filters below narrow PromQL widgets and leave logs, spans and DataPrime widgets unchanged. Add a filter only when it applies to most widgets of the dashboard. A filter the user did not name shows as an empty chip above the dashboard, also when the data has many clusters or tenants, so with no named dimension emit `"filters": []`.

**Exclude non-prod environments** (replace the example values with whatever the target deployment actually uses, e.g. `["dev", "staging", "test"]`):

```json
{
  "source": {
    "metrics": {
      "label": "subsystem_name",
      "operator": {"notEquals": {"selection": {"list": {"values": ["<non-prod-env-1>", "<non-prod-env-2>"]}}}}
    }
  },
  "enabled": true,
  "collapsed": false,
  "id": {"value": "<uuid>"}
}
```

**User-fillable slicing filter**:

```json
{
  "source": {
    "metrics": {
      "label": "account_id",
      "operator": {"equals": {"selection": {"list": {"values": []}}}}
    }
  },
  "enabled": true,
  "collapsed": false,
  "id": {"value": "<uuid>"}
}
```

---

## Section template

```json
{
  "id": {"value": "<uuid>"},
  "rows": [ /* rows go here */ ],
  "options": {
    "custom": {
      "name": "Errors",
      "collapsed": true,
      "color": {"predefined": "SECTION_PREDEFINED_COLOR_UNSPECIFIED"}
    }
  }
}
```

Set `collapsed: true` for logs/debug sections and any section that isn't the dashboard's primary purpose.

---

## Tier (`dataModeType`) quick-reference

`dataModeType` lives **per widget** under the widget's definition (e.g. `definition.gauge.dataModeType`, `definition.dynamic.queryDefinitions[].query.<logs|spans|dataprime>.dataModeType`, `definition.lineChart.queryDefinitions[].dataModeType`). It controls which storage tier the widget reads from at render time.

| Value | When |
|---|---|
| `DATA_MODE_TYPE_ARCHIVE` | **default** for every logs, spans and DataPrime widget — Archive ("Monitoring" in the UI) holds all ingested logs and spans |
| `DATA_MODE_TYPE_HIGH_UNSPECIFIED` | Frequent Search — only when the user asks for it, or when the account has no archive (`cx archive logs get` shows `isActive: false`). It holds only data that TCO routes to the high-priority tier, so other data renders empty |

Logs, spans and DataPrime widgets ship with `DATA_MODE_TYPE_ARCHIVE`. On an account with no archive, change them all to `DATA_MODE_TYPE_HIGH_UNSPECIFIED`. Set it on **every** such widget, not just the dashboard root. The metrics templates above keep `DATA_MODE_TYPE_HIGH_UNSPECIFIED`, because metrics are not tiered.

---

## Unit enum quick-reference

Set the unit that matches the value the query returns; the widget formats it, so the title stays free of units.

| Value | When |
|---|---|
| `UNIT_UNSPECIFIED` | raw counts, unitless ratios |
| `UNIT_NUMBER` | explicit integer count, typed `gauge` only. `lineChart`, `pieChart` and `dynamic` visualizations use `UNIT_UNSPECIFIED` for counts |
| `UNIT_NANOSECONDS`, `UNIT_MICROSECONDS`, `UNIT_MILLISECONDS`, `UNIT_SECONDS` | durations and latency, in the unit the query returns |
| `UNIT_PERCENT_ZERO_HUNDRED` | a percentage already on a 0–100 scale (`100 * errors / total`) |
| `UNIT_PERCENT_ZERO_ONE` | a ratio on a 0–1 scale (`errors / total`), shown as a percentage |
| `UNIT_PERCENT` | a value shown as a percentage of the widget's `min`..`max`. Fits a typed `gauge` with `min: 0, max: 100` |
| `UNIT_BYTES`, `UNIT_KBYTES`, `UNIT_MBYTES`, `UNIT_GBYTES` | sizes, decimal (1000-based) |
| `UNIT_BYTES_IEC`, `UNIT_KIBYTES`, `UNIT_MIBYTES`, `UNIT_GIBYTES` | sizes, binary (1024-based) |
| `UNIT_USD`, `UNIT_USD_CENTS`, `UNIT_EUR`, `UNIT_EUR_CENTS` | money |
| `UNIT_CUSTOM` | anything else: set `"customUnit": "req/s"` next to it |

---

## Threshold type

- `THRESHOLD_TYPE_ABSOLUTE` - thresholds compared against the raw value. Use for success rates and fixed-meaning counts.
- `THRESHOLD_TYPE_RELATIVE` - thresholds as % of min/max. Use when the scale is arbitrary.

Default to `ABSOLUTE` for rates and DLQ counts; `RELATIVE` only when the absolute scale is unknown.
