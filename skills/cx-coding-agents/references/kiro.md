# Kiro

Kiro (AWS) reports a daily user activity report that Coralogix stores as Prometheus gauges named `kiro_daily_*`. Every Kiro figure comes from these metrics: no logs, spans, DataPrime datasets or AWS billing metrics are read, so never answer a Kiro usage question from logs, spans or a billing log, and never say Kiro has no data before running the probe below. Only a question about the session or event records themselves reads a dataset (datasets.md).

## Detection

- Product `KIRO`, integration type `NATIVE_OTLP`. The integration check may not list it: probe the metrics directly, `count(last_over_time(kiro_daily_credits_total[10d]))` at now (also `count(last_over_time(kiro_daily_messages__messages__total[30d]))`). Any series means Kiro is connected.
- Never look for the metrics with a metric search: use the exact names in the table below (a wildcard search can time out and a plain search can miss them).

## Data shape

- One series per user x client x UTC day (x the metric's own label). Labels on every series: `kiro_user_email`, `kiro_user_id`, `kiro_client_type` (the Kiro client: IDE, CLI, web and others), `date` (`YYYY-MM-DD`), `kiro_user_new`, `kiro_overage_enabled`, plus account, profile and subscription labels no figure uses.
- The day's sample is stamped at the end of its `date` (23:59:59 UTC); a day arrives after it ends, so the current day is never present.
- **A person's value is the sum of all their series**: one person on two clients on one day has two series, and the series label set can split further. Always `sum`, never `max by (...)`, `avg` or a dedupe across `kiro_client_type` (that drops a client's credits, messages or calls).
- Users are keyed by `kiro_user_email`.

## Metrics

| Metric | Own label | Unit |
|---|---|---|
| `kiro_daily_messages__messages__total` | none | messages |
| `kiro_daily_conversations__conversations__total` | none | conversations (sessions) |
| `kiro_daily_credits_total` | none | credits |
| `kiro_daily_overage_credits_total` | none | credits beyond the plan |
| `kiro_daily_model_credits_total` | `kiro_model_name` (includes `unallocated`) | credits |
| `kiro_daily_model_messages__messages__total` | `kiro_model_name` | messages |
| `kiro_daily_avg_response_ms` | none | mean response time, ms, weight by messages |
| `kiro_daily_answers_cut_off__answers__total` | none | answers cut off |
| `kiro_daily_tool_calls_client__calls__total` | `kiro_tool_name` | tool calls (MCP tools are `mcp_<server>_<tool>`) |
| `kiro_daily_tool_errors_client__errors__total` | `kiro_tool_name` | failed tool calls |
| `kiro_daily_tool_duration_ms_avg_client` | `kiro_tool_name` | mean ms, weight by tool calls |
| `kiro_daily_tool_calls_by_kind_client__calls__total` | `kiro_tool_kind` (`BUILTIN`, `MCP`, `SKILL`) | tool calls |
| `kiro_daily_tool_duration_by_kind_ms_avg_client` | `kiro_tool_kind` | mean ms |
| `kiro_daily_tool_calls_by_outcome_client__calls__total` | `kiro_tool_outcome` (`COMPLETED`, `ERROR`, `FAULT`, `ABORT`) | tool calls |
| `kiro_daily_tool_errors_by_type_client__errors__total` | `kiro_error_type` (free text, such as `TIMEOUT`) | errors |
| `kiro_daily_tool_calls_by_agent_mode_client__calls__total` | `kiro_tool_agent_mode` (work type: `VIBE`, `SPEC`, `PLAN` and others) | tool calls |
| `kiro_daily_mcp_server_calls_client__calls__total` | `kiro_mcp_server` | calls to an MCP server |
| `kiro_daily_mcp_server_errors_client__errors__total` | `kiro_mcp_server` | failed MCP calls |
| `kiro_daily_mcp_server_duration_ms_avg_client` | `kiro_mcp_server` | mean ms, weight by MCP calls |

`kiro_daily_tool_calls__calls__total` (no `_client`) is Kiro's service-side count of the same calls: never use it for a tool-call figure. Every tool, MCP, edit and work-type figure reads the `_client` metrics.

## Reading the metrics

- **Window total** (any count over the question's window): one instant query at the window end, `sum (last_over_time(<metric>{<filters>}[<window seconds>s]))`, with `by (<label>)` for a split. Each day's sample inside the window adds once. For a past window run it at the window end; the same total, read at now, needs `date=~"<the window's days>"` and a lookback past the first day. Never group by `date` or `kiro_user_new` for a total.
- **Previous period**: the same query and window length, evaluated at the current window's start.
- **Per day**: a range query with step `1d` over `sum [by (...)] (last_over_time(<metric>[1d]))`, from the day after the window start to the day after the last day; the point at midnight T is the day before T. Or `sum by (date) (last_over_time(<metric>[<window seconds>s]))` at the window end. A missing day is 0 for counts.
- **Weighted mean** (average duration or response time): `sum by (<label>) (last_over_time(<avg metric>[W]) * on (kiro_user_email, kiro_client_type, date, <label>) last_over_time(<count metric>[W])) / sum by (<label>) (last_over_time(<count metric>[W]) and on (kiro_user_email, kiro_client_type, date, <label>) last_over_time(<avg metric>[W]))`. Never average the daily means.
- **Filters**: a person `kiro_user_email=~"<email>"`, a client `kiro_client_type=~"<client>"`, on every selector.

## Definitions

- **Active users** = distinct people with messages above 0 on any day of the window: `count(count by (kiro_user_email) (last_over_time(kiro_daily_messages__messages__total[W]) > 0))`. New users: the same with `kiro_user_new="true"`.
- **Sessions** = conversations: `sum (last_over_time(kiro_daily_conversations__conversations__total[W]))`. **Messages** the same on the messages metric.
- **Credits** = `sum (last_over_time(kiro_daily_credits_total[W]))`; overage credits from `kiro_daily_overage_credits_total`; included credits per day = credits - overage. Overage is off when some person's newest day has `kiro_overage_enabled="false"` and none has `"true"`.
- **Cost** = credits x 0.04 USD, a **list-price estimate** (every credit priced at the published add-on price, included credits too), never the bill. Cost per active user = cost / active users; cost per session = cost / conversations; credits per message = credits / messages (a 0 denominator has no value).
- **Cost by model**: `sum by (kiro_model_name) (last_over_time(kiro_daily_model_credits_total[W]))` x 0.04; `unallocated` is a row of its own; rows at 0 are left out; share = row / the sum of the named-model rows (the row itself included, `unallocated` left out); `unallocated` has no share, and a 0 total gives no share.
- **Per person** (a table of people): rows = people with messages above 0 (`sum by (kiro_user_email, kiro_client_type)` of messages); messages, conversations and credits summed over all their series; clients ordered by messages; models from `kiro_daily_model_messages__messages__total` (`unallocated` left out), most messages first; active days = days with messages above 0 (`sum by (kiro_user_email, date)`); last active = the newest such day; list cost = credits x 0.04.
- **Tool calls** = `sum (last_over_time(kiro_daily_tool_calls_client__calls__total[W]))`; per tool `by (kiro_tool_name)`; errors from `kiro_daily_tool_errors_client__errors__total`; error rate = errors / calls x 100; users per tool = `count by (kiro_tool_name) (sum by (kiro_tool_name, kiro_user_email) (last_over_time(kiro_daily_tool_calls_client__calls__total[W])) > 0)`; average duration = the weighted mean. Outcomes from the by-outcome metric (`ABORT` is not an error); error types from the by-type metric; work type from the by-agent-mode metric.
- **MCP servers called from Kiro** (these are Kiro usage, not MCP servers the team runs): calls = `sum by (kiro_mcp_server) (last_over_time(kiro_daily_mcp_server_calls_client__calls__total[W]))`; errors from the MCP errors metric; succeeded = calls - errors; users per server like users per tool; average duration = the weighted mean. An MCP tool in the tool metrics is `mcp_<server>_<tool>`, its server the longest matching server prefix (`-` written as `_`).
- **Code changes** = edit tool calls: `kiro_tool_name=~"fs_write|str_replace"` on the client tool calls and errors; edit error rate = edit failures / edit calls. Kiro reports no lines, acceptance, commits, repositories or tokens: say so when asked.
- **Insights** about Kiro come from the insights tool (insights dashboard `kiro`), as SKILL.md says; never recompute them from these metrics.

Kiro is not part of figures across agents (people, sessions, tokens, cost or lines across agents): answer Kiro on its own and say it is not in a combined figure.
