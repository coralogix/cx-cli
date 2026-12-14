# cx CLI telemetry (v1)

`cx` uses the Coralogix-owned `cli-otel` crate for one execution span per command and a
correlated failure log when a command fails. The
generic crate owns isolated telemetry configuration, HTTPS checks, host fields, CI
and caller detection, safe-field filtering, and OTLP export.
Its optional Coralogix feature supplies the application and subsystem routing values.

## Telemetry settings

Telemetry is enabled by default when a destination is configured. To disable it, set
`CX_TELEMETRY=0` or `DO_NOT_TRACK=1`, for example:

    DO_NOT_TRACK=1 cx schema

`DO_NOT_TRACK=1` overrides
`CX_TELEMETRY=1`. These settings are environment-only and are not remembered in
`~/.cx/config.toml`.

## Export destination

A cx build may embed a dedicated destination and ingestion key using the build-time
variables `CX_TELEMETRY_BUILD_ENDPOINT` and `CX_TELEMETRY_BUILD_API_KEY`. Both are required;
without them, the build has no default destination. The key is visible in the binary and
must be restricted to sending data to the intended dataset. A configured destination
enables telemetry unless it is opted out.

For testing, `CX_OTLP_ENDPOINT` overrides the embedded destination with an exact OTLP/HTTP
traces URL. `CX_OTLP_API_KEY`, when provided, is its Bearer token. The embedded key is never
sent to an overridden endpoint. These runtime overrides are under review for public rollout.
Remote destinations require HTTPS; HTTP is accepted only for loopback and credentials are
removed from loopback requests. Generic `OTEL_EXPORTER_OTLP_*` transport variables do
not configure cx telemetry.

Telemetry is sent by a detached cx process after the command finishes. The sender attempts
export for up to ten seconds; cx does not wait for the collector. The handoff is best effort:
if it cannot complete immediately, the data is dropped. A sender can also be stopped by the
operating system or a short-lived container. No disk queue or retry is used.

Failure logs use the same consent and export timeout as spans. When the trace endpoint's
path is exactly `/v1/traces`, a failed command also sends a generic `CLI command failed`
log to `/v1/logs` on the same origin. Other trace endpoint paths do not produce failure
logs. Logs include the safe command name and flag names, exit code, termination reason,
and error category; they do not include argument values or the error message.

Failures use bounded `error.type` categories: `argument_parse`, `auth`, `permission`,
`api_not_found`, `bad_request`, `api`, `timeout`, `network`, `invalid_argument`, `no_profile`, or `error`
when the cause is ambiguous. Multi-profile total failures remain generic. No error messages
are used as categories.

Each command starts a new root trace, independently of inherited trace context. Export
failures never change the command result or exit status.

## Attributes and privacy

The shared library emits standard process, service, OS, and host fields, plus generic
`cli.ci.provider` and `cli.agent.name` fields when it detects known environments. The cx
integration adds `cx.application.name` and `cx.subsystem.name`, plus Coralogix ingress headers.
The shared library records a detected coding agent with both
`cli.agent.name` and the current `gen_ai.agent.id` semantic-convention key. For Claude Code
and Codex, an available session/thread ID is hashed together with the installation ID as
`cli.agent.session.id`. This pseudonymous field groups commands within one installation;
raw agent session identifiers are not exported. The field is omitted if the installation ID
is unavailable or the session ID is invalid.
It also records the canonical subcommand path as `cli.command`, flag names as `cli.flags`,
and whether stdin is a terminal as `process.interactive`. Help exits include `--help` in
`cli.flags`; version and invalid-input exits do not.

When telemetry is enabled, cx sends a random persistent `app.installation.id` to connect
commands from the same configuration home, and `cli.installation.method` (`brew`, `curl`,
or `unknown`). The ID is stored in `~/.cx/installation-id` (or under `CX_HOME`), reuses the
existing cx installation ID when available, and is omitted if it cannot be persisted. Removing
this file may reset the telemetry ID; cx reuses the historical ID if it is still available.
These resource fields accompany both spans and failure logs.

After credentials are resolved, the command span may include `cli.auth.method`: `api_key`,
`oauth`, or `mixed` when profiles use different methods. `cli.credential.storage` is `file`,
`os_store`, or `mixed` when profiles use different stores; it is omitted for API-key overrides
and env-only credentials. For a fresh `cx init`, these fields describe the profile actually
saved, including a storage fallback; for an existing profile they describe the credentials
actually used. Both are absent if profile resolution fails before either is recorded.

When credentials resolve, command spans can include `cli.account.id`, an array of cached
numeric team IDs encoded as strings, and `cli.user.id`, an array of pseudonymous OAuth user IDs. The latter
are SHA-256 hashes of the OAuth subject and API endpoint, and are stable only within that
endpoint. The token subject is not signature-validated by cx and is for analytics, not
authorization. API-key runs and unrecognized subjects have no user ID. The fields are
omitted when credential or endpoint overrides make the cached identity unreliable. `cli.account_user.id` contains only explicit team/user pairs from the same
profile; separate account and user arrays must not be cross-joined for multi-profile runs.
These identifiers are pseudonymous, not anonymous. Raw tokens, subjects, email addresses,
and names are not exported. Failure logs remain linked to command spans by trace ID.

Skills installation commands may also report bounded `cx.skills.trigger`, `cx.skills.scope`,
`cx.skills.outcome`, `cx.skills.version`, and `cx.skills.agents` attributes. Agent names are
restricted to known explicitly selected agents; installer-detected or interactive choices are
omitted when unknown. Automatic refresh runs as a separate command span. The advanced installer
may exit successfully after cancellation, so cx does not claim an installation outcome in that
case. Installer output and paths are not exported.

No raw command argument values, profile names, query text, request/response bodies, or
credentials are exported.

## Deferred work

There is no disk spool or retry queue. Export is best-effort and bounded by the
background sender's ten-second deadline.
