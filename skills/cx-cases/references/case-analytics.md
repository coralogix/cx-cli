---
name: case-analytics
description: Fleet/aggregate analytics across many cases via the `system/labs.cases.state_updates` DataPrime dataset. Load when the user asks counts, trends, distributions or rates across cases — e.g. "MTTR last week", "how many P1 cases today", "active case count per team", "list active cases", "how long until activation on average". Do NOT load for one specific case ID - that's `single-case`. Also load it to find which cases are related and should be linked. The `alerts` and `dataprime` skills should be loaded alongside this skill.
---

# Case Analytics Skill — Fleet-level DataPrime queries over cases

## Pair with the `dataprime` skill

This skill covers two things and only two things: (1) the schema of `system/labs.cases.state_updates`, and (2) the case-counting conventions (1h minimum window, dedupe per `caseId`).
Use the schema in this skill to know **what fields exist and what they mean**, and use `dataprime` to know **how to shape the query around them**.

To suggest which cases are related and should be linked under a parent, read [link suggestions](link-suggestions.md).

## Running these queries with the CLI

Every query below runs through `cx dataprime query`. Set the window with `--start` / `--end` (relative like `now-7d` or ISO 8601). There is no `--from` flag, and the default window is only the last hour.

```bash
cx dataprime query "source system/labs.cases.state_updates
  | groupby caseId aggregate
      max_by(\$m.timestamp, caseNumber) as caseNumber,
      max_by(\$m.timestamp, title) as title,
      max_by(\$m.timestamp, status) as status,
      max_by(\$m.timestamp, priority) as priority" --start now-24h
```

Wrap the query in double quotes. String literals inside it use single quotes, and `$m` / `$d` must be escaped as `\$m` / `\$d` so the shell does not expand them. Add `-o json` when you need to parse the result.

**Keep the collapse narrow — it is the expensive step.** Every case has a row per state change plus an hourly heartbeat, so a 30-day window holds many rows per case. `dedupeby caseId` and `max_by($m.timestamp, $d)` both carry whole documents through the shuffle and can run for tens of seconds or time out. Collapse with one `max_by($m.timestamp, <field>) as <field>` per field you actually need, as above. This is how the Cases service's own list query works. Put filters on fields that are the same on every row of a case (`caseId`, `caseNumber`, generic indicator type) **before** the collapse, so fewer rows reach it. See Rule 2.

## Dataset: `system/labs.cases.state_updates`
Data for this dataset is only available from June 8th, 2026 onward. If a query requests earlier dates, inform the user that data starts from this date and adjust the query window accordingly.
A single events dataset that captures every state-change emitted by the Cases service, plus periodic **heartbeat** events for cases that are still active but otherwise inactive (so an open case still shows up inside a query window even when nothing happened to it). All queries in this skill target this dataset.

### Schema (representative event)

```json
{
  "eventLabels": {},
  "eventMetadata": {
    "timestamp": 1737017985447000000,
    "cxEventId": "0523fa80-fef0-4a7c-8d04-15a449becce5",
    "severity": "Info",
    "priorityClass": "medium",
    "entityType": "cases"
  },
  "userData": {
    "caseId": "76c411be-ff4d-4fb1-a987-5fce042deaaf",
    "caseNumber": 1234,
    "schemaVersion": 1,
    "metadata": {
      "trigger": "caseClosed",
      "change": {
        "$type": "statusChanged",
        "previousStatus": "RESOLVED",
        "currentStatus": "CLOSED"
      }
    },
    "title": "Test Case",
    "description": "This is the description of the Test Case",
    "assignee": {
      "$type": "coralogixUser",
      "coralogixUser": { "id": "test-user-id-123" }
    },
    "status": "CLOSED",
    "priority": "P4",
    "priorityDetails": { "system": "P4", "override": null },
    "category": "AVAILABILITY",
    "createdAt": 1754817300000000000,
    "activatedAt": 1754817330000000000,
    "updatedAt": 1754904300000000000,
    "acknowledgedAt": 1754817390000000000,
    "acknowledgedBy": null,
    "assignedAt": null,
    "firstInteractedAt": null,
    "firstTriggeredAt": 1754817240000000000,
    "resolvedAt": 1754903700000000000,
    "closedAt": 1754904300000000000,
    "closedBy": {
      "$type": "coralogixUser",
      "coralogixUser": { "userEmail": "test-user@coralogix.com" }
    },
    "resolutionDetails": {
      "resolutionType": "SYSTEM",
      "resolutionReason": "This was a false alert.",
      "resolvedAt": 1754903700000000000,
      "resolvedBy": { "$type": "system", "system": {} }
    },
    "kpiBreaches": {
      "breachedKpis": [
        {
          "id": "0e0a2a2b-4e6f-4f8e-9e2a-1b2c3d4e5f60",
          "createdAt": 1754817400000000000,
          "kpiType": "TIME_TO_ACKNOWLEDGE",
          "casePriority": "P4",
          "breachedAt": 1754817400000000000,
          "mitigatedAt": 1754817500000000000,
          "breachStatus": "MITIGATED"
        }
      ]
    },
    "indicators": {
      "alerts": [
        {
          "instanceId": "instance-id-1",
          "alertDefinitionId": "987e4567-e89b-12d3-a456-426614174111",
          "alertVersionId": "887e4567-e89b-12d3-a456-426614174112",
          "title": "Test CPU Alert",
          "alertType": "METRIC_THRESHOLD",
          "priority": "P4",
          "groupingType": "COMBINATION_ALERT",
          "permutations": [
            [
              { "key": "coralogix.metadata.applicationName", "value": "monitoring24",       "permutationIndex": 0 },
              { "key": "coralogix.metadata.subsystemName",   "value": "no_subsystem_name", "permutationIndex": 0 }
            ]
          ],
          "labels": { "metric": "cpu", "team": "platform" },
          "state": "TRIGGERED",
          "isNoData": false,
          "triggeredAt": 1754817240000000000,
          "resolvedAt": null,
          "alertQuery": {
            "queryString": "avg(node_cpu_seconds_total{mode=\"system\",service=\"payment-api\"}) > 0.8",
            "type": "ALERT_QUERY_PROMQL"
          }
        }
      ]
    },
    "permutations": [
      [
        { "key": "coralogix.metadata.applicationName", "value": "monitoring24",       "permutationIndex": 0 },
        { "key": "coralogix.metadata.subsystemName",   "value": "no_subsystem_name", "permutationIndex": 0 }
      ]
    ],
    "labels": {
      "metric":          ["cpu"],
      "team":            ["platform"],
      "routing.service": ["cases"]
    },
    "notificationEvidences": [
      { "type": "slack",         "evidence": { "url": "https://coralogix.slack.com/archives/C0123456789/p1754817400000200" } },
      { "type": "service_now",   "evidence": { "url": "https://coralogix.service-now.com/nav_to.do?uri=incident.do?sys_id=abc123" } },
      { "type": "generic_https" },
      { "type": "pagerduty" },
      { "type": "email" }
    ],
    "aiSummary": "CPU saturation on monitoring24 cleared after autoscaler added two pods.",
    "impactedEntities": [
      { "kind": "apmService",  "name": "payment-api", "language": "go" },
      { "kind": "apmDatabase", "name": "orders_db",   "system": "postgresql", "source": "db.name" }
    ],
    "relationship": { "type": "CHILD", "parentCaseId": "5d0b6a52-3c1e-4d9a-8f57-0a1b2c3d4e5f" },
    "muteStatus": { "MUTED": { "muteSource": "AUTOMATIC_LINKING" } },
    "context": {
      "services": [{ "value": "payment-api", "origin": "APM_SERVICE" }],
      "environments": [{ "value": "production", "origin": "APM_SERVICE" }],
      "teams": [{ "value": "platform", "origin": "OWNERSHIP_LABEL" }]
    },
    "contextValues": {
      "services": ["payment-api"],
      "environments": ["production"],
      "teams": ["platform"]
    }
  }
}
```

### Field reference (partial)

The dataset is one row per *state-update event* for a case. Because heartbeats fire for active cases, the **same `caseId` appears many times** within any window. Every analytical query must collapse to one row per case via the dedup patterns in [Hard rules](#hard-rules-always-apply) below.

#### Identity

| Field | Type | Meaning |
|---|---|---|
| `caseId` | UUID string | **Primary key.** All `groupby` / `dedupeby` operations key on this. |
| `caseNumber` | integer | Readable number behind the `CASE-<n>` ID shown in the UI. Useful for human-facing listings. |
| `title` | string | The case title. |
| `description` | string, optional | The case description written at creation. Compare it to find cases with the same error text. |

#### Event metadata (this specific state-update)

| Field | Meaning |
|---|---|
| `metadata.trigger` | What triggered this event. Drives which lifecycle timestamp got set on this row. Common values: `caseCreated`, `caseActivated`, `caseAcknowledged`, `caseAssigned`, `caseResolved`, `caseClosed`, `caseArchived`, plus a heartbeat trigger emitted periodically for still-active cases. |
| `metadata.change` | A discriminated union describing the **diff** introduced by this event. The `$type` field is the discriminator. The most common variant is `statusChanged` with `previousStatus` and `currentStatus`. Use this when you want "transitions out of X" rather than "current state == X". |

#### Status & priority

| Field | Domain | Notes |
|---|---|---|
| `status` | `PENDING_ACTIVATION` / `ACTIVE` / `ACKNOWLEDGED` / `RESOLVED` / `CLOSED` | Filter on this after dedup for "currently in X" queries. |
| `priority` | `P1` / `P2` / `P3` / `P4` / `P5` | **String**, not numeric. Use equality (`== 'P1'`). |
| `priorityDetails.system` | same as `priority` | The system-derived priority. |
| `priorityDetails.override` | same as `priority`, or `null` | If set, the user overrode the system priority. When reporting priority, the override wins; |
| `category` | `AVAILABILITY` or `SECURITY` | Filter dimension. |

#### Lifecycle timestamps

**All timestamps in `userData` are numeric nanoseconds since epoch.** Cast with `:timestamp` for arithmetic and time-unit conversion, e.g. `(resolvedAt:timestamp - createdAt:timestamp).toTimeUnit('m')`. Null when the corresponding lifecycle step hasn't happened.

| Field | Meaning |
|---|---|
| `createdAt` | Case opened. |
| `activatedAt` | Moved `PENDING_ACTIVATION → ACTIVE`. `null` if never activated. |
| `updatedAt` | Last state change (any kind). |
| `acknowledgedAt` / `acknowledgedBy` | First acknowledge timestamp + actor. |
| `assignedAt` | First assignment timestamp. |
| `firstInteractedAt` | First human interaction (comment, status change by a person). |
| `firstTriggeredAt` | When the underlying alert first fired. May be *earlier* than `createdAt`. |
| `resolvedAt` | Case resolved |
| `closedAt` / `closedBy` | Case closed (post-resolution). |

#### Alert indicators

`indicators.alerts[]` — the alerts that opened or feed this case.

Per-element fields:

| Field | Meaning |
|---|---|
| `alertDefinitionId` / `alertVersionId` | Stable IDs. Useful for joining with alert-side data via the `alerts` skill / `get_alerts_object`. |
| `priority` | Alert priority at trigger (independent of case priority). |
| `groupingType` | `STANDARD` / `COMPOSITE_ALERT` / `COMBINATION_ALERT`. The latter two mean the indicator combines multiple sub-conditions. |
| `permutations` | Per-indicator permutations list — same `[[{key, value, permutationIndex}]]` structure as the root field. Contains the actual observed label combinations that fired this indicator. |
| `state` | `TRIGGERED` (still firing) / `RESOLVED` / `NO_DATA` (signal dropped, **not** a recovery) / `MUTED`. |
| `triggeredAt` / `resolvedAt` | Indicator-side timing (different from case-level resolution). |

#### Generic indicators — non-alert sources

`indicators.genericIndicators[]` — indicators from a source that is not a Coralogix alert. This is where a case's non-alert provenance lives; there is **no top-level `source` field on a case**, so this array is the only way to tell what opened it.

| Field | Meaning |
|---|---|
| `indicatorType` | The non-alert source type. Current values: `ERROR_TRACKING` and `OLLY_SCHEDULED_TASK`. The set grows as new sources are onboarded, so treat any other value as a new source, not an error, and discover what's live with `distinct gi.indicatorType`. |
| `externalId` | The originating system's stable key for the problem. It is also the dedup key: one unresolved case per `(team, indicatorType, externalId)`, and a recurrence reopens rather than forking. |
| `instanceId` | The indicator's own UUID. |
| `status` | `TRIGGERED` / `RESOLVED`. |
| `priority` | `P1`–`P5`, indicator-side (independent of case priority). |
| `labels` | Flat `{key: value}` map. |
| `metadata` | **Free-form JSON object**, shaped by the producing system — not a string map, so values may be nested objects, numbers or lists. Deliberately separate from `labels` so source provenance does not pollute the routing namespace. |
| `entityLinks` | `vec[{url: string}]`: a list of objects, each with a single `url` field pointing at the originating entity. Read it as `gi.entityLinks[0].url`, not as a list of strings. |
| `lastTriggeredAt` / `lastResolvedAt` | Indicator-side timing. |

`metadata` is set at creation and there is no API to change it afterwards, so treat it as a fixed record of where the case came from.

**Cases opened by a given non-alert source, most recent first:**

```
source system/labs.cases.state_updates
  | explode indicators.genericIndicators into gi original preserve
  | filter gi.indicatorType == 'ERROR_TRACKING'
  | groupby caseId aggregate
      max_by($m.timestamp, caseNumber) as caseNumber,
      max_by($m.timestamp, title) as title,
      max_by($m.timestamp, status) as status,
      max_by($m.timestamp, priority) as priority,
      max_by($m.timestamp, createdAt) as createdAt,
      max_by($m.timestamp, gi.externalId) as dedup_key,
      max_by($m.timestamp, gi.metadata) as source_metadata
  | orderby createdAt desc
```

The explode and filter come **before** the collapse on purpose. A case's indicators are fixed at creation, so every row of a case carries the same `indicatorType`. Filtering first is therefore safe, and it drops every other case before the expensive per-case collapse. The collapse still runs, so the heartbeat rows that the explode duplicates are counted once.

To narrow further, reach into the metadata (`filter gi.metadata.<key> == '<value>'`) — but confirm the key name from a sample row first, since the shape is owned by the producer, not by this schema.

**Cases opened by one Olly automation.** For `OLLY_SCHEDULED_TASK`, the metadata
is `{"olly_automation": {"automation_id", "automation_title", "automation_owner"}}`.
The same values are also under the old keys, `{"olly_scheduled_task":
{"scheduled_task_id", "scheduled_task_title", "scheduled_task_owner"}}`: cases
opened before automations were renamed from scheduled tasks have only the old
keys, and newer cases will stop carrying them. So match either key. Swap the
filter in the query above for one that reads both:

```
  | filter gi.indicatorType == 'OLLY_SCHEDULED_TASK'
      && (gi.metadata.olly_automation.automation_id == '<automation-uuid>'
          || gi.metadata.olly_scheduled_task.scheduled_task_id == '<automation-uuid>')
```

Confirm the path on a sample row first, as with any metadata key.

#### Case relationships (parent / child)

`relationship` — the case's place in a parent-child hierarchy. **Absent entirely for a standalone case**, so test for null before reading it.

| Shape | Filter | Meaning |
|---|---|---|
| absent | `$d.relationship == null` | Standalone case. |
| `{"type": "PARENT"}` | `$d.relationship.type == 'PARENT'` | This case is a parent. Its children are **not** inlined — find them by querying for cases whose `relationship.parentCaseId` is this `caseId`. |
| `{"type": "CHILD", "parentCaseId": "<uuid>"}` | `$d.relationship.type == 'CHILD'` | This case is a child of that case. |

Note the discriminator is **`type`**, not `$type` — unlike `metadata.change`, `assignee` and `closedBy`, which use `$type`. This is the easiest thing to get wrong here.

Structural guarantees, which make these queries simpler than they look: a case has **at most one parent**, is **either a parent or a child but never both**, and there is no cap on children for a manual link (only automatic linking has a limit). The hierarchy is therefore exactly one level deep and cannot contain cycles.

**A parent and its children in one result:**

```
source system/labs.cases.state_updates
  | filter caseId == '<parent-uuid>' || relationship.parentCaseId == '<parent-uuid>'
  | groupby caseId aggregate
      max_by($m.timestamp, caseNumber) as caseNumber,
      max_by($m.timestamp, title) as title,
      max_by($m.timestamp, status) as status,
      max_by($m.timestamp, priority) as priority,
      max_by($m.timestamp, relationship) as relationship
  | filter caseId == '<parent-uuid>' || relationship.parentCaseId == '<parent-uuid>'
  | create rel from relationship.type
```

The filter appears twice on purpose. The first one narrows the scan to rows that were ever linked to this parent. The second runs on each case's latest state, which drops a child that has since been unlinked.

**Linking is not visible as its own event.** A link emits a state-update on both cases with `metadata.trigger == 'caseUpdated'` and no `metadata.change`, so you cannot find "when was this linked" by filtering on a trigger. Detect links from the current `relationship` value, or by diffing it across rows ordered by `$m.timestamp`.

`muteStatus` is the related signal: a child linked with muting (the default in the UI, `--mute-child` in `cx cases set-parent`) records a mute source of `AUTOMATIC_LINKING`.

#### Mute status

`muteStatus` — whether the case's notifications are suppressed. The variant is the key: `{"MUTED": {"muteSource": "AUTOMATIC_LINKING" | "USER", ...}}` or `{"UNMUTED": {}}`. Filter muted cases with `$d.muteStatus.MUTED != null`.

`muteSource` is `USER` when a person muted the case directly and `AUTOMATIC_LINKING` otherwise. A child muted by linking it under a parent with the mute option on also shows `AUTOMATIC_LINKING`, whether the link was made by hand or automatically.

#### Case context (service / environment / team)

`context.services`, `context.environments` and `context.teams` — what the case is about, as arrays of `{value, origin}` (at most 10 each). `origin` is `OWNERSHIP_LABEL`, `LABEL_HEURISTIC`, `APM_SERVICE` or `APM_DATABASE`.

`contextValues.services`, `contextValues.environments` and `contextValues.teams` — the same values as plain string arrays. Filter and group on these, with `explode` for one row per value.

- **Services and environments come only from a match in the APM service catalog**, so for many cases these arrays are empty. Empty means unknown, not "none".
- **Teams** come from the `routing.team` label or a label heuristic.
- Present only on rows published since late November 2026; older rows have neither field.

#### Permutations & labels (routing / attribution)

`permutations` — the actual observed label combinations that produced this case. Each element of `permutations` is a **permutation-group**: a list of `{key, value, permutationIndex}` objects representing one real co-occurring set of key/value pairs.

- Exists at two levels:
  - **Per-indicator** (`indicators.alerts[].permutations`): the combinations that fired a specific alert indicator.
  - **Root/case level** (`permutations`): a merged view across all indicators for the whole case.

`labels` — free-form labels. The `routing.*` prefix is the convention for routing config:
  - `routing.team` — owner team (use this for "MTTR per team" style queries).
  - `routing.environment` — env (`prod`, `staging`, …).
  - `routing.service` — service tag.

#### Notifications

`notificationEvidences[]` — per-channel record of where the case's notifications landed. The `type` field is the discriminator.

| `type` | `evidence` shape | Notes |
|---|---|---|
| `slack` | `{ url: "<workspace>.slack.com/archives/<channel>/p<ts>" }` | Verbatim permalink to thread / channel. |
| `service_now` | `{ url: "<instance>.service-now.com/nav_to.do?uri=incident.do?sys_id=<id>" }` | Incident URL. |
| `pagerduty` | may or may not have `url` | PagerDuty often records only the incident ID, not a deep URL. |
| `email` | usually no `url` | Surface recipient/distribution alias if present. |
| `generic_https` | usually no `url` | Custom HTTPS connector. |

#### Other fields

`aiSummary` is a pre-computed string. Treat it as one input among many — never the source of truth.

Also present on every row, and worth knowing because they are easy to miss:

| Field | Meaning |
|---|---|
| `caseUrl` | Deep link to the case in the console. Prefer it over building a URL by hand. |
| `labelsFlat` | The case's labels as flat `key=value` strings, which is usually easier to filter on than the nested `labels` map. |
| `muteStatus` | Whether notifications are suppressed, and why. See [Mute status](#mute-status). |
| `resolutionCode` | The structured reason a case was resolved, alongside the free-text `resolutionDetails.resolutionReason`. |
| `lastReactivatedAt` | Set when a resolved case was reopened by a recurrence of the same indicator. Non-null means this case has fired more than once. |
| `ollyAnalysis` | Olly's stored analysis of the case, when one has been generated. |
| `schemaVersion` | Payload version. Check it before relying on a field this reference does not list. |

`$m.timestamp` is the **event timestamp** (when the state-update was emitted) and is what you order by. `createdAt` (or `$d.createdAt`) is the **case creation time**.

## Hard rules (ALWAYS apply)

These three rules are non-negotiable for every query you write against `system/labs.cases.state_updates`. They exist because the dataset emits a heartbeat for active cases, so the **same caseId appears many times** within any window. Counting raw events double-counts cases.

### Rule 1 — Always provide a time range, minimum 1 hour

Every query MUST be executed with an explicit time range passed via the `time_filters` parameter. **Never query the dataset without a time range.** There is no "ever" / "all of time" semantics here: the dataset has a TTL, the scan is unbounded if you omit the window, and the result will silently reflect whatever the engine happened to load — misleading at best, wrong at worst.

The minimum window is `1h`. If the user asks for a shorter window, expand it to `1h` and tell them that the dataset is built for minimum 1h time ranges. If the user asks an open-ended "ever" / "in total" question, pick a sensible default window (`last 7d` is the default starting point for most case-state questions — active listings, current counts, recent resolutions; `last 30d` for resolution-style questions when more history is needed) and tell the user the window you assumed so they can override.

### Rule 2 — Always collapse to one row per `caseId`

Before counting, listing, or aggregating, you MUST reduce the stream to one row per case so each case is counted at most once.

**Preferred — `groupby` with one `max_by` per needed field:**

```dataprime
| groupby caseId aggregate
    max_by($m.timestamp, status) as status,
    max_by($m.timestamp, priority) as priority,
    max_by($m.timestamp, createdAt) as createdAt
```

This moves only the named columns through the shuffle. The Cases service lists cases this way. Patterns A and B below carry the whole document per row, which is fine for a short window or a single team, but on 30-day windows they can take tens of seconds or time out. Use them only when you genuinely need most of the payload.

**Pattern A — `groupby` keeping the latest event per case:**

```dataprime
| groupby caseId aggregate
    max_by($m.timestamp, $d) as latest
```

After this, the latest event payload is in `latest` (e.g. `latest.status`, `latest.priority`, `latest.createdAt`). Use this when you need the *latest known state* and want to read several fields off it.

**Pattern B — `dedupeby` keeping the most recent row:**

```dataprime
| dedupeby caseId orderby $m.timestamp desc
```

After this, the full row stays at top level (`status`, `priority`, `createdAt`, …). Use this when downstream commands read top-level fields directly.

The two patterns are interchangeable; pick whichever keeps the rest of the pipeline shortest.

### Rule 3 — When asking about a one-time lifecycle event, filter on `metadata.trigger`

Most questions about a single lifecycle moment (activation, resolution, closure, …) read better as a trigger filter than as dedup-then-filter. The trigger filter naturally excludes heartbeats *and* keeps the query simple:

```dataprime
| filter metadata.trigger == 'caseResolved'
```

This works because most lifecycle triggers fire **once per case** in the normal flow. Pick the right pattern from the table below.

| Trigger | Cardinality | Query |
|---|---|---|
| `caseCreated`, `caseActivated`, `caseResolved`, `caseClosed`, `caseArchived` | At most once | Filter alone is sufficient. |
| `caseAcknowledged` | **Can repeat** (re-acknowledge) | Filter fine for most; add `\| distinct caseId` to count cases, not events. |
| `caseAssigned` | **Can repeat** (reassignments) | Same — add `\| distinct caseId` to count cases, not events. |
| Heartbeat | Periodic | **Never** use as a lifecycle event; filter out or use Rule 2 dedup. |

**When in doubt, ask:** am I counting **events of a kind** or **cases in a state**? Events of a kind → Rule 3 (trigger filter). Cases in a state → Rule 2 (dedup to latest row).

### Dedup comes first

**Always dedup before you do anything else** (bucket, explode, aggregate). Because heartbeats repeat the full event payload — including nested arrays like `kpiBreaches.breachedKpis` and `indicators.alerts` — any operation on raw events inflates row counts by the number of heartbeats per case. This causes double-counting and can OOM on large windows.

There are two exceptions:

- A trigger-filtered query (Rule 3), where `filter metadata.trigger == '...'` already excludes heartbeats.
- A **narrowing filter on a field that is identical on every row of a case**, such as `caseId`, `caseNumber`, or a generic indicator's `indicatorType` (indicators are fixed at creation). This kind of filter should go *before* the collapse, so the collapse sees fewer rows, and the same applies to the `explode` it needs. Because the per-case collapse still follows, the heartbeat inflation cancels out. A field that changes over a case's life (`status`, `priority`, `relationship`, `assignee`) is different: a stale row can match even when the case's latest state does not. A pre-filter on such a field can still narrow the scan, but only if the same filter is repeated after the collapse.

Do not be clever or try to do it in one pass. Apart from the narrowing filters above, the first command after `source` is the per-case dedup keyed on `caseId` alone. Buckets, explodes, filters and a separate final `groupby` come after it.

- Don't fold a bucket into the dedup key: `| groupby day, caseId aggregate ...`. Dedup on `caseId` alone first, then bucket off `latest`/`last_seen`.
- Don't rely on `caseId` inside an aggregate without dedup: `| groupby kpiType, breachStatus aggregate distinct_count(caseId)` still scans heartbeats; dedup first.

## Query examples

### Time to activate

How long, on average, between case creation and activation (default window `last 7d` — adjust to the user's intent):

```dataprime
source system/labs.cases.state_updates
  | filter metadata.trigger == 'caseActivated'
  | create activation_lag from (activatedAt:timestamp - createdAt:timestamp).toTimeUnit('s')
  | aggregate avg(activation_lag) as avg_lag,
              percentile(0.5, activation_lag) as median_lag,
              max(activation_lag) as max_lag,
              count() as total_count
```

> `caseActivated` is emitted once per case, so no per-case dedup is needed here. If the user asks "ever" or "in total", expand the window deliberately (`last 30d`, `last 90d`) and tell them the window you picked — never omit it.

### Verifying resolutions

Number of distinct cases resolved in the last 30 days (counts each case at most once via `distinct`; pick an explicit window — never query "ever"):

```dataprime
source system/labs.cases.state_updates
  | filter metadata.trigger == 'caseResolved'
  | distinct caseId
  | count
```

Number of cases **currently** in `RESOLVED` (dedup by latest event per case):

```dataprime
source system/labs.cases.state_updates
  | groupby caseId aggregate
      max_by($m.timestamp, status) as currentStatus
  | filter currentStatus == 'RESOLVED'
  | count
```

### Case listing — last known state for every case

Default window `last 7d`, If the user is asking about long-running cases that may have been quiet for longer than that, widen explicitly (`last 14d`, `last 30d`) and tell them the window you used:

```dataprime
source system/labs.cases.state_updates
  | dedupeby caseId keep 1 orderby $m.timestamp desc
```

### Time-to-X bucketed over time (MTTR / MTTA)

Mean / median / p95 of a lifecycle duration, bucketed over time. Same shape for MTTR (resolve) and MTTA (acknowledge) — swap the trigger and timestamps.

```dataprime
source system/labs.cases.state_updates
  | filter metadata.trigger == 'caseResolved'
  | create ttr from (resolvedAt:timestamp - createdAt:timestamp).toTimeUnit('m')
  | create time_bucket from roundTime(resolvedAt:timestamp, 1d)
  | groupby time_bucket aggregate
      avg(ttr) as mttr,
      percentile(0.5, ttr) as median_ttr,
      percentile(0.95, ttr) as p95_ttr,
      count() as total_count
  | orderby time_bucket asc
```

> For MTTA, swap `metadata.trigger == 'caseAcknowledged'` and use `acknowledgedAt` in place of `resolvedAt`. For weekly buckets use `resolvedAt:timestamp / 7d` instead of `roundTime(...)`.

### MTBI daily

Mean time **between** incidents (i.e. between case creations), bucketed by day:

```dataprime
source system/labs.cases.state_updates
  | filter metadata.trigger == 'caseCreated'
  | create time_bucket from createdAt:timestamp / 1d
  | groupby time_bucket aggregate
      (max(createdAt:timestamp) - min(createdAt:timestamp)).toTimeUnit('m') as span_minutes,
      count() as total_count
  | create mtbi_minutes from span_minutes / (total_count - 1)
  | orderby time_bucket asc
```

> **Why this is exact, not an approximation.** The sum of consecutive gaps between events is a telescoping series: `(t2-t1) + (t3-t2) + … + (tn-t(n-1)) = tn - t1 = max - min`. So `avg gap = (max - min) / (count - 1)` matches what you'd get from averaging every individual gap. Edge case: `count == 1` yields zero gaps; guard with `if(total_count > 1, …, null)` if needed.

### Currently active cases

Count of cases currently in `ACTIVE`. Default window `last 7d`, widen if the user wants to include long-quiet cases:

```dataprime
source system/labs.cases.state_updates
  | groupby caseId aggregate
      max_by($m.timestamp, status) as currentStatus
  | filter currentStatus == 'ACTIVE'
  | count
```

List of currently active cases (one row per case via Pattern A):

```dataprime
source system/labs.cases.state_updates
  | groupby caseId aggregate
      max_by($m.timestamp, $d) as latest
  | filter latest.status == 'ACTIVE'
  | choose
      latest.caseId as caseId,
      latest.title as title,
      latest.priority as priority,
      latest.assignee as assignee,
      latest.createdAt as createdAt,
      latest.activatedAt as activatedAt
  | orderby createdAt desc
  | limit 1000
```

### Week-over-week comparison

Compare case or alert volume between two periods. Dedup per `caseId` across the full window first, then assign the period bucket from `last_seen` (see Rule 2). 

```dataprime
source system/labs.cases.state_updates
  | groupby caseId aggregate
      max_by($m.timestamp, $d) as latest,
      max($m.timestamp) as last_seen
  | create period from if(last_seen >= now() - 7d, 'this_week', 'last_week')
  | explode latest.indicators.alerts into alert original preserve
  | filter alert.state == 'TRIGGERED'
  | groupby period aggregate distinct_count(caseId) as triggering_cases
```

Notes:
- `max($m.timestamp) as last_seen` captures when the case was last seen in the window; this drives period assignment.
- For open-case counts instead of triggered alerts, replace the `explode` + `filter alert.state` lines with `| filter latest.status == 'ACTIVE' | groupby period aggregate count() as active_cases`.
- Adjust the split offset (`7d`) to match the user's intent — e.g. `30d` for month-over-month.

### MTTR / MTTA / MTBI per team

Per-team KPIs, dedup-then-explode pattern. The `labels['routing.team']` label drives team attribution; missing values bucket as `unassigned`. Default window `last 14d` — adjust to the user's intent:

```dataprime
source system/labs.cases.state_updates
  | dedupeby caseId orderby $m.timestamp desc
  | explode labels['routing.team'] into team original preserve
  | create team from if(team != null, team, 'unassigned')
  | create tta from (acknowledgedAt:timestamp - createdAt:timestamp).toTimeUnit('m')
  | create ttr from if(status == 'RESOLVED' || status == 'CLOSED',
      (resolvedAt:timestamp - createdAt:timestamp).toTimeUnit('m'),
      null)
  | create ts from createdAt:timestamp
  | groupby team aggregate
      avg(tta) as mtta,
      avg(ttr) as mttr,
      (max(ts) - min(ts)).toTimeUnit('m') as span_minutes,
      count() as total_count,
      count(if(status == 'RESOLVED' || status == 'CLOSED', 1, null)) as resolved_count,
      count(if(acknowledgedAt != null, 1, null)) as acknowledged_count
  | create mtbi from if(total_count > 1, span_minutes / (total_count - 1), null)
  | orderby mttr desc
```

### Alert discovery

List of alert definitions that opened cases recently. Explode the alerts array first, then dedup on the alert definition id:

```dataprime
source system/labs.cases.state_updates
  | dedupeby caseId orderby $m.timestamp desc
  | explode indicators.alerts into alert
  | choose alert.alertDefinitionId as id, alert.title as title
  | dedupeby id
```

### Filtering / aggregating by permutations

#### 1. Discover permutation keys and their values

```dataprime
source system/labs.cases.state_updates
| dedupeby $d.caseId orderby $m.timestamp desc
| explode permutations into perm original preserve
| explode perm into kv original preserve
| filter kv.key != null
| create k from kv.key
| create v from kv.value
| groupby k, v aggregate count() as pair_count
| groupby k aggregate collect(v) as values, count() as distinct_value_count
| orderby distinct_value_count desc
```

Then filter cases by the matching key/value using the patterns below. Some keys (e.g. geo/city) have hundreds of values — add `| filter k ~ '<key-substr>'` before the final `groupby` to scope discovery to one dimension.

#### 2. Filter by a single key/value pair

```dataprime
source system/labs.cases.state_updates
| dedupeby $d.caseId orderby $m.timestamp desc
| explode permutations into perm original preserve
| explode perm into kv original preserve
| filter kv.key ~ 'subsystemName' && kv.value == 'incident-helper'
| dedupeby $d.caseId
```

#### 3. Filter by multiple key/value pairs that must co-occur in the same permutation

Dataprime can't express "N conditions in the same exploded group" in one pass. Workaround: group on `permutationIndex` and use `count_if` per condition.

**Recommended — `inArray` subquery** (keeps full `$d` access on the outer query; no per-field `any_value` re-export needed; avoids OOM from re-exporting the whole `$d`):

```dataprime
source system/labs.cases.state_updates
| filter $d.caseId.inArray((|
  source system/labs.cases.state_updates
  | dedupeby $d.caseId orderby $m.timestamp desc
  | explode permutations into perm original preserve
  | explode perm into kv original preserve
  | groupby $d.caseId, kv.permutationIndex aggregate
    count_if(kv.key ~ 'applicationName' && kv.value == 'cx10') as application_name_hit,
    count_if(kv.key ~ 'subsystemName' && kv.value == 'incident-helper') as subsystem_name_hit
  | filter application_name_hit > 0 && subsystem_name_hit > 0
  | distinct $d.caseId
|))
| dedupeby $d.caseId
```

**Fallback — `groupby` + `any_value`** (use when you need only a few specific fields in the output; re-export each field you need via `any_value(...)`; do not re-export the whole `$d` — that OOMs):

```dataprime
source system/labs.cases.state_updates
| dedupeby $d.caseId orderby $m.timestamp desc
| explode permutations into perm original preserve
| explode perm into kv original preserve
| groupby $d.caseId, kv.permutationIndex aggregate
    count_if(kv.key ~ 'applicationName' && kv.value == 'cx10') as application_name_hit,
    count_if(kv.key ~ 'subsystemName' && kv.value == 'incident-helper') as subsystem_name_hit,
    any_value($d.caseId)     as case_id,
    any_value($d.caseNumber) as case_number,
    any_value($d.title)      as title,
    any_value($d.status)     as status,
    any_value($d.caseUrl)    as case_url,
    any_value($m.timestamp)  as timestamp
    // any_value(...) needed for every field you want to re-export/show
| filter application_name_hit > 0 && subsystem_name_hit > 0
| dedupeby case_id
```

## Best Practices
- See the query examples for default queries to base off for user questions.
- When building a query, **ALWAYS** follow the **Hard Rules**
  1. Time window ≥ `1h`.
  2. Dedup per `caseId` (Pattern A or Pattern B) before any `count` / `aggregate` that's meant to be "cases", not "events".
- Query planning:
  1. Source the dataset: `source system/labs.cases.state_updates` with a time
  2. Filter to the events you care about (e.g. `filter metadata.trigger == 'caseResolved'` for resolution analytics, or no trigger filter when you want the latest state of every case).
  3. Dedup per `caseId` if you're answering a "cases" question (Pattern A or B).
  4. Explode any array you need to fan out over (`indicators.alerts`, `kpiBreaches.breachedKpis`, `labels['routing.<key>']`, `impactedEntities`, or double-explode `permutations` → `perm` → `kv`).
  5. Aggregate / project / order / limit.
- A user's term (a service, country, application, etc.) may be a permutation key or value. When a user asks about such a term, *always* first check if it's a group by key or value using the "Discover permutation keys and their values" example.
- Hard rules: Dedup always precedes bucketing, period assignment, and derived field creation. Any `create`, `groupby`, or `explode` on raw events before dedup operates on heartbeat-inflated rows and produces wrong results. For example, in a week-over-week comparison: dedup across the full window first and derive `last_seen` from the dedup step, then assign the period bucket from `last_seen` — never use `create period from if($m.timestamp ...)` on raw events, and never use `$m.timestamp` directly for period assignment.
