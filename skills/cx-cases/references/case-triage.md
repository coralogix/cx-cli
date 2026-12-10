# Case Triage

Two modes: **the queue** (no case named: what should I look at next?) and **one case** (is its priority right, who can help, what next?). Triage only reads. Changing a priority or an assignee goes through the `cx-cases` skill and its confirmation.

Every query follows [`case-analytics.md`](case-analytics.md): the `system/labs.cases.state_updates` dataset, an explicit `--start` and one row per `caseId`. A readable ID `CASE-391946` is `caseNumber == 391946`. Person fields hold a Coralogix user ID: `assignee.coralogixUser.id`; in `acknowledgedBy` and `closedBy`, `coralogixUser.userEmail` (a UUID despite its name), or `incidentIoUser.coralogixUserId` / `slackUser.coralogixUserId` when the action came from incident.io or Slack. Show people by email: match it to `user_id` in `cx iam users search --all -o json`. If that lookup is denied, show the UUID; never guess a name. Cases of the same alert share `indicators.alerts[].alertDefinitionId`: match them by that ID, never by title, because different alerts can share a title.

## The queue — "what should I look at next?"

**1. Scope.** Unless the request already says, ask once which team they are on, or which service, environment, team or label to focus on, and end your turn. No answer, or "everything": triage every open case and say so.

The scope is the second `filter` of the ranking query below, which filters on a team. For a service or an environment, use `contextValues.services` and `routing.service`, or `contextValues.environments` and `routing.environment`, the same way. For any other label, `labels['<key>'].arrayContains('<value>')`.

**2. Rank** the open cases over the last 7 days (`--start now-7d`). Children are left out: they are worked through their parent, which carries their count as `openChildren`.

```
source system/labs.cases.state_updates
| dedupeby caseId orderby $m.timestamp desc
| filter (status == 'ACTIVE' || status == 'ACKNOWLEDGED') && relationship.type != 'CHILD'
| filter contextValues.teams.arrayContains('payments') || labels['routing.team'].arrayContains('payments')
| explode kpiBreaches.breachedKpis into kpi original preserve
| create openKpi from if(kpi.breachStatus == 'BREACHED', kpi.kpiType, null)
| groupby caseId aggregate
    any_value(caseNumber) as caseNumber,
    any_value(title) as title,
    any_value(priority) as priority,
    any_value(status) as status,
    any_value(assignee.coralogixUser.id) as assignee,
    any_value(relationship.type) as relationship,
    any_value(firstTriggeredAt:timestamp) as startedAt,
    any_value(arrayLength(impactedEntities)) as impactedEntities,
    any_value(contextValues) as context,
    collect(openKpi, distinct=true) as openKpis,
    distinct_count(openKpi) as openKpiBreaches
| join left (
    source system/labs.cases.state_updates
    | dedupeby caseId orderby $m.timestamp desc
    | filter (status == 'ACTIVE' || status == 'ACKNOWLEDGED') && relationship.type == 'CHILD'
    | groupby relationship.parentCaseId as parentCaseId aggregate count() as openChildren
  ) on left=>caseId == right=>parentCaseId into children
| create openChildren from firstNonNull(children.openChildren, 0)
| remove children
| orderby priority asc, openKpiBreaches desc, openChildren desc, impactedEntities desc, startedAt asc
| limit 20
```

Drop the second `filter` when triaging everything.

**3. Answer** with the top 3 to 5, one line each: readable ID, title, priority, why it ranks there (open KPI breaches by type, open children, impacted entities, affected services and environments), status and assignee. Order ties as the query does, then prefer `ACTIVE` over `ACKNOWLEDGED` and unassigned over assigned: a case someone already owns is theirs. Recommend one case to take first and say why. Confirm it live with `cx cases get <id> -o json` before recommending it, because the dataset lags, and read its alerts' `renderedDescription`:

- **Not an incident:** an alert that describes itself as a heartbeat, always firing or not an incident goes last, with that reason.
- **Chronic:** a case open for more than 30 days with its alert still firing is an alert to fix or tune, not the next case to take. List it apart.

**Nothing open** in scope: say so. If the scope matched no case at all, name the teams that do have open cases. Then show the scope's recurring alerts over the last 7 days, worth fixing at the source:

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

## One case — priority, who can help, what next

Read the case live with `cx cases get <id> -o json`, for `kpiBreaches`, `impactedEntities` and its alerts' `renderedDescription`. Its enums carry a prefix (`CASE_PRIORITY_P1`, `BREACH_STATUS_BREACHED`). If that is denied, use its latest dataset row, which has the same fields, and say it may lag.

**Priority.** Weigh these and recommend keep, raise or lower, with the reasons:

- **Related cases:** run the anchored query from [link suggestions](link-suggestions.md). Open cases sharing at least two signals are the same incident: when one of them is more severe, the case should usually match it. Offer to link them, following that reference. Open cases of the same alert, even with no other signal, show the priority that alert usually gets.
- **KPI breaches:** an open breach (`BREACHED`, not `MITIGATED`) means the case is already overdue. It argues against lowering it and for acting now.
- **Blast radius:** many impacted entities, several services, or a production environment argue for higher; a single non-production service for lower.
- **Its alerts:** the indicators' own `priority`, and whether they are still `TRIGGERED`.
- **A manual override** (`priorityDetails.override` set): someone chose this priority. Say so before suggesting a change.
- **Not an incident:** an alert describing itself as a heartbeat, always firing or not an incident argues for the lowest priority.

To change it, use `cx cases set-priority` after the user confirms.

**Who can help.** People who owned earlier cases of the same alert, over the last 30 days (`--start now-30d`; replace the ID with the case's `alertDefinitionId`; run it per alert when there are several):

```
source system/labs.cases.state_updates
| dedupeby caseId orderby $m.timestamp desc
| explode indicators.alerts into alert original preserve
| filter alert.alertDefinitionId == '61b83f0d-bb87-45e3-a758-b141a577b319'
| create person from firstNonNull(assignee.coralogixUser.id,
    acknowledgedBy.coralogixUser.userEmail, acknowledgedBy.incidentIoUser.coralogixUserId, acknowledgedBy.slackUser.coralogixUserId,
    closedBy.coralogixUser.userEmail, closedBy.slackUser.coralogixUserId)
| filter person != null
| groupby person aggregate
    distinct_count(caseId) as cases,
    collect(caseNumber, distinct=true, limit=5) as caseNumbers,
    max(updatedAt:timestamp) as lastSeen
| orderby cases desc
| limit 5
```

Add the owning team from `contextValues.teams` or `labels['routing.team']`, and the assignees of the related open cases. Nobody found for the alert: run it again with the team filter from the ranking query in place of the alert filter. Still nobody: say so and name the team. Offer to assign the case to one of them with `cx cases assign`, after the user confirms.

**What next.** End with one to three concrete steps, most urgent first, from what you read: an open KPI breach to stop, indicators still firing, a related case to link or a parent to work on instead, the owner to bring in, the runbook if the alert's description links one. To tell a real incident from noise, follow [single-case](single-case.md).
