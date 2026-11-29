---
name: case-linking
description: How to suggest which cases to link, which case becomes the parent, and whether to mute the children. Load when the user asks which cases are related, asks to link cases, or when triage finds other open cases from the same incident.
---

# Suggesting case links and the mute choice

How to propose which cases to link, which one becomes the parent, and whether to
mute the children. The commands themselves are in the skill's "Linking and
unlinking" section. Never link without the user's yes.

## Suggesting what to link

Nothing suggests links for you — there is no "related cases" endpoint. Build the
suggestion yourself from the rules below and let the user confirm it. Never link
without a yes.

**1. Find candidates.** Every open, unlinked case — `ACTIVE`, `ACKNOWLEDGED` and
`RESOLVED` — from the dataset (see the
[analytics reference](case-analytics.md)):

```
source system/labs.cases.state_updates
  | dedupeby caseId orderby $m.timestamp desc
  | filter $d.status != 'CLOSED' && $d.relationship == null
```

`RESOLVED` cases are included on purpose, so a resolved case from the same incident
is attached for the record. A resolved case can be a child, never the parent.

**2. Decide which cases belong together.** A case is proposed as a child only when
it shares **at least two** of these three signals with the parent:

| Signal | Where to read it |
|---|---|
| Same service and environment | `labels` (`routing.service`, `routing.environment`, `service`), `groupings`, `impactedEntities` |
| Same error or alert query | The indicators' alert definition or query string, or the same error text in the description |
| Started within 1 hour of the parent | `firstTriggeredAt` in the dataset, `createTime` on `cx cases get` |

A case with only one signal is not proposed. List it separately as "possibly
related" with the signal it has. A matching title is not a signal.

**3. Pick the parent.** Take the first rule that gives an answer, and tell the user
which rule decided it:

1. A case that is already a parent stays the parent.
2. The case people are already working on: `ACKNOWLEDGED` first, then a case with
   an assignee.
3. If nobody has touched any of them: the case that states the customer-visible
   impact, then the highest priority, then the earliest.

Then check that the parent can notify: `cx cases notifications <parent-id>` must
show at least one attempt with a `success` outcome. After linking with mute the
parent is the only case that notifies, so a parent that reaches nobody makes the
incident go quiet. If it has no successful delivery, skip it and take the next
candidate by the same rules.

If the two checks disagree — the acknowledged or assigned case is the one with no
successful delivery — do not choose. Show both candidates with those facts and let
the user pick.

**4. Leave other hierarchies alone.** A related case that already has a different
parent is not proposed. Report it under the proposal with its current parent
(`cx cases linked <id>`), and move it only if the user asks.

**5. Present it for confirmation.** One table: the parent and the rule that picked
it, each proposed child with the signals it matched, then the "possibly related"
and "already linked elsewhere" lists. Say what you verified and what you inferred.

**6. Record it.** After the user confirms and the links are made, add one comment
on the parent: the children, the signals each matched, and the mute choice —

```
cx cases comment <parent-id> --text "Linked CASE-390 (same service + alert query), CASE-391 (same service, started 12m later) as children. Children muted: same team and router as this case."
```

## Suggesting mute or no mute

The CLI forces the choice; recommend one per child and give the reason. The question
is whether muting the child would cut off anyone the parent does not already reach.

Compare the child with the parent on:

- **Routing labels** — `routing.team`, `routing.service`, `routing.environment` (or
  `routing.env`) from `cx cases get`.
- **Router and destinations** — `cx cases notifications <parent-id> <child-id>`:
  `attempted.router.routerName` and, for each attempt, `connector.connectorName` and
  `connectorType`. Count only attempts with a `success` outcome as delivered.

| What you find | Suggest |
|---|---|
| Same team, service and environment, and the same router | `--mute-child` — the parent already notifies the same people |
| A different team, service, environment or router | `--no-mute-child` — muting would silence people the parent never reaches |
| The child already delivered to a destination the parent has not (another channel, another PagerDuty service, another team's webhook) | `--no-mute-child` — someone is already working from that notification. Name the destination in the confirmation |
| The child's deliveries all went where the parent's did | `--mute-child` |
| Neither case has deliveries and the routing labels are missing | No recommendation — say there is nothing to compare, and ask |

When the signals disagree — same router, but the child already notified a different
destination — the notifications already sent win: suggest `--no-mute-child` and say
why.

**The recommendation is a default, not a gate.** Show it per child, then let the user
overrule it for the whole group in one answer: *as recommended*, *mute all* or *mute
none*. Apply that answer to every child without asking again case by case. If they
pick *mute all* over a `--no-mute-child` recommendation, name once who stops being
notified, then do it.

The same goes after linking — to mute or unmute every child of a parent in one go:

```
cx cases linked <parent-id> -o json \
  | jq -r '.linkedCases.children.cases[].readableId' \
  | xargs -I {} cx cases mute {}      # or: cx cases unmute {}
```

A child already in that state answers 400 (`Cannot mute an already-muted case`);
that is not a failure, carry on with the rest.
