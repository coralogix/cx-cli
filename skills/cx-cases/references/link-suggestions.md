# Case Link Suggestions

Use this when the user asks which cases belong together or whether a case relates to others. There is no related-cases command: you find candidates with the dataset, suggest groups, and link only after the user confirms. It builds on [`case-analytics.md`](case-analytics.md) for the dataset and its hard rules, and on the `cx-cases` skill for `cx cases set-parent`, `cx cases linked`, `cx cases notifications`, confirmation and error handling. Read its "Case relationships" section before you link.

## Definitions

- **Open:** `ACTIVE` or `ACKNOWLEDGED`. A resolved or closed case is never a parent or a child; if the user names one, say it is not considered and stop.
- **Successful delivery:** a `cx cases notifications <id> -o json` entry in `attempted.attempts[]` whose `outcome` holds `success`. `failure`, `noRouterMatched` and `noNotificationCreated` delivered nothing.
- **Destinations:** the router (`attempted.router.routerName`) and connectors (`attempts[].connector.connectorName`) of a case's successful deliveries.
- **Can notify:** open, not muted (`muteStatus.MUTED` is null), and at least one successful delivery.

## Candidates

- Open cases that are unlinked, or existing parents (as parents only). A case that is already a child of another parent is never moved: report it with its parent.
- **A named case** anchors the search. Read it live first (`cx cases get <id> -o json`) for its status and start time (earliest indicator trigger time, else its creation time); if that fails, use the dataset's `status` and `firstTriggeredAt`. Search from that start minus 24 hours to now, leaving out the anchor itself. Without the anchor's start time, or when it is older than the dataset's data, say so instead of answering "nothing found".
- **No named case:** the last 24 hours. Do not filter on `createdAt`: an older case still open belongs in the group.

## Signals

A child is proposed when it shares **at least two** of these with its parent:

1. **Same service and environment:** both `contextValues.services` and `contextValues.environments` intersect.
2. **Same alert or error:** a shared `alertDefinitionId` or indicator query (`indicators.alerts[].alertQuery.queryString`), or the same `description`. Descriptions naming the same error and code count, even if not identical, so read the descriptions where the query's exact comparison is false.
3. **Started within 1 hour:** `firstTriggeredAt` at most 60 minutes apart. Never use time buckets.

Empty or missing values never match. A title proves nothing: never count a matching one, never skip a case because its title differs. A case with one signal is "possibly related".

## Queries

Run each with `cx dataprime query` and an explicit `--start` / `--end`: dedupe to the latest row per `caseId`, then keep open cases. `CASE-391946` is `caseNumber == 391946`.

- **Named case:** one query. Build one row per case (`explode indicators.alerts into alert original preserve`, then `groupby caseId` collecting alert IDs and queries plus the fields above), build the anchor's row the same way inside `join cross (| ... |) into anchor`, compute the three signals with `setIntersection`, string equality and the start gap, sum them into `signals`, and keep `signals >= 1`. No row at all: check the anchor has a row in the window before answering "nothing found".
- **No named case:** group by `alertDefinitionId`, by `description`, and by service and environment, keeping groups of more than one case. Then choose each group's parent and re-run the named-case query with that parent as the anchor: only its `signals` decides who stays.

## Choosing the parent

Take the first rule that applies, and say which one decided:

1. An existing open parent stays the parent. Two in one group: let the user pick, since families cannot merge.
2. The case people work on: `ACKNOWLEDGED`, then one with an assignee.
3. Otherwise the one stating customer impact, then the highest priority, then the earliest.

The parent must be able to notify: after linking with mute it is the only case that notifies. Skip a rule 3 pick that cannot notify. If a rule 1 or 2 pick cannot notify, show it and the best alternative and let the user pick. **If no case in the group can notify, do not pick or suggest a parent, not even as a suggested grouping:** say none of them reaches anyone and ask the user to pick. A parent the user names or picks is allowed anyway; the confirmation shows the warning.

## Mute recommendation per child

1. **Don't mute** if the child has a successful delivery to a destination the parent has not reached: name it.
2. **No recommendation** if the parent cannot notify and the child has no successful delivery: the user chooses. Do not recommend muting or not muting it, and never write "will be muted" or "will remain unmuted".
3. Otherwise compare team, service and environment (`contextValues`). Values on both sides that do not intersect: **don't mute**. At least one intersects and none differ: **mute**. Nothing to compare: **no recommendation**.

## Answer

**1. Suggest, read-only**, in this order, one line per case. Omit empty parts, but always state part 1, even as "none":

1. **Proposed groups:** the parent and the rule that chose it (or "you pick"), each child with its evidence ("same error text, 40 min after the parent") and its mute recommendation.
2. **Possibly related:** cases with one signal, naming it.
3. **Already linked elsewhere:** with their current parent.
4. **Not comparable:** how many candidates had no service or environment, or could not notify.

**Someone is already on it.** When a candidate is acknowledged or assigned, name the person on its line, by email as in [case triage](case-triage.md): "acknowledged by dana@example.com". If that is someone other than the user, say it first: they are already working the same incident, and linking under their case avoids a second investigation. Highlight it even when it has only one signal or belongs to another team.

Ask which group to link; do not ask for `confirm` yet. Nothing found: say which signals and window you checked.

**2. Confirm.** Re-read the chosen group live (the dataset lags): `cx cases get` for the parent's status, mute, priority and assignee and each child's status and mute, and `cx cases notifications <parent> <child> ... -o json` for their deliveries. Drop children now resolved, and say so. If the parent no longer qualifies, say so and choose again unless the user named or picked it, then re-apply the mute rules. Then confirm as in the `cx-cases` skill:

- One hierarchy sentence per link, with the mute choice per child. Name the destination a muted child stops reaching.
- If the parent cannot notify, even one the user named: `⚠ CASE-<parent> reaches no one: after linking, no case in this group will notify.`
- **Priority** `current → new`: the parent takes its most severe child's priority, and unlinking does not restore it. When `new` is P1, add: **Paging:** P1 matches routers and may page on-call.
- The consequences that apply: actions on the parent cascade to its children, each link sends an update to the parent's destinations, the parent will not auto-resolve while a child is open, unlinking is not an undo, and future cases need a linking rule in Cases settings.
- Close with `confirm` (as recommended), `confirm mute all` or `confirm mute none`. While any child has no recommendation, leave out plain `confirm` and offer both `confirm mute all` and `confirm mute none`, or let the user give the mute choice per child.

**3. Link** only after an explicit `confirm` on a later turn: one `cx cases set-parent <child> --parent <parent> --mute-child|--no-mute-child` per child, in order, with each child's confirmed mute choice, stopping at the first failure. Then run `cx cases linked <parent>`. Report what was linked, what failed (with the error) and what was not attempted; do not retry on your own.
