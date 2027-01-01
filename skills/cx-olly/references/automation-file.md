# Automation file

`cx olly automations create --from-file task.json --yes` (`-` reads stdin) sends the file as the API's create body:

```json
{
  "title": "Checkout dashboard watch", "prompt": "Check the checkout dashboard for anomalies",
  "model_choice": "<alias>", "reasoning_effort": "medium",
  "triggers": [{"type": "scheduled", "next_run_at": "<ISO-8601 time>", "interval_seconds": 86400}],
  "enabled": true, "kind": "watch_dashboard",
  "metadata": {"dashboard_url": "https://<team>.app.coralogix.com/#/dashboards/<id>"},
  "notification": {"type": "on_condition", "condition": "error rate above 5%", "delivery": "notification_center", "connector_ids": ["<connector-id>"]},
  "shared_options": {"shared_type": "entire_organization"}
}
```

- Only `title`, `prompt`, `model_choice` and `triggers` are required. The schedule is an entry of `triggers` (at most one), with `"type": "scheduled"` and `next_run_at` (the first run, what `--start-at` sets).
- `trigger`, and `next_run_at`, `interval_seconds`, `interval_months` and `future_runs` as top-level keys, are old formats: a file with them and no `triggers` fails the command. Next to `triggers` (as in `get -o json`) they are ignored.
- A key the API does not read (a misspelled key, for example) fails the command before any request. The read-only keys of `get -o json` (`id`, `owner`, `last_run_at`, ...) are accepted.
- `interval_seconds` is a whole number of hours from 3600 to 604800. Use `"interval_months": 1` instead for monthly. Leave both out for a one-off.
- A one-off may add up to 5 more run times in the schedule's `future_runs`: a list of times in order, the first 1 hour to 1 month after `next_run_at` and each next one 1 hour to 1 month after the one before. A recurring task cannot have them. Example: `"triggers": [{"type": "scheduled", "next_run_at": "<first time>", "future_runs": ["<second time>", "<third time>"]}]`, with no `interval_seconds`.
- Times in a file are ISO-8601 with a timezone (`now+1h` works only in `--start-at`). Get the current time with `date -u +%Y-%m-%dT%H:%M:%SZ` before you write them.
- `kind` is `standard` (default; no `metadata`) or `watch_dashboard` (needs `metadata.dashboard_url`).
- `shared_options.shared_type` is `private` (default), `entire_organization`, or `specific_entities` with `shared_entity_ids` (user IDs, found the same way as for `chats share` in SKILL.md).

## Notification

- `notification.type` is `every_run` (after every run), `olly_judges` (Olly decides whether the result is worth a notification) or `on_condition` (when `condition` is met; the only type that takes `condition`).
- `every_run` sends to `connector_ids`: 1 to 5 email, Slack or Microsoft Teams connector IDs (see "Connectors" below). It takes no `delivery`.
- `olly_judges` and `on_condition` also need `delivery`:
  - `"notification_center"` sends to `connector_ids` the same way.
  - `"case"` opens a Coralogix case when a run finds an issue, and notifies no connector. Keep the key as `"connector_ids": []` and add `case_priority_prompt`: how Olly picks the case priority (P1 to P5), in the user's words, up to 2000 characters.
- Only case delivery takes `case_priority_prompt`.
- Olly shares a case task with the whole organization, whatever `shared_options` says, and every run that finds an issue opens a new case.

A case notification:

```json
"notification": {"type": "olly_judges", "delivery": "case", "connector_ids": [], "case_priority_prompt": "P1 if checkout is down, P2 for payment errors, otherwise P4"}
```

## Connectors

- `cx notifications connectors recipients -o json` lists the email, Slack and Microsoft Teams connectors with who each one notifies, in one call: `emails` for email, `channel` for Slack, `team_id` and `channel_id` for Teams. It leaves out connectors whose target is a template (`{{` or `{%`), because they never match.
- Reuse a connector only if its recipients are exactly who the user named. Slack matches by channel; ignore a leading `#`. An email connector matches only if it mails exactly those people: a shared one that also mails others is not a match for "just me", but is the right one when the user asked for that group. If the user says "email me" and gave no address, ask for the address; do not guess it.
- A Microsoft Teams connector stores the team and channel IDs, not the channel name. It matches when both IDs are in the channel link the user copies from Teams: `https://teams.microsoft.com/l/channel/<channel_id>/<name>?groupId=<team_id>&...`, with `channel_id` URL-encoded (`19%3a...%40thread.tacv2` is `19:...@thread.tacv2`). If the user gives only a channel name, ask for that link, or reuse the connector they name.
- When you talk to the user, refer to a connector by its channel, email address or name, not only by its ID.
- If none matches, create one with `cx notifications connectors create --from-file connector.json`. It is a write: ask first, then add `--yes`. An email connector file:

```json
{"connector": {"name": "jane@example.com", "type": "EMAIL", "connectorConfig": {"fields": [{"fieldName": "emailAddresses", "value": "[\"jane@example.com\"]"}]}}}
```

- `value` must be the JSON array written inside a string; a plain address is rejected.
- A Slack connector file has `"type": "SLACK"` and two fields: `integrationId`, the connected Slack workspace, copied from an existing Slack connector (`connectors get`), and `channel`, without the `#`.
- With no Slack connector to copy from, or for Microsoft Teams, ask the user to create the connector in Coralogix under Notifications → Connectors.

## Copy a task

Save the task with `get -o json`, edit the file and create it again. Give it a new title. In a saved task the schedule's `next_run_at` is the next run, not the first one: it is `null` when a one-off has finished and can be in the past when the task is disabled. Set it (and `future_runs`, if any) to times that are still ahead, and set `enabled` to `true` if the copy should run.
