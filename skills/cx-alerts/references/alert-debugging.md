# Alert Debugging

This reference helps you **diagnose** alert behavior. It builds on the `cx-alerts` skill (`SKILL.md`) for alert types,
priorities and the `cx alerts` commands, and only covers how alerts are evaluated and where to find evidence of what
the evaluator saw. Analytics (DataPrime) alerts (`ALERT_DEF_TYPE_ANALYTICS_THRESHOLD`,
`ALERT_DEF_TYPE_ANALYTICS_IMMEDIATE`) are evaluated differently: the Metric Threshold Parameters, Lucene Discrepancies
and Common Sources Of Confusion sections do not apply to them, but the `cx_alert_evaluation*` metrics and Duplicate
Alerts do.

Terminology used below:

- **Alert Definition ID**: the stable ID of an alert definition (`alertDef.id` in `cx alerts get <id> -o json`). It
  does not change when the alert is edited.
- **Alert Definition Version ID**: the ID of one version of the definition (`alertDef.alertVersionId`). Every edit
  creates a new one. Alert Events carry this ID. `cx alerts get` accepts either ID: it tries the Alert Definition ID
  first and falls back to the Version ID.
- **Permutation**: one unique combination of the alert's group-by values. Each permutation is evaluated separately.

Field paths below are from `cx alerts get <id> -o json`, under `alertDef.alertDefProperties`. The type-specific
settings sit under a key named after the alert type (`logsThreshold`, `metricThreshold`, `flow`, ...); see the type
table in [alert-schemas.md](alert-schemas.md).

## Metric Threshold Parameters

This section only describes threshold alerts with a constant threshold. Anomaly alerts ("more than usual", "less than
usual") work differently.

Metric threshold alerts are a constant source of confusion because the way Coralogix evaluates them is
unique.

The threshold condition has five main components:

- Time window (`ofTheLast`)
- Threshold
- Operator (`conditionType`). It can be "more than", "less than", etc.
- "For over" (`forOverPct`). In the UI: "for over" = 100% is called "for at least", and "for over" = 0%
  is called "at least once in"
- Missing values handling (`missingValues`), one of:
  - `minNonNullValuesPct`: the minimum required percentage of present data values ("At least N% of the timeframe must
    have values for the alert to trigger" in the UI in advanced settings)
  - `replaceWithZero`: missing data values are replaced with 0 and evaluated against the threshold like any other value.
    There are no missing samples in this mode, so the `minNonNullValuesPct` check (step 3 below) does not apply and
    "for over" is calculated against all samples in the window

The condition is evaluated the following way:

1. Alert engine gets the query result for each one-minute interval in the evaluation window
2. The results are evaluated separately for each permutation (a unique combination of group-by keys)
3. The first check is to compare the number of one-minute intervals in the result against the total number of minutes in
   the requested time window. If it's below `minNonNullValuesPct`, the alert is _automatically_ treated as "resolved".
   This step is skipped when `replaceWithZero` is used
4. The engine then checks how many of the one-minute intervals violated the threshold based on the operator
5. Then, it calculates the percentage of intervals that cross the threshold and compares that to the "for over"
   threshold. If at least one interval violates and the violating share of present intervals is greater than or equal
   to "for over", the alert is considered to be "triggered"

Note that the "for over" percentage is the share of violating samples out of present samples, while
`minNonNullValuesPct` is compared against the share of present samples out of total possible samples. So let's say
the condition has 10-minute window, 0% `minNonNullValuesPct`, and "for over" = 100%. If we only found one sample (out of
10 expected) and that sample violates the threshold, the alert would be triggered because 1 violating is 100% of
1 present, even if it's only 10% of expected samples.

At the same time, if `minNonNullValuesPct` is set to 100%, even one missing (or lagging!) sample would lead to the
alert being resolved.

## Lucene Discrepancies

Log Explorer and alerts use different implementations of Lucene. Moreover, the preview in the alert editor wizard in
the UI uses Log Explorer's logic, causing even more confusion when the results do not match.

The main discrepancy between the engines is tokenization and `.keyword` modifier handling, and regex anchors.
- Tokenization
  - Alert engine always tokenizes the values unless `.keyword` modifier is used.
  - Log Explorer might apply non-tokenized rules even if there's no `.keyword` modifier.
  - The main discrepancy is queries with regexes or wildcards that contain special characters or multiple words. Because
    of tokenization, they might be applied to the entire value in Log Explorer, but only to individual tokens in alerts.
  - If this looks like the issue, the most typical fix is to add `.keyword` to the queried fields.
- Anchors
  - Log Explorer does not anchor regexes. If you query something like `field.keyword:/value/` it would match `{ "field": "my value 2" }` in Log Explorer.
  - Alerts behave closer to Elastic/OpenSearch and expect the regex to match the **whole** value. So the example above won't match.
  - The easiest fix for a regex is to add `.*` at the beginning and the end to enforce an unanchored match (e.g.
    `msg.keyword:/.*Failed to connect.*/`).
  - Wildcard queries are anchored the same way, because they are internally turned into regular expressions (`*`
    becomes `.*`). Fix them in wildcard syntax with a leading and trailing `*` (e.g. `msg.keyword:*Failed*`); do not
    add `.*` to a wildcard, since `.` is a literal character there.

## Metric Source: `cx_alert_evaluation`

- This metric contains a record of what the alert evaluation engine had seen when it evaluated the alert query, for each
  permutation
- `cx_alert_version_id` label contains the Alert Definition Version ID of the evaluated alert
- `cx_alert_persistent_id` label contains the Alert Definition ID of the evaluated alert. For these metrics only, query
  by `cx_alert_persistent_id` rather than the Alert Definition Version ID: customers might be using an outdated version
  id during investigation, and the Alert Definition ID covers all versions
- Group-by keys appear as plain labels with sanitized, lowercase names (e.g. group-by key `CX_ENV_ID` becomes label
  `cx_env_id`). The `cx_alert_def_label_` prefix is used for the alert's entity labels (e.g. entity label
  `routing.team` becomes `cx_alert_def_label_routing_team`)
- Query it with `cx metrics query` (instant) or `cx metrics query-range` (over time); see
  [promql-guidelines.md](promql-guidelines.md). Example:

  ```bash
  cx metrics query-range 'cx_alert_evaluation{cx_alert_persistent_id="<Alert Definition ID>"}' \
    --start 2026-12-01T09:00:00Z --end 2026-12-01T11:00:00Z --step 1m
  ```

- Currently, only the following alert types support it: log threshold, metric threshold, analytics/dataprime
  (may not be available on every account)
- For log-threshold, the reported value is the count during the evaluated window, this is the value we compare against
  the threshold
- For analytics threshold, the reported value is the value of the column selected as the threshold target
- For metric-based alerts, it's more complicated. Because of the complex condition evaluation logic, there's no single
  value that encompasses everything we use to evaluate the condition. Currently, we report a quantile based on "for
  over". An approximate equivalent of what we report is the following PromQL query:
  `quantile_over_time(<quantile>, (<the original query>)[<evaluation window>:1m])`, where `<the original query>` is the PromQL query
  in the alert definition and `<evaluation window>` is the evaluation window of the condition. The quantile depends on
  the operator: for "less than" it is `forOverPct/100`, for "more than" it is `1 - forOverPct/100` (e.g. "for over" =
  100% on a "more than" alert reports the minimum over the window, since every sample must breach). The % of found samples is
  currently not reported anywhere. If customers set a high "for over", it might make it look like the evaluation metric
  is lagging by `<evaluation window>`, even if it's technically not.
- The timestamp in the metric is delayed by alert's evaluation delay (`evaluationDelayMs`). If the delay is not
  explicitly set in the definition, we use defaults: 1m for "more than" alerts, 3m for "less than" alerts.

## Metric Source: `cx_alert_evaluation_status`

- This metric contains the evaluation result for each permutation (triggered or resolved)
- This metric is supported for all alert types, but for some alert types might only have values when the state changes
- It uses the same label structure as `cx_alert_evaluation` and is queried the same way. Example:
  `cx metrics query-range 'cx_alert_evaluation_status{cx_alert_persistent_id="<Alert Definition ID>"}' --start now-6h`
- Possible values:
    - `1` - the alert is triggered
    - `2` - the alert is resolved
    - `3` - no data
- Each series also has a `cx_alert_suppression` label: `none`, `snoozed`, `rules` (muted by a suppression rule) or
  `activity-schedule` (outside the alert's schedule). Only `none` can send notifications.

## Dataset Source: `system/alerts.history`

- Notifications sent through Notification Center can be queried. Filter by the Alert Definition ID, and `choose`
  only the fields you need, since each record is a full notification:

  ```bash
  cx dataprime query "source system/alerts.history | filter \$d.alertDef.id == '<Alert Definition ID>' | choose \$m.timestamp, \$d.alert.status, \$d.alertDef.alertVersionId" \
    --start <time> --end <time>
  ```

  `$d.alertDef.alertVersionId` is the Version ID and `$d.alert.status` is `Triggered` or `Resolved`. Start with the
  default `--limit` (100) and a tight time range.
- The result is incomplete if it has exactly `--limit` rows, or if a limit warning is printed to stderr (such as
  `numberOfResultsLimitWarning`, `bytesScannedLimitWarning` or `filesReadLimitWarning`): only then narrow the time
  range or rerun with `--limit 1000`, before concluding that a notification is missing.
- If it fails, the user may not have permission to access this dataset; use the other sources.
- It only contains notifications that were sent to Notification Center. An alert configured to notify through Cases
  has no record here.

## Common Sources Of Confusion

1. Metric threshold, see the **Metric Threshold Parameters** section
2. No-Data Policy in combination with metric thresholds. `minNonNullValuesPct` takes priority over No-Data Policy, so
   any alert that had non-zero `minNonNullValuesPct` will always transition to "resolved" before No-Data Policy kicks
   in.
3. Anomaly alerts not being executed due to a missing forecast. The most common root cause is spotty historical data,
   can be validated by querying the underlying data
4. For log alerts, customers can often be confused because Log Explorer and alert evaluation results do not match.
   The most common reason is the Lucene behavior discrepancies between the engines, see the **Lucene Discrepancies** section.

## Duplicate Alerts

If a customer is trying to find duplicate alerts because they were paged multiple times for the same incident,
find alerts that got triggered at about the same time as the incident/Case they mentioned. To find them, query
cases (`system/labs.cases.state_updates`, see the `cx-cases` skill's `case-analytics.md` reference) or the
`cx_alert_evaluation_status` metric. Then fetch their definitions with `cx alerts get <id> -o json` and see if any
alerts look like they check the same thing.

Use the rest of this section to make that comparison precise. **Only report and suggest. Do not run any `cx`
command that changes state as part of this flow**: nothing that creates, updates, deletes, enables or disables
anything (alerts, suppression rules, routers, connectors), and no case action such as acknowledge, assign, resolve,
close, mute or set priority. Many of these do not ask for `--yes`, so that prompt is no guide. If the user then asks
for a change, show the exact command and run it only after they confirm it. There is no `cx alerts update`: a change to a query,
condition or notification settings is made in Coralogix (UI, API or Terraform). Never recreate an alert to edit it:
the copy gets a new Alert Definition ID and loses the original's history. Do not claim that any alert was changed
unless a command you ran changed it.

### Gate: which Alert Definitions sent the pages

Duplicate Alert Definitions always have different Alert Definition IDs. Names are not unique and never settle this:
two definitions with the same name are separate Alert Definitions, and a copy can have a different name.

- **"Does alert X have duplicates?"**, with no specific pages: go to *From one definition* below.
- **The user asks about repeated pages**: find the Alert Definition ID behind each page.
  - A Case lists the Alert Definition IDs of its alerts: `cx cases get <case-id> -o json`, under
    `case.caseIndicators.alertIndicators[].alertId` (the Version IDs are in `latestAlertVersion` and
    `alertVersions[]`). This differs from the `system/labs.cases.state_updates` dataset, where the same ID is
    `indicators.alerts[].alertDefinitionId`. An Alert Event carries a Version ID: run `cx alerts get <version-id> -o json`
    and use `alertDef.id` of the result. `cx alerts events --alert-version-id <version-id> --start <time> --end <time>`
    lists the events of one version.
  - With only a name: find the candidates with `cx alerts list --name "<term>" -o json`, then run the co-trigger query
    in *Finding candidates* over the time of the pages, restricted to those IDs
    (`cx_alert_persistent_id=~"<id1>|<id2>"`). Only candidates confirmed this way, or by a Case or
    `system/alerts.history`, count as behind the pages. Other alerts that fired in the window are not the pages the user
    asked about. `--name` returns every definition whose name contains the term, but a definition with another name can
    page on the same signal, so a name search alone never shows that every page came from one Alert Definition.
  - With no name and no ID: use the co-trigger query over the time of the pages to find the candidates.
  - If you cannot tie the pages to Alert Definitions, say so and ask the user for a Case or an Alert Event.

- **Every page comes from the same Alert Definition ID** (also when the Version IDs differ): this is not a
  duplicate-definition question. Repeated activity from one Alert Definition comes from retriggering, group-by
  permutations, Cases or notification delivery. Do not compare definitions here. Say that the pages come from one
  Alert Definition, then find how it notified. The mode is set only by whether `notificationGroup.router` exists
  (see `SKILL.md`); `incidentsSettings` alone does not decide it.
  - **Alerts mode** (`notificationGroup.router` is set): the alert sends its own notifications through the routers.
    `incidentsSettings.minutes` is the retriggering period and `incidentsSettings.notifyOn` says whether a resolve
    also notifies. Query `system/alerts.history` for the notifications that were sent, and
    `cx_alert_evaluation_status` to tell retriggering of one permutation from separate permutations.
  - **Cases mode** (the default, no `notificationGroup.router`): notifications follow the alert's cases. Query
    `system/labs.cases.state_updates` for cases of this Alert Definition (`indicators.alerts[].alertDefinitionId`)
    over the time of the pages; see the `cx-cases` skill's `case-analytics.md` reference. "None found" counts only if
    the query succeeded. The dataset has a TTL: if the pages are older than the oldest record the dataset returns, say
    that the case history doesn't reach back that far. For a case that covers the pages:
    - `cx cases notifications <case-id> -o json` lists the case's deliveries over its whole life. Each entry is one
      router's delivery (`attempted.router.routerName`) with its connector attempts in `attempted.attempts[]`. Keep
      the entries whose `timestamp` matches the time of the pages. Only an entry in `attempted.attempts[]` whose
      `outcome` holds `success` reached a destination: `failure`, `noRouterMatched` and `noNotificationCreated` sent
      nothing. Count those successful attempts, not entries or routers: two or more at the time of the pages are the
      direct evidence of a double page; name the router and the connector (`attempts[].connector.connectorName`) of
      each. With `-o text` the attempts are already flattened into one row per connector, and a successful attempt is
      a row with status `Success`.
    - One case can page more than once through its delivery setup alone: one router can send to several
      connectors, every router whose rules match the alert's
      `routing.*` labels picks it up (`cx notifications routers list`, then `cx notifications routers get <id>`), and
      the alert's `caseSettings.destinations` connectors are notified in addition to the routers.
    - `cx cases get` and `cx cases events list` show its lifecycle (retriggering, reopening, priority changes).
  - **Legacy direct notifications**, in either mode: `notificationGroup.destinations` and `notificationGroup.webhooks`
    are sent by the alert itself, without a router, so they are a delivery path of their own alongside the above.
  - If no source has a record of the pages, or a query fails, say that the delivery path could not be determined; do
    not guess it.
- **More than one Alert Definition ID**: compare those definitions, with the steps below.

Similar names or nearby trigger times only make two alerts candidates. They never prove duplication on their own.

### Finding candidates

`cx alerts list -o json` returns every alert definition with `id`, `name`, `type` (the wire value without
`ALERT_DEF_TYPE_`, in title case: `"Logs Threshold"`, `"Metric Threshold"`, `"Flow"`, and
`"Logs Immediate Or Unspecified"` for logs immediate), `enabled`, `status` and `last_triggered_time`, but not the
query. Filter it with `jq`, then fetch the candidates with `cx alerts get`. Do not fetch every definition of a large
account.

- **From an incident, Case or "I was paged twice"**: use the co-triggering method above, in a bounded window around
  the incident time in UTC (e.g. ±15 minutes). Aggregate inside the query, so that one alert with many permutations
  cannot flood the output and push out the alert you are looking for:

  ```bash
  cx metrics query 'count by (cx_alert_persistent_id) (min_over_time(cx_alert_evaluation_status{cx_alert_suppression="none"}[30m]) == 1)' \
    --time <end of the window, RFC3339>
  ```

  returns each Alert Definition with a permutation that was triggered and not suppressed during the window. For some
  alert types (such as logs immediate and flow alerts) a status sample is written only when the engine produces an
  alert event, so they may have no sample inside the window even while still firing. To find those, also evaluate
  `count by (cx_alert_persistent_id) (last_over_time(cx_alert_evaluation_status{cx_alert_suppression="none"}[24h]) == 1)`
  with `--time` at the start of the window. Definitions found only this way are possibly still active, not shown to
  have paged in the window. Fetch per-permutation detail only for the candidates, by adding
  `cx_alert_persistent_id="<Alert Definition ID>"` to the selector.
- **From one definition ("does alert X have duplicates?")**: fetch it with `cx alerts get <id> -o json`, then filter
  the list for its type and 2–3 distinctive terms from its name or query (duplicates often have different names):

  ```bash
  cx alerts list -o json | jq '.[] | select(.type == "Metric Threshold") | select(.name | test("checkout|payment"; "i"))'
  ```

  A definition of another type can also page on the same signal, so always run at least one of these name filters
  without the type filter. A flow alert built on it is usually named differently, so also fetch the `"Flow"` alerts
  and keep those whose `flow.stages[].flowStagesGroups.groups[].alertDefs[].id` contains its Alert Definition ID
  (without `not: true`).
- **Across the account ("find duplicate alerts")**: do not try to compare everything in one pass. Ask the user to narrow
  it (service, team label, alert type, priority), or start from recently triggered definitions
  (`jq 'map(select(.last_triggered_time != null and .last_triggered_time >= "<start of range, RFC3339>"))'`) and work
  through one alert type at a time. Tell the user which subsets you checked.

Deduplicate the candidates by Alert Definition ID, then fetch each one with `cx alerts get <id> -o json`.

### Comparing two definitions

Compare in this order:

1. **Alert type** (`type`). A different type does not decide the relationship on its own: the same query and filters
   under two types (e.g. logs immediate and logs threshold "more than 0") page on the same logs, which is an overlap
   that explains a double page. A flow alert has no query of its own: its stages reference other Alert Definitions
   (`flow.stages[].flowStagesGroups.groups[].alertDefs[].id`). If one candidate is a flow alert whose stages reference
   the other candidate's Alert Definition ID (without `not: true`), report the pair as Overlapping: the stage alert
   notifies by itself and the flow alert notifies again. Putting the stage alert in phantom mode is the usual owner
   decision.
2. **Query and signal**, from the type-specific object: the Lucene query (`logsFilter.simpleFilter.luceneQuery`) plus
   application, subsystem and severity filters (`logsFilter.simpleFilter.labelFilters`) for log alerts, or the PromQL
   query (`metricFilter.promql`) for metric alerts. Then compare the signal fields, which select what is counted or
   tracked: every other field of the type-specific object except `rules` and the notification-only fields
   (`notificationPayloadFilter`, and the Logs Ratio display names `numeratorAlias` and `denominatorAlias`), plus
   `rules[].condition.keypathToTrack` (Logs New Value). For example: `uniqueCountKeypath` and `maxUniqueCountPerGroupByKey` (Logs Unique Count); the
   `numerator` and `denominator` filters and `groupByFor` (Logs Ratio, which has no `logsFilter`; a missing `groupByFor`
   means `LOGS_RATIO_GROUP_BY_FOR_BOTH_OR_UNSPECIFIED`); and `tracingFilter` (tracing alerts). Compare `numerator`,
   `denominator` and `tracingFilter` with the query rules below. If the query is the same but a signal field differs,
   the pair is Overlapping, never a duplicate. Normalize whitespace and label order before comparing. Reorder AND/OR
   terms only inside a parenthesized group, or a whole query, that uses a single operator. When AND and OR are mixed
   without parentheses, compare the query as written: `checkout AND error OR timeout` and
   `checkout OR timeout AND error` match different logs. If you can't prove two queries equal, treat them as
   Overlapping and ask the owner. If one query's scope strictly contains the other's (e.g. an extra subsystem filter),
   the definitions overlap. An SLO alert (`sloThreshold`) has no query of its own: compare the SLO it points to
   (`sloThreshold.sloDefinition.sloId`) and its rules (burn rate or error budget, with their thresholds and windows).
   Two SLO alerts on the same SLO ID with the same rules are duplicates; a burn-rate alert and an error-budget alert on
   the same SLO overlap, which is the usual pairing. If `cx slos get <sloId>` cannot find the SLO, say that the alerts
   point to an SLO that no longer exists.
3. **Group-by keys** (`groupByKeys`; for metric alerts, also the `by (...)` clause of the PromQL query).
4. **Condition** (`rules[].condition`): operator (`conditionType`), threshold and time window; for metric alerts also
   `forOverPct` and `missingValues`; the evaluation delay (`evaluationDelayMs`); and no-data handling
   (`noDataPolicy` / `undetectedValuesManagement`). The same query with different thresholds or windows is an
   overlap, often a deliberate severity ladder (e.g. P3 at 100, P1 at 500). The same query with different no-data
   handling is also an overlap: one of them may be meant to fire when data stops.
5. **Context**. It never decides the relationship on its own, but it changes the recommendation:
   - `enabled`: a disabled copy is low priority
   - a definition that `cx alerts get` cannot find may have been deleted: it can explain a past page, but it is never
     a removal candidate; say that it could not be found
   - `activeOn`: definitions with non-overlapping schedules cannot page at the same time
   - `phantomMode`: the alert does not create events or cases, so it cannot explain a double page, but its definition
     can still duplicate another one
   - `priority`, `entityLabels`, `notificationGroup`, `incidentsSettings`, `notificationPayloadFilter` and the Logs
     Ratio aliases: different destinations or retriggering
     may be intentional

### Classifying the relationship

| Relationship | Meaning | Suggested action |
|---|---|---|
| Exact duplicate | Identical apart from name, IDs and timestamps, including priority, labels and notification settings | Keep one, remove the others |
| Functional duplicate | Same type, normalized query and signal fields, group-by keys and condition; differs in name, formatting, priority, labels or notification settings | Ask the owner first, since a different destination may be intentional; then keep one, merging the other's notification settings into it |
| Overlapping | One definition's scope contains the other's; or the same query, but the type, signal fields, group-by keys or any condition field differ (threshold, window, `forOverPct`, `missingValues`, evaluation delay, no-data handling) | Report only; it may be intentional, so ask the owner |
| Distinct | Different queries (for SLO alerts, different SLOs): different signals that fired together because of the same incident | No action |

Evidence is reported separately from the relationship. A field missing from the definition is unset and takes its
default (e.g. a missing evaluation delay means the default in the `cx_alert_evaluation` section); it is not a
difference. If a field is set on one definition and missing on the other, and its default is not listed here, treat it
as a difference (Overlapping). `noDataPolicy` on one and `undetectedValuesManagement` on the other also count as
different no-data handling. If a definition could not be fetched, say so (e.g. "Could not compare: Alert Definition
`<id>` could not be fetched") instead of guessing a relationship.

### Output

For each pair or group report: the names and Alert Definition IDs, the relationship and your confidence, a table of
what matches and what differs, the co-trigger timestamps in UTC when you started from an incident, and the suggested
action. If you found nothing, list the candidate sets you checked.
