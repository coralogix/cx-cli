# Charts in the terminal (`-o visualize`)

`-o visualize` draws Coralogix data as charts in the terminal. It only reads data. Every chart prints the Coralogix link of the same data under it.

```bash
cx logs 'source logs | countby $m.severity' --start now-1h -o visualize
```

## Commands

| Command | What it draws | Default time range |
|---|---|---|
| `cx logs '<query>'` | A query without aggregation: a severity histogram and the latest rows. An aggregation: a chart for the shape of the result (see [Chart shapes](#chart-shapes)). | `--start now-1h`, `--end now` |
| `cx spans '<query>'` | A query without aggregation: the latest spans as a table. An aggregation: a chart for the shape of the result. | `--start now-1h`, `--end now` |
| `cx spans --trace <trace-id>` | One trace as a waterfall. Give the full ID, or 8 or more of its first characters. | `--start now-1h`, `--end now` |
| `cx metrics query '<promql>'` | The value now: 1 value as a stat tile, more values as bars | `--time now` |
| `cx metrics query-range '<promql>'` | Lines over time. Histogram buckets (`le`) draw as a heatmap. | `--start now-1h`, `--end now` |
| `cx views get <view-id>` | The saved view's query | The view's time selection |
| `cx dashboards get <dashboard-id>` | The dashboard's sections and widgets. `--widget <title>` draws 1 widget. | The dashboard's time frame, else the last hour |
| `cx cases get <case-id>` | The case, and the chart of its alert | The case window |
| `cx alerts get <alert-id>` | The chart of the alert query, with its threshold | The last hour |

Other commands fail with `-o visualize`. `--limit` has no effect with `-o visualize`.

## Options

| Option | Commands | Description |
|---|---|---|
| `--start`, `--end` | All except `metrics query` and `cases get` | The time range. See [Time syntax](time-syntax.md). |
| `--step` | `metrics query-range` | The query step, for example `1h`. Without it, the chart picks a step for the range. |
| `--trace` | `spans` | Draw 1 trace as a waterfall |
| `--widget` | `dashboards get` | Draw only the widget with this title (not case-sensitive) |
| `--open` | All | Open the Coralogix link in the browser |

`--open`, `--trace`, `--widget`, and `--start`/`--end` on `views get`, `dashboards get` and `alerts get` need `-o visualize`.

## Chart shapes

For a DataPrime aggregation, the columns of the result select the chart:

| Result | Chart |
|---|---|
| No rows | `No data in this time range.` |
| 1 row with 1 number | A stat tile |
| A time column and number columns | Lines over time |
| A time column, 1 text column and 1 number column | 1 line for each text value |
| Text columns and 1 number column | Bars, largest first |
| Other results | A table |

## Notes under a chart

A chart can leave out data. A note under the chart tells you what it left out.

| Note | Meaning |
|---|---|
| `+N groups not drawn` | The chart draws the 8 largest lines, the 10 largest bars, or 20 bars on a dashboard. Run the same query with `-o json` to get all groups. |
| `+N more series not drawn` | A metrics chart draws 8 series |
| `the first point is not complete`, `the last point is not complete` | The time range cuts the first or the last time bucket. That bucket has less data, so it can look like a drop. |
| `N drawn, errors and slowest first` | A trace has more than 40 spans. The waterfall draws the error spans first, then the slowest spans, each with its parent spans. To get all spans, run the query in the chart header with `-o json`, for example `cx spans "filter \$d.traceID == '<trace-id>'" --limit 1000 -o json`. |
| `N of M rows` | A table draws 20 rows |
| `Too many rows for this range. Use a shorter --start.` | The query returned more than 2000 rows, so a chart of it would be wrong |

## Colours

Colours follow the terminal:

| Setting | Result |
|---|---|
| Terminal output | Colours |
| Output that is not a terminal, such as a pipe or an agent tool | No colours |
| `NO_COLOR` is set | No colours |
| `CLICOLOR_FORCE=1` | Colours, also when the output is not a terminal |

Without colours, each line of a chart uses a different mark (`*`, `+`, `x`, `o`, `#`, `@`, `%`, `&`).

## Profiles

With more than 1 profile (`-p a -p b`), `cx` draws 1 section for each profile.

## Agents

The `cx-telemetry-querying`, `cx-dashboards`, `cx-cases` and `cx-alerts` skills tell agents when to draw charts. Claude Code folds tool output, so without the Coralogix Claude Code plugin the agent copies the chart into its answer.
