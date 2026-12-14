# Case Triage

Two modes: **the queue** (no case named: what should I look at next?) and **one case** (is its priority right, who can help?). Triage only reads; a change of priority or assignee goes through the `cx-cases` skill and its confirmation.

Every query follows [`case-analytics.md`](case-analytics.md): the `system/labs.cases.state_updates` dataset, an explicit `--start` and one row per `caseId`. A readable ID `CASE-391946` is `caseNumber == 391946`; `cx cases get` takes it as is. Cases of the same alert share an alert definition ID: match them by that ID, never by title, because different alerts can share a title.

**Live read and dataset row.** `cx cases get <id> -o json` is current; the dataset lags. Their fields differ:

| Live (`cx cases get`) | Dataset row |
|---|---|
| `caseIndicators.alertIndicators[].alertId` | `indicators.alerts[].alertDefinitionId` |
| `caseIndicators.alertIndicators[].renderedDescription` | `indicators.alerts[].description` |
| `caseIndicators.alertIndicators[].state` (`INDICATOR_STATE_TRIGGERED`) | `indicators.alerts[].state` (`TRIGGERED`) |
| `assignee.email` | `assignee.coralogixUser.id` |
| `priority` (`CASE_PRIORITY_P1`), `status` (`CASE_STATUS_ACTIVE`) | `priority` (`P1`), `status` (`ACTIVE`) |

**People.** Show them by email. Slack and incident.io actions carry it (`slackUser.slackUserEmail`, `incidentIoUser.incidentIoUserEmail`). A Coralogix user is a UUID (`assignee.coralogixUser.id`; `acknowledgedBy` / `closedBy` `coralogixUser.userEmail`, a UUID despite its name): match it to `user_id` in `cx iam users search --all -o json`. That lookup needs a permission many keys lack; if it is denied, show the UUID and never guess a name.

**Not an incident.** Only when an alert's description says it fires all the time by design, such as a test or a watchdog meant to always fire. A "heartbeat lost" or dead-man's-switch alert is a real incident. Never decide on a keyword or a title alone.

## The queue — "what should I look at next?"

**1. Scope.** Use the team, service, environment or label the request names. If it names none, triage every open case, say so, and offer to narrow; do not stop to ask.

Filter values are exact (`'falkor'` matches, `'Falkor'` does not). For a team, first list the teams that have open cases and use the value that matches the user's name, ignoring case:

```
source system/labs.cases.state_updates
| dedupeby caseId orderby $m.timestamp desc
| filter status == 'ACTIVE' || status == 'ACKNOWLEDGED'
| explode contextValues.teams into contextTeam original preserve
| explode labels['routing.team'] into routingTeam original preserve
| create team from firstNonNull(contextTeam, routingTeam)
| filter team != null
| groupby team aggregate distinct_count(caseId) as openCases
| orderby openCases desc
```

No match: say so and show this list. The scope filter in the ranking query below (`create inScope`, in both places) is then one of:

- team: `contextValues.teams.arrayContains('<team>') || labels['routing.team'].arrayContains('<team>')`
- service: `contextValues.services.arrayContains('<service>') || labels['routing.service'].arrayContains('<service>')`
- environment: `contextValues.environments.arrayContains('<env>') || labels['routing.environment'].arrayContains('<env>')`
- any other label: `labels['<key>'].arrayContains('<value>')`
- everything: `true`

**2. Rank** with `--start now-1d`: an open case writes a `caseIdle` row every hour, so a day finds all of them. Children are worked through their parent, so only parents and unlinked cases are ranked; a parent is in scope when it or any of its open children is.

```
source system/labs.cases.state_updates
| dedupeby caseId orderby $m.timestamp desc
| filter status == 'ACTIVE' || status == 'ACKNOWLEDGED'
| create inScope from contextValues.teams.arrayContains('payments') || labels['routing.team'].arrayContains('payments')
| join left (|
    source system/labs.cases.state_updates
    | dedupeby caseId orderby $m.timestamp desc
    | filter (status == 'ACTIVE' || status == 'ACKNOWLEDGED') && relationship.type == 'CHILD'
    | create inScope from contextValues.teams.arrayContains('payments') || labels['routing.team'].arrayContains('payments')
    | groupby relationship.parentCaseId as parentCaseId aggregate
        count() as openChildren,
        count_if(inScope) as scopedChildren
  |) on left=>caseId == right=>parentCaseId into children
| filter relationship.type != 'CHILD' && (inScope || children.scopedChildren > 0)
| explode indicators.alerts into alert original preserve
| explode kpiBreaches.breachedKpis into kpi original preserve
| create openKpi from if(kpi.breachStatus == 'BREACHED', kpi.kpiType, null)
| groupby caseId aggregate
    any_value(caseNumber) as caseNumber,
    any_value(title) as title,
    any_value(priority) as priority,
    any_value(status) as status,
    any_value(assignee.coralogixUser.id) as assignee,
    any_value(firstTriggeredAt:timestamp) as startedAt,
    any_value(arrayLength(impactedEntities)) as impactedEntities,
    any_value(contextValues) as context,
    any_value(firstNonNull(children.openChildren, 0)) as openChildren,
    distinct_count(if(alert.state == 'TRIGGERED', alert.alertDefinitionId, null)) as firingAlerts,
    collect(openKpi, distinct=true, ignoreNulls=true) as openKpis,
    distinct_count(openKpi) as openKpiBreaches
| create old from startedAt < now() - 30d
| orderby old asc, priority asc, openKpiBreaches desc, openChildren desc, impactedEntities desc, startedAt asc
| limit 20
```

`old` marks a case open for over 30 days: by then nobody is working it as an incident. Still firing (`firingAlerts > 0`), it is a chronic alert to fix or tune; otherwise its alert resolved and the case was left open.

**3. Answer** with the top 3 to 5 cases that are not `old`, one line each: readable ID, title, priority, why it ranks there (open KPI breaches by type, open children, impacted entities, services and environments), status and assignee. Order ties as the query does, then `ACTIVE` before `ACKNOWLEDGED` and unassigned before assigned. Read each listed case live: drop one that is no longer open, and move one that is not an incident to the end with that reason. Recommend the first remaining case and say why. List `old` cases apart, chronic or left open.

**Nothing open** in scope: say so, then show the scope's recurring alerts over the last 7 days, worth fixing at the source:

```
source system/labs.cases.state_updates
| dedupeby caseId orderby $m.timestamp desc
| filter contextValues.teams.arrayContains('payments') || labels['routing.team'].arrayContains('payments')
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

- related open cases: the anchored query in [link suggestions](link-suggestions.md); offer to link them as that reference says
- `kpiBreaches`: an open breach (`BREACHED`, not `MITIGATED`)
- `impactedEntities`, services and environments
- its alerts' own `priority` and `state`
- `priorityDetails.override`: someone chose this priority; say so first
- whether it is not an incident

**Who can help.** People who worked earlier cases of the same alert over the last 30 days (`--start now-30d`), one run per alert ID:

```
source system/labs.cases.state_updates
| dedupeby caseId orderby $m.timestamp desc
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

`person` is an email or a Coralogix UUID (see People). Add the owning team and the assignees of related open cases. Nobody found: run it again with the scope filter in place of the alert filter; still nobody, say so and name the team. Offer to assign with `cx cases assign`. To tell a real incident from noise, follow [single-case](single-case.md).
