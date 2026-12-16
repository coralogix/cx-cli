# Case Triage

Two modes: **the queue** (no case named: what should I look at next?) and **one case** (is its priority right, who can help?). Triage only reads; a change of priority or assignee goes through the `cx-cases` skill and its confirmation.

Every query follows [`case-analytics.md`](case-analytics.md): the `system/labs.cases.state_updates` dataset, an explicit `--start` and one row per `caseId`. Run the queries as written: change only the quoted scope value, IDs and `--start`. Without `--strict-fields-validation`: fields missing in a window are expected, and only warn. A readable ID `CASE-391946` is `caseNumber == 391946`; `cx cases get` takes it as is. Cases of the same alert share an alert definition ID: match them by that ID, not by title, because different alerts can share a title.

**Team, service and environment** come from `contextValues`; when that is empty, from the matching `routing.*` label. Context services and environments are often empty even on new cases.

**Live read and dataset row.** `cx cases get <id> -o json` is current; the dataset lags. The live read is wrapped in `.case` and its enums carry a prefix; it has no `acknowledgedBy`, `closedBy` or `lastReactivatedAt`, so take those from the dataset row. Their fields differ:

| Live (`cx cases get`) | Dataset row |
|---|---|
| `caseIndicators.alertIndicators[].alertId` | `indicators.alerts[].alertDefinitionId` |
| `caseIndicators.alertIndicators[].renderedDescription` | `indicators.alerts[].description` |
| `caseIndicators.alertIndicators[].state` (`INDICATOR_STATE_TRIGGERED`) | `indicators.alerts[].state` (`TRIGGERED`) |
| `assignee.email` | `assignee.coralogixUser.id` |
| `priority` (`CASE_PRIORITY_P1`), `status` (`CASE_STATUS_ACTIVE`) | `priority` (`P1`), `status` (`ACTIVE`) |
| `kpiBreaches.breachedKpis[].breachStatus` (`BREACH_STATUS_BREACHED`), `.kpiType` (`KPI_TYPE_TIME_TO_RESOLVE`) | the same path, `BREACHED`, `TIME_TO_RESOLVE` |
| `muted` | `muteStatus.MUTED` (not null when muted) |

**People.** Show them by email. Slack and incident.io actions carry it (`slackUser.slackUserEmail`, `incidentIoUser.incidentIoUserEmail`). A Coralogix user is a UUID (`assignee.coralogixUser.id`; `acknowledgedBy` / `closedBy` `coralogixUser.userEmail`, a UUID despite its name): match it to `user_id` in `cx iam users search --all -o json` (`--all` needs cx newer than 0.1.38; without it only the first 300 users come back). That lookup needs a permission many keys lack; if it is denied, show the UUID and never guess a name.

**Not an incident.** Only when an alert's description says it fires all the time by design, such as a test or a watchdog meant to always fire. A "heartbeat lost" or dead-man's-switch alert is a real incident. Never decide on a keyword or a title alone.

## The queue — "what should I look at next?"

**1. Scope.** Use the team, service, environment or label the request names. If it names none, ask once which team they are on, or which service, environment or label to focus on, and end your turn. If nobody can answer (a script or scheduled run), or the answer is none or "everything", triage every open case and say which scope you used.

Filter values are exact (`'falkor'` matches, `'Falkor'` does not). For a team, first list the teams that have open cases and use the value that matches the user's name, ignoring case:

```
source system/labs.cases.state_updates
| dedupeby caseId orderby $m.timestamp desc
| filter status == 'ACTIVE' || status == 'ACKNOWLEDGED'
| create teams from if(arrayLength(contextValues.teams) > 0, contextValues.teams, labels['routing.team'])
| explode teams into team original preserve
| filter team != null
| groupby team aggregate distinct_count(caseId) as openCases
| orderby openCases desc
```

No match: say so and show this list. The scope filter in the ranking query below (`create inScope`, in both places) is then one of:

- team: `if(arrayLength(contextValues.teams) > 0, contextValues.teams, labels['routing.team']).arrayContains('<team>')`
- service: `if(arrayLength(contextValues.services) > 0, contextValues.services, labels['routing.service']).arrayContains('<service>')`
- environment: `if(arrayLength(contextValues.environments) > 0, contextValues.environments, labels['routing.environment']).arrayContains('<env>')`
- any other label: `labels['<key>'].arrayContains('<value>')`
- everything: `true`

**2. Rank** with `--start now-1d`: an open case writes a `caseIdle` row every hour, so a day finds all of them. Children are worked through their parent, so only parents and unlinked cases are ranked; a parent is in scope when it or any of its open children is.

Every signal adds to one `score`, so no single one decides: priority (P1 40 down to P5 0), 15 when any KPI is breached (they measure how long a case went untouched, not its impact), 5 per open child (up to 4), 2 per impacted entity (up to 10), 5 per service and per environment (up to 3 each), and 10 when nobody is assigned or has acknowledged it. Age takes 2 a day after the first day, up to 30, counted from the case's last reactivation: a P1 open for two weeks is rarely a live incident. Muted cases go last. Ties go to a firing case, then more impacted entities, then the newest.

```
source system/labs.cases.state_updates
| dedupeby caseId orderby $m.timestamp desc
| filter status == 'ACTIVE' || status == 'ACKNOWLEDGED'
| create inScope from if(arrayLength(contextValues.teams) > 0, contextValues.teams, labels['routing.team']).arrayContains('payments')
| join left (|
    source system/labs.cases.state_updates
    | dedupeby caseId orderby $m.timestamp desc
    | filter (status == 'ACTIVE' || status == 'ACKNOWLEDGED') && relationship.type == 'CHILD'
    | create inScope from if(arrayLength(contextValues.teams) > 0, contextValues.teams, labels['routing.team']).arrayContains('payments')
    | groupby relationship.parentCaseId as parentCaseId aggregate
        count() as openChildren,
        count_if(inScope) as scopedChildren
  |) on left=>caseId == right=>parentCaseId into children
| filter relationship.type != 'CHILD' && (inScope || children.scopedChildren > 0)
| create person from firstNonNull(assignee.coralogixUser.id, acknowledgedBy.coralogixUser.userEmail,
    acknowledgedBy.incidentIoUser.incidentIoUserEmail, acknowledgedBy.slackUser.slackUserEmail)
| create alertList from if(arrayLength(indicators.alerts) > 0, indicators.alerts, [null])
| explode alertList into alert original preserve
| join left (|
    source system/labs.cases.state_updates
    | dedupeby caseId orderby $m.timestamp desc
    | filter status == 'ACTIVE' || status == 'ACKNOWLEDGED'
    | create person from firstNonNull(assignee.coralogixUser.id, acknowledgedBy.coralogixUser.userEmail,
        acknowledgedBy.incidentIoUser.incidentIoUserEmail, acknowledgedBy.slackUser.slackUserEmail)
    | filter person != null
    | explode indicators.alerts into alert original preserve
    | groupby alert.alertDefinitionId as alertDefinitionId aggregate
        collect(concat('CASE-', caseNumber:string, ' ', person), distinct=true, limit=3) as workedBy
  |) on left=>alert.alertDefinitionId == right=>alertDefinitionId into worked
| create workedElsewhere from arrayRemove(worked.workedBy, firstNonNull(concat('CASE-', caseNumber:string, ' ', person), ''))
| create kpiList from if(arrayLength(kpiBreaches.breachedKpis) > 0, kpiBreaches.breachedKpis, [null])
| explode kpiList into kpi original preserve
| create openKpi from if(kpi.breachStatus == 'BREACHED', kpi.kpiType, null)
| groupby caseId aggregate
    any_value(caseNumber) as caseNumber,
    any_value(title) as title,
    any_value(priority) as priority,
    any_value(status) as status,
    any_value(person) as person,
    any_value(person != null || status == 'ACKNOWLEDGED') as owned,
    any_value(muteStatus.MUTED != null) as muted,
    any_value(firstNonNull(lastReactivatedAt:timestamp, firstTriggeredAt:timestamp, createdAt:timestamp)) as startedAt,
    any_value(arrayLength(if(arrayLength(contextValues.services) > 0, contextValues.services, labels['routing.service']))) as services,
    any_value(arrayLength(if(arrayLength(contextValues.environments) > 0, contextValues.environments, labels['routing.environment']))) as environments,
    any_value(arrayLength(impactedEntities)) as impactedEntities,
    any_value(contextValues) as context,
    any_value(firstNonNull(children.openChildren, 0)) as openChildren,
    any_value(workedElsewhere) as workedElsewhere,
    distinct_count(if(alert.state == 'TRIGGERED', alert.alertDefinitionId, null)) as firingAlerts,
    collect(openKpi, distinct=true, ignoreNulls=true) as openKpis
| create daysOpen from floor((toUnixTime(now(), 'ms') - toUnixTime(startedAt, 'ms')) / 86400000)
| create score from
    case_equals { priority, 'P1' -> 40, 'P2' -> 30, 'P3' -> 20, 'P4' -> 10, _ -> 0 }
    + if(arrayLength(openKpis) > 0, 15, 0)
    + 5 * min(openChildren, 4)
    + 2 * min(firstNonNull(impactedEntities, 0), 10)
    + 5 * min(firstNonNull(services, 0), 3)
    + 5 * min(firstNonNull(environments, 0), 3)
    + if(owned, 0, 10)
    - min(2 * max(daysOpen - 1, 0), 30)
| create old from startedAt < now() - 30d
| filter !old
| orderby muted asc, score desc, firingAlerts desc, impactedEntities desc, startedAt desc
| limit 20
```

`person` is whoever is assigned or acknowledged the case. `owned` also covers a case acknowledged by an API key, which has no person. `workedElsewhere` lists other open cases of the same alert ID that someone is on, with that person, from any team. Run the query a second time with `filter old` and `limit 10` for cases open over 30 days since they started or last reopened: by then nobody is working them as an incident. Still firing (`firingAlerts > 0`), it is a chronic alert to fix or tune; otherwise its alert resolved and the case was left open.

**3. Answer** with the top 3 to 5 cases, one line each: readable ID, title, score and what makes it up, status, and who is on it. Then:

- Read each listed case live. Drop one that is no longer open; move one that is not an incident to the end, with that reason.
- A P1 open for days: say it is likely chronic and worth checking whether it is still an incident.
- Muted: say so; nobody is notified about it.
- Run `cx cases notifications <id> <id> ... -o json` once for the listed cases. A case with only `noRouterMatched` or `noNotificationCreated` got no delivery from a case router; say so, and that its alert may still notify through its own notification settings.
- Recommend the first remaining case and say why.
- List the old cases apart, chronic or left open.

**Someone is already on it.** When a listed case has `workedElsewhere`, say so on its line and name the person: "CASE-358853, same alert, acknowledged by dana@example.com". Suggest linking under their case with [link suggestions](link-suggestions.md) instead of starting a second investigation.

**Nothing open** in scope: say so, then show the scope's recurring alerts over the last 7 days (`--start now-7d`), worth fixing at the source:

```
source system/labs.cases.state_updates
| dedupeby caseId orderby $m.timestamp desc
| filter if(arrayLength(contextValues.teams) > 0, contextValues.teams, labels['routing.team']).arrayContains('payments')
| explode indicators.alerts into alert original preserve
| filter alert.alertDefinitionId != null
| groupby alert.alertDefinitionId as alertDefinitionId aggregate
    any_value(alert.title) as alert,
    distinct_count(caseId) as cases,
    min(priority) as topPriority,
    max(updatedAt:timestamp) as lastSeen
| orderby cases desc
| limit 5
```

## One case — priority and who can help

Read the case live; if that is denied, use its latest dataset row and say it may lag.

**Priority.** Recommend keep, raise or lower, with the reasons, from:

- related open cases: the anchored query in [link suggestions](link-suggestions.md); offer to link them as that reference says, and name anyone already on one of them. When their priorities differ from this case's and this case's own signals do not explain it, recommend matching them.
- `kpiBreaches.breachedKpis[]`: an open breach (`BREACHED`, not `MITIGATED`)
- `impactedEntities`, services and environments
- its alerts' own `priority` and `state`
- `priorityDetails.override`: someone or something chose this priority; say so first
- whether it is muted, and its deliveries (`cx cases notifications <id> -o json`), read as in the queue
- whether it is not an incident

To change it, use `cx cases set-priority` (or `clear-priority`) as the `cx-cases` skill says, with its confirmation.

**Who can help.** People who worked earlier cases of the same alert over the last 30 days (`--start now-30d`), one run per alert ID. Every row counts, not only each case's latest, so earlier assignees are found too:

```
source system/labs.cases.state_updates
| explode indicators.alerts into alert original preserve
| filter alert.alertDefinitionId == '61b83f0d-bb87-45e3-a758-b141a577b319'
| create person from firstNonNull(assignee.coralogixUser.id,
    acknowledgedBy.coralogixUser.userEmail, acknowledgedBy.incidentIoUser.incidentIoUserEmail, acknowledgedBy.slackUser.slackUserEmail,
    closedBy.coralogixUser.userEmail, closedBy.slackUser.slackUserEmail)
| filter person != null
| groupby person aggregate
    distinct_count(caseId) as cases,
    collect(caseNumber, distinct=true, limit=5) as caseNumbers,
    max(updatedAt:timestamp) as lastSeen
| orderby cases desc
| limit 5
```

`person` is an email or a Coralogix UUID (see People). Add the case's own team and the assignees of related open cases. Nobody found: run it again with the case's team filter in place of the alert filter; still nobody, say so and name the team. Offer to assign with `cx cases assign`.

**What next.** Point to:

1. the runbook, if the alert's description links one
2. the investigation in [single-case](single-case.md): the alert's query and the impacted entities, to tell a real incident from noise
3. linking related cases, or handing it to whoever is already on the same alert
