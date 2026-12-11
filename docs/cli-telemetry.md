# cx CLI telemetry (v1)

`cx` uses the Coralogix-owned `cli-otel` crate for one execution span per command and a
correlated failure log when a command fails. The
generic crate owns OpenTelemetry environment configuration, HTTPS checks, host fields, CI
and caller detection, safe-field filtering, and the one-second default export deadline.
Its optional Coralogix feature supplies the application and subsystem routing values.

## Telemetry settings

Telemetry is enabled by default when a destination is configured. No telemetry is sent
without a destination. To disable it for one command, prefix the command with
`DO_NOT_TRACK=1`, for example:

    DO_NOT_TRACK=1 cx schema

To disable it for the current Bash or Zsh session, run `export DO_NOT_TRACK=1`. In
PowerShell, run `$env:DO_NOT_TRACK = "1"`. To keep it disabled in future sessions, add the
variable to your shell profile. `DO_NOT_TRACK=1` overrides `CX_TELEMETRY` when both are set.
You can also set `CX_TELEMETRY=0` to disable cx telemetry. These settings are
environment-only and are not remembered in `~/.cx/config.toml`.

## Export destination

The standard `OTEL_EXPORTER_OTLP_*` settings are supported. `OTEL_EXPORTER_OTLP_ENDPOINT`
is a base URL and receives the `/v1/traces` suffix; `OTEL_EXPORTER_OTLP_TRACES_ENDPOINT`
is used as the exact traces URL. Traces-specific headers, timeout, protocol, compression,
and certificate settings override general OTLP settings. Only `http/protobuf` is supported.
Remote endpoints must use HTTPS. HTTP is accepted only for loopback; credentials are
removed from loopback HTTP requests.

For cx-only setup, `CX_OTLP_ENDPOINT` is the exact traces URL and `CX_OTLP_API_KEY` is
sent as a Bearer token. The Coralogix application and subsystem headers are supplied by
the library's Coralogix feature. The export timeout defaults to one second and can be
changed with the supported timeout environment variables.

Failure logs use the same consent and export timeout as spans. When the trace endpoint's
path is exactly `/v1/traces`, a failed command also sends a generic `CLI command failed`
log to `/v1/logs` on the same origin. Other trace endpoint paths do not produce failure
logs. Logs include the safe command name and flag names, exit code, termination reason,
and error category; they do not include argument values or the error message.

Failures use bounded `error.type` categories: `argument_parse`, `auth`, `permission`,
`api_not_found`, `api`, `timeout`, `network`, `invalid_argument`, `no_profile`, or `error`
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
and whether stdin is a terminal as `process.interactive`.

When telemetry is enabled, cx sends a random persistent `app.installation.id` to connect
commands from the same configuration home, and `cli.installation.method` (`brew`, `curl`,
or `unknown`). The ID is stored in `~/.cx/installation-id` (or under `CX_HOME`), reuses the
existing cx installation ID when available, and is omitted if it cannot be persisted. Removing
this file may reset the telemetry ID; cx reuses the historical ID if it is still available.
These resource fields accompany both spans and failure logs.

After credentials are resolved, the command span may include `cli.auth.method`: `api_key`,
`oauth`, or `mixed` when profiles use different methods. `cli.credential.storage` is `file`,
`os_store`, or `mixed` when profiles use different stores; it is omitted for API-key overrides
and env-only credentials. Both are absent if profile resolution fails.

Skills installation commands may also report bounded `cx.skills.trigger`, `cx.skills.scope`,
`cx.skills.outcome`, `cx.skills.version`, and `cx.skills.agents` attributes. Agent names are
restricted to known explicitly selected agents; installer-detected or interactive choices are
omitted when unknown. Automatic refresh runs as a separate command span. The advanced installer
may exit successfully after cancellation, so cx does not claim an installation outcome in that
case. Installer output and paths are not exported.

No raw command argument values, profile names, query text, request/response bodies, or
credentials are exported.

## Deferred work

There is no detached sender, disk spool, or retry queue. Export is inline, best-effort,
and bounded by the configured deadline.
