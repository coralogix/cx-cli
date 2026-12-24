# Gemini CLI

Gemini CLI sends its own OpenTelemetry metrics to Coralogix, named `gemini_cli_*`. Usage figures come from these metrics. It can also send logs and spans (service name `gemini-cli`): use them only for a question about single prompts, calls or sessions, and sample the fields first.

## Detection

Integration type `NATIVE_OTLP`. The integration check does not cover Gemini CLI, so probe it: `count(max_over_time(gemini_cli_session_count_total[10d]))` at now. Any series means it is connected; an empty result means no Gemini CLI data, not zero usage.

## Data shape

- Each CLI session has its own series: every metric carries `session_id`, `installation_id`, `cx_application_name` and `cx_subsystem_name`.
- `user_email` exists only when the person signed in with a Google account. Count or rank people by `user_email`, and show the usage without one as its own row, "no email" (`installation_id` tells its installations apart).
- The values are cumulative counters that start with the session.

| Metric | Own labels | Counts |
|---|---|---|
| `gemini_cli_session_count_total` | none | 1 per CLI start |
| `gemini_cli_token_usage_total` | `model`, `type` (`input`, `output`, `thought`, `cache`, `tool`) | tokens |
| `gemini_cli_api_request_count_total` | `model`, `status_code`, `error_type` | API requests |
| `gemini_cli_tool_call_count_total` | `function_name`, `decision` (`accept`, `reject`, `modify`, `auto_accept`), `success`, `tool_type` (`mcp`, `native`) | tool calls |
| `gemini_cli_file_operation_count_total` | `operation` (`create`, `read`, `update`), `programming_language` | file operations |

## Read pattern

A total over a window, at the window end, with `<M>` = the metric with its matchers and `<W>` = the window length:

```promql
sum by (<labels>) (max_over_time(<M>[<W>]) - (last_over_time(<M>[1h] offset <W>) or max_over_time(<M>[<W>]) * 0))
```

It subtracts what a session had already used when the window started. Do not use `increase()` for totals: it can skip a new session's first value, which for tokens is most of a short session.

## Definitions

- **Sessions**: `count(count by (session_id) (last_over_time(gemini_cli_session_count_total[<W>])))`, the sessions active in the window. The metric has no `model`: for sessions of one model, count the `session_id` values of the token metric with that model.
- **Active users**: distinct `user_email` with tokens above 0 in the window.
- **Total tokens** = `input` + `output` + `thought` + `tool`. `cache` is the part of `input` that was served from cache: show it on its own, never add it. Cache share = `cache` / `input`.
- **Cost**: the metrics carry none. Any $ is tokens x a public Gemini list rate that you compute, so call it an estimate.
- **Acceptance rate** (tool calls): `decision=~"accept|auto_accept"` / all decisions.
- **Failed requests**: `gemini_cli_api_request_count_total` with a `status_code` outside 2xx.
