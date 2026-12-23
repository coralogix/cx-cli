# Detect the Code Agents integrations

`cx ai-center code-agents integrations -o json` lists the connected Code Agents integrations: the ones marked in AI Center plus the metric probes below. It does not run the span probes or the Gemini CLI probe, so run those yourself. Run the metric probes yourself only when the command fails, or to recheck a pair it lists as `unverified`. Each probe is a PromQL instant query (metric probes) or a DataPrime span count (span probes) whose result shows whether one product and integration type sends data.

Run them before any other query (rule 1 of the router), and only for the products in the question when the user names one.

## How to run

```bash
cx metrics query '<metric probe>' -o json
```

The span probes are full commands under Span probes. Add `-p <profile>` when the team is not the default profile. Run every probe at the current time; the lookback is inside the query (`[10d]` or `[7d]`). Run each probe as its own plain `cx` command, not through a shell function or script.

## How to read a result

| Result | Meaning |
|---|---|
| Metric probe returns one or more series (for example `[{"metric": {}, "value": [<ts>, "12"]}]`) | Integrated |
| Metric probe returns `[]` | Not detected in the last 10 days (7 for the OpenAI API Platform probes): treat that integration as not connected |
| Span probe returns `spans` greater than 0 | Integrated |
| Span probe returns `spans` equal to 0 | Not detected in the last 10 days |
| The command fails (error, timeout, permission denied) | Unknown, not absent: treat it as an integration that could not be verified and say so |

An integration type with no probe below is unknown too. Report it as not checked, not as missing.

## Metric probes

| Product | Integration type | Probe |
|---|---|---|
| Claude Code | `NATIVE_OTLP` | `count(increase(claude_code_cost_usage_USD_total[10d]) > 0)` |
| Claude Code | `CORALOGIX_HOOK` | `count(max_over_time(claude_code_session_repo_info[10d]))` |
| Claude Code | `VENDOR_ANALYTICS_API` | `count(max_over_time(anthropic_analytics_tokens{product=~"claude_code\|cowork"}[10d]))` |
| Claude Code | `VENDOR_ADMIN_API` | `count(max_over_time(anthropic_admin_api_key_usage[10d]))` |
| Claude Code and claude.ai | `VENDOR_COMPLIANCE_API` | `count(max_over_time(anthropic_compliance_org_users_total[10d]))` |
| claude.ai | `VENDOR_ANALYTICS_API` | `count(max_over_time(anthropic_analytics_tokens{product="chat"}[10d]))` |
| GitHub Copilot | `VENDOR_GITHUB_APP` | `count(max_over_time(github_copilot_org_daily_active_users[10d]))` |
| Cursor | `VENDOR_TEAM_API` | `count(max_over_time(cursor_member_info[10d]))` |
| Cursor | `VENDOR_ORG_API` | `count(max_over_time(cursor_org_members[10d]))` |
| Codex | `NATIVE_OTLP` | `count(max_over_time(codex_turn_e2e_duration_ms_count[10d]) > 0)` |
| Codex | `VENDOR_ANALYTICS_API` | `count(max_over_time(openai_analytics_codex_credits[10d]))` |
| Codex | `VENDOR_COMPLIANCE_API` | `count(sum_over_time(openai_compliance_events_total{event_type=~"CODEX_LOG\|CODEX_SECURITY_LOG"}[10d]) > 0)` |
| OpenAI API Platform (`API_PLATFORM`) | `VENDOR_ADMIN_API` | `sum(last_over_time(openai_administration_cost_usd[7d])) > 0` |
| OpenAI API Platform compliance (`API_PLATFORM_COMPLIANCE`) | `VENDOR_ADMIN_API` | `(count(last_over_time(openai_administration_project_api_key_info[7d])) > 0) or (count(last_over_time(openai_administration_admin_key_info[7d])) > 0)` |

In the table, `\|` is a literal `|` inside the regex; type it without the backslash.

Notes:

- The Claude Code `VENDOR_ADMIN_API` probe proves an Anthropic Admin key is connected, not that Claude Code is in use.
- The Anthropic compliance probe does not separate claude.ai from Claude Code: a hit marks both.
- The OpenAI API Platform usage and compliance probes are separate: an organization can have its keys and governance records ingested before it spends anything.

## Span probes

These two integrations send spans only, so they have no metric probe.

Cursor `CORALOGIX_HOOK`:

```bash
cx spans "source spans | filter \$l.serviceName == 'cursor-agent' | aggregate count() as spans" --start now-10d --end now -o json
```

GitHub Copilot `NATIVE_OTLP`:

```bash
cx spans "source spans | filter \$l.serviceName == 'github-copilot' || tags['otel.scope.name'] == 'github.copilot' | aggregate count() as spans" --start now-10d --end now -o json
```

The queries hold `'...'` literals, so they go in double quotes with `$l` escaped. Spans exported under a renamed service are missed; see github-copilot.md.

## Gemini CLI (CLI only)

Gemini CLI is not in the shared Code Agents list. To check it, run:

```bash
cx metrics query 'count(max_over_time(gemini_cli_session_count_total[10d]))' -o json
```

A non-empty result means Gemini CLI sends `gemini_cli_*` metrics; then read gemini-cli.md.

## Answer shape

List each product with the integration types that returned data, then the ones that could not be verified. If nothing returned data, say Code Agents has no connected integration in the last 10 days instead of reporting zero usage.
