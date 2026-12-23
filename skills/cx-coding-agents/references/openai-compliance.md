# OpenAI Compliance export (ChatGPT and Codex governance)

This file covers the governance side of OpenAI's Compliance export, shared by ChatGPT (chatgpt.md) and Codex (codex.md): the raw compliance log and the `openai_compliance_*` inventory and posture metrics (apps and connectors, plugins, skills, library, devices, environments, sign-ins, source IPs). ChatGPT credits, USD and tokens are in chatgpt.md; Codex sessions and tokens are in codex.md.

## How to read

- **Counters** (`openai_compliance_events_total`, `openai_compliance_connector_calls_total`, `openai_compliance_access_geo_total`): counter totals, reset-safe, as an instant query at the window end. Never `increase`, `rate` or `last_over_time` per date.

  ```promql
  sum by (<labels>) (sum_over_time(<R>) * <P> + (max_over_time(<R>) + resets(<R>)) * (1 - <P>))
  ```

  `<R>` = `<metric>{<f>}[<window>]`, `<P>` = `(max_over_time(<R>) <= bool clamp_min(resets(<R>), 1))`. For a per-day series add `date` to the labels and drop dates outside the window.
- **Snapshot gauges** (everything else below): one export per day with a `date` label. Read `sum by (workspace_id, <labels>, date) (last_over_time(<metric>[<N>d]))` (per-user gauges: `max by` with `user_id`) at the window end, `<N>` = window days, at least 2, and keep each workspace's newest `date`. Never sum days.
- **Sweep date**: per-user families (`library_files`, `recordings`, `automations`, `remote_control_clients`, `remote_control_environments`) also have `openai_compliance_fanout_sweep_users{family, outcome}`. When its newest `outcome="ok"` date is newer than the family's own newest date, the newest sweep found nothing: the older rows are no longer current.
- **Raw log**: `source default/ai.raw.openai.compliance_logs | filter $d.stream == 'openai.compliance.<stream>'`; fields are under `$d.data`. The Codex, remote-control, ChatGPT conversation and canvas, GPT and project streams have their own dataset (Dataset column below), so read them as `source <dataset> | filter $d.stream == 'openai.compliance.<stream>'`. Never drop the stream filter: a `_content` stream repeats every record, so counts double. **Those datasets start during 2026-12-17: when the window starts earlier, the answer must say it is complete only from 2026-12-18.** When a dataset cannot be read, follow datasets.md. Aggregate in the query (`groupby`, `distinct_count`, `max_by`); a read cut off at a row cap is not an answer. Snapshot streams are re-exported whole: read [end - 2d, end], keep the newest export (records within 1 h of the workspace's newest), then the newest record per `$d.data.id`. Event streams are read over the window unless a definition says otherwise.
- **Ids and names**: a user id can carry a workspace suffix (`user-...__<workspace_id>`); strip it before joining. Name a user by `openai_compliance_user_identity` (`email`), else the `users` stream `email`, else the id.

## Metrics

Every metric also has `workspace_id`, `date` and `organization`.

| Metric | Kind | Labels | Holds |
|---|---|---|---|
| `openai_compliance_connector_calls_total` | counter | `connector_name`, `action_name`, `call_phase` (`requested`/`completed`), `status` (`success`/`failed`, completed only), `requires_elicitation` (requested only) | Connector (app) tool calls made in chats |
| `openai_compliance_plugins_total` | snapshot | `status`, `installation_policy`, `discoverability`, `authentication_policy` | Plugins per policy tuple |
| `openai_compliance_skills_total` | snapshot | `original_product_surface` | Skills per surface |
| `openai_compliance_plugin_mcp_servers_total` | snapshot | `plugin_id`, `url_host` | MCP servers inside plugins (`max by`) |
| `openai_compliance_agent_connectors_total` | snapshot | `connector_id`, `user_approvals_mode` (`configured`/`never`) | Agent connectors and approval mode (`max by`) |
| `openai_compliance_library_files_by_user` | per user | `user_id`, `is_trashed` | Library files per owner |
| `openai_compliance_library_bytes_by_user` | per user | `user_id` | Library bytes per owner, no trash split |
| `openai_compliance_recordings_total` | per user | `user_id`, `duration_bucket` | Recordings |
| `openai_compliance_memories_users_total` | per user, value 1 | `user_id`, `context_count_bucket` | Users with memories (presence; the larger bucket wins) |
| `openai_compliance_automations_total` | per user | `user_id`, `is_enabled`, `schedule_freq` | Scheduled tasks |
| `openai_compliance_remote_control_devices_by_user` | per user | `user_id`, `device_key_protection_class`, `is_deleted` | Remote-control devices per owner, no model or last seen |
| `openai_compliance_remote_control_clients_total` | snapshot, no owner | `device_type`, `platform`, `os_version`, `last_seen_country`, `last_seen_bucket`, `device_key_algorithm`, `device_key_protection_class`, `is_deleted` | Remote-control devices |
| `openai_compliance_remote_control_environments_total` | snapshot, no owner or host | `kind`, `os`, `arch`, `client_name`, `originator`, `terminal`, `connection_status`, `busy`, `last_seen_bucket` | Remote-control machines |
| `openai_compliance_codex_environments_total` | snapshot | `share_settings`, `machine_id`, `is_pinned` | Codex cloud environments (when the stream is empty) |
| `openai_compliance_source_ips_by_user` | per user and day | `user_id` | Distinct source IPs of a user on a `date` |
| `openai_compliance_access_geo_total` | counter, no user | `country`, `action_result` (`SUCCESS` or a failure), `event_type`, `action_privilege` | Access events by country |

## Raw log streams

| Stream | Dataset | Key fields (`$d.data.`) | Read |
|---|---|---|---|
| `conversation_message` | `default/ai.raw.openai.chatgpt.logs` | `actor.user_id`, `principal.id`, `message.author.model` (null on a member's message) | Event stream; one row = one message (`_content` rows are the same messages). Model: strip a `-wm` suffix, drop `UNKNOWN` |
| `costs` | compliance log | `payload.identity.user_id`, `payload.{day, hour, product, surface, client, model, service_tier, reasoning}`, `payload.measures.billing[]` of `sku`, `cost.value` (credits), `estimated_cost_usd.value` (USD), `quantity.unit` (`tokens`, `counts`, `duration_s`), `quantity.value` | Per-user ledger, restated: see Per-person cost |
| `app` | compliance log | `app_id`, `app_name`, `app_type`, `log_type` (`request`/`response`), `actor.user_id` | Event stream |
| `app_auth` | compliance log | `app_id`, `principal.id`, `actor.user_id`, `actor.user_email`, `action` (`link`, ...) | Event stream, read [end - 90d, end] |
| `auth` | compliance log | `action_data.action` (`login_success`, `native_login_success`, `token_issued`, `logout_success`), `actor.user_id`, `actor.user_email`, `request_metadata.{client_ip, client_user_agent, client_ip_details.city, client_ip_details.country}` | Event stream |
| `codex` | `default/ai.raw.openai.codex.logs` | `actor.user_id`, `event_details.session_id` (more in codex.md) | Event stream |
| `custom_agents` | compliance log | `event_details.connector_id`, `event_details.connector_name` | Event stream, connector names |
| `users` | compliance log | `id`, `email`, `name`, `status` (`active`/`inactive`), `role` | Snapshot |
| `skills` | compliance log | `id`, `name`, `original_product_surface`, `creator`, `created_at`, `updated_at` (epoch seconds) | Snapshot |
| `plugins` | compliance log | `id`, `name` (a machine id), `current_release.display_name` (the plugin's name), `status`, `installation_policy`, `discoverability`, `authentication_policy`, `workspace_id`, `creator_account_user_id` | Snapshot |
| `codex_environments` | `default/ai.raw.openai.codex.logs` | `id`, `label`, `creator_id` (workspace = suffix after `__`), `share_settings`, `machine_id`, `is_pinned`, `agent_network_access.mode`, `secrets`, `task_count`, `created_at`, `repos` | Snapshot |
| `remote_control_clients` | `default/ai.raw.openai.codex.logs` | `id`, `user_id`, `account_user_id`, `device_model`, `platform`, `os_version`, `device_key_protection_class`, `is_deleted` (bool), `last_seen_country`, `last_seen_at` (ISO), `last_seen_bucket` | Snapshot |
| `remote_control_environments` | `default/ai.raw.openai.codex.logs` | `id`, `user_id`, `name` (host), `kind`, `app_server.{os, arch, client_name, client_version, connection_status, busy, last_seen_at}` | Snapshot |
| `library_files` | compliance log | `id`, `user_id`, `is_trashed` (bool), `file_size_bytes` | Snapshot, read at least 2 days |

Other streams in the compliance log: `agents`, `agent_skills`, `audit`, `automations`, `invites`, `memories`, `recordings`. In their own datasets (datasets.md): `canvases`, `codex_tasks`, `gpts`, `gpt_shared_users`, `projects`, `project_configs`, `project_shared_users`. A `*_content` variant holds the content and is in the same dataset as its stream.

## Definitions

- **People who chatted**: distinct non-empty `actor.user_id` in `conversation_message` over the window, every message counted. Not seats, and not active users (members with credits: chatgpt.md).
- **People who chatted with a model**: distinct users with `conversation_message` rows of that model (users of a model by credits: chatgpt.md); a person's answers from a model = those rows. A person's top model = most rows, a tie broken by model name ascending. `max_by` and an `orderby` before `groupby` pick a tied model arbitrarily, so put the tie-break in a key: `... | groupby $d.data.actor.user_id as uid, m aggregate count() as n | create k from concat((1000000000 - n):string.padLeft(10, '0'), '|', m) | groupby uid aggregate min(k) as k | create top from k.substr(11)` (`m` = the model, `-wm` stripped, `UNKNOWN` dropped). A ledger model with no log match has no user count.
- **Per-person cost** (credits, USD, tokens): the ledger metrics by `user_id` (chatgpt.md). Without that label, from the raw stream: explode `payload.measures.billing` (`explode $d.data.payload.measures.billing into $d.b original preserve`), filter `payload.product != 'codex'` and the window's `day`/`hour`, take the max of each measure per (user, day, hour, product, surface, client, model, service_tier, reasoning, sku), then sum per user. Tokens = `quantity.value` where `quantity.unit == 'tokens'`. Read from 1 day before the window to the earlier of now and the end + 3 days. Never sum every billing record: a restated record repeats its key.
- **Connector calls**: `call_phase="requested"`; failed = `call_phase="completed", status="failed"`; last call = the newest `date` with a requested call above 0: `max by (connector_name, date) (max_over_time(openai_compliance_connector_calls_total{call_phase="requested"}[<D>d]))` at the window end, `<D>` = the larger of the window days and 90. Age = window end - 00:00 UTC of that date (buckets: 1, 7, 30, 90 days, older); a connector is active while its age is 30 days or less and inactive (gone quiet) beyond 30 days. Only connector rows have a last call and an active state: chat-only and MCP host rows have neither, so never derive one from `app` records or use another cutoff. Share = calls ÷ all calls.
- **Chat app calls** (workspace-wide, per app): `app` records with `log_type == 'request'` per `app_id`, named by the newest `app_name`. An app's display name = the name with the most records for its id.
- **A member's apps** (one person's calls and last use): no `log_type` filter; every `app` record of that member counts: `filter $d.stream == 'openai.compliance.app' && $d.data.actor.user_id == '<user_id>' | groupby $d.data.app_name as app aggregate count() as calls, max($m.timestamp) as last_used`.
- **Linked apps**: per app and seat (workspace or user), the newest `app_auth` action; linked when it is `link`. A person's connected apps = linked apps over their seats; an app is Connected when any seat links it, and its owners are those seats. Chat apps match connector rows by trimmed, lowercased name.
- **Connected apps** (the apps ChatGPT called, with owners and Connected), three kinds of rows:
  1. Connector rows: every `connector_name` of `openai_compliance_connector_calls_total` with a requested or failed call in the window, or a requested call in the 90 days before its end.
  2. Chat-only rows: each chat app (Chat app calls) whose trimmed, lowercased name matches no connector row.
  3. MCP server host rows: each `url_host` of `openai_compliance_plugin_mcp_servers_total` above 0 (newest `date` per workspace), one row per host, with no calls. A host is its own row even when a chat app has a similar name.
  Each row has two call counts: chat calls (Chat app calls; a connector row sums the chat apps whose name matches it, else 0) and agent calls (the connector's `call_phase="requested"` calls; none on chat-only and host rows). An app's calls from members' chats are its chat calls, not its agent calls. The number of connected apps = the number of rows. Custom-agent connector grants (`openai_compliance_agent_connectors_total`, the `agents` stream) are grants, not rows. Owners and Connected come from Linked apps read over the 90 days ending at the window end, joined by name; a row with no `app_auth` event has no owners and no state.
- **Plugins**, **skills**: the count is the snapshot sum on the newest date; lists come from the streams (the newest record per `id`, read [end - 2d, end], creator named via the roster). When the question asks to list or name them, read the stream in the same answer; never only offer to.
- **Library**: files per owner from `library_files_by_user` (`is_trashed="false"` kept); bytes from `library_bytes_by_user`; kept and trashed bytes from the `library_files` stream (newest state per file, summed by `is_trashed`). Owners = anyone with a value above 0 on the family's newest `date`: files (kept or trashed), bytes or recordings, or any memory bucket. A 0 series is not an owner (the bytes gauge has one for every swept user): `count(max by (user_id) (last_over_time({__name__=~"openai_compliance_library_files_by_user|openai_compliance_library_bytes_by_user|openai_compliance_recordings_total|openai_compliance_memories_users_total",date="<newest>"}[<N>d])) > 0)` (one read per family when their newest dates differ).
- **Remote-control devices**: owners and counts from `remote_control_devices_by_user`; model, platform, country and last seen from the `remote_control_clients` stream (newest record per device `id`, joined on `user_id`). A person's last seen = their newest `last_seen_at`.
- **Machines** (environments): the `remote_control_environments` stream when it has records (one row per machine, host = `name`); else the metric's label groups.
- **Sign-ins**: a member's last sign-in time = newest `login_success` (lookback at least 90 days). A question about someone's most recent sign-in or access event with its client, device, IP or location is the Latest access event below (any action, `token_issued` included), not the newest `login_success`. Latest access event of a user = the newest `auth` event of any action; client and device from the newest event with a user agent (sign-ins carry none), IP and place from the newest with an IP. Client = the user-agent token before the first `/` (the browser for `Mozilla/`); device = iOS, Android, Windows, macOS (`Darwin`) or Linux.
- **Source IPs per user**: `max by (user_id, date) (last_over_time(openai_compliance_source_ips_by_user[<N>d]))`, dates outside the window dropped; per user the max daily value, the distinct days and the newest day. Never sum days.
- **Access by country**: counter totals `by (country, action_result)`; succeeded = `SUCCESS`, blocked or failed = any other non-empty result. It has no user split.
- **Codex environments**: one row per `id` from the stream. Internet access on = `agent_network_access.mode` set and not `off`; unset = unknown. A former-member owner = the `creator_id` (suffix stripped) whose newest `users` `status` is `inactive`.
- **Former member**: newest `users` record `status="inactive"` (the stream has no other former-member field).
