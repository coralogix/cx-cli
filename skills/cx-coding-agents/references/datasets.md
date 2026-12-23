# Raw datasets: where agent records are, and who can read them

Metrics did not move: totals, costs, tokens and counts come from the metrics each agent's reference names. This file is for the records behind them (logs and spans): which dataset holds them, how to read data split over two places, and how to tell a dataset the user may not read from a real 0.

Use a raw dataset only where a reference names it for a figure, or for a question about the records themselves. Never recompute from raw records a figure a reference takes from metrics: records are re-exported, so their sums are wrong.

## Where the records are

Records pulled from vendor APIs have the record type in `$d.stream` and its fields under `$d.data`. To see what a dataset holds: `source <dataset> | groupby $d.stream aggregate count() as records`, then read a few rows before using a field no reference names.

| Dataset | Holds | Metrics that show it is being collected |
|---|---|---|
| `default/ai.raw.openai.codex.logs` | `openai.compliance.` streams `codex`, `codex_content`, `codex_security`, `codex_tasks`, `codex_environments`, `remote_control_clients`, `remote_control_environments`, `remote_control_threads` | `openai_compliance_events_total{event_type=~"CODEX_LOG\|CODEX_SECURITY_LOG"}` |
| `default/ai.raw.openai.chatgpt.logs` | `openai.compliance.` streams `conversation_message`, `canvases`, and their `_content` | `openai_compliance_events_total{event_type="CONVERSATION_MESSAGE"}` |
| `default/ai.raw.openai.gpts.logs` | `openai.compliance.` streams `gpts`, `gpt_configs`, `gpt_shared_users` | `openai_compliance_events_total` |
| `default/ai.raw.openai.projects.logs` | `openai.compliance.` streams `projects`, `project_configs`, `project_shared_users` | `openai_compliance_events_total` |
| `default/ai.raw.openai.compliance_logs` | Every other `openai.compliance.` stream (`audit`, `auth`, `app`, `app_auth`, `costs`, `users`, `skills`, `plugins`, `agents`, `library_files`, `memories`, `automations`, `recordings`, ...), and the older records of the four rows above | `openai_compliance_events_total` |
| `default/ai.raw.openai.codex.analytics_logs` | Codex Analytics usage and code review (codex.md) | `openai_analytics_codex_credits` |
| `default/ai.raw.openai.admin_logs` | OpenAI API Platform: `openai.administration.` streams for usage, costs, projects, users, keys, roles, rate limits, audit | `openai_administration_cost_usd`, `openai_administration_project_api_key_info` |
| `default/ai.raw.anthropic.admin_logs` | Anthropic API keys and their usage (`anthropic.api_keys`, `anthropic.api_keys_usage`), Claude Code per user and day (`anthropic.claude_code`) | `anthropic_admin_api_key_usage` |
| `default/ai.raw.anthropic.analytics_logs` | Anthropic Analytics records: cost, usage, activity, skills, connectors | `anthropic_analytics_cost` |
| `default/ai.raw.anthropic.compliance_logs` | Anthropic Compliance records: activity events, users, projects, chats, organization settings | `anthropic_compliance_org_users_total` |
| `default/ai.raw.anthropic.claude_code.logs`, `default/ai.raw.anthropic.claude_code.spans` | Claude Code's own telemetry (claude-code.md) | `claude_code_session_count_total` |
| `default/ai.raw.anysphere.cursor.team_admin_logs` | Cursor team records: usage events, spend, members, groups, model access, audit (cursor.md) | `cursor_member_info` |
| `default/ai.raw.anysphere.cursor.team_analytics_logs` | Cursor analytics, AI code, conversation insights, Bugbot, client versions (Enterprise) | `cursor_ai_code_lines_total` |
| `default/ai.raw.anysphere.cursor.org_admin_logs` | Cursor organization records: pool, members, spend, usage events, groups | `cursor_org_members` |
| `default/ai.raw.anysphere.cursor.otel_logs` | Cursor's own OpenTelemetry export, not the Coralogix hook | none |
| `default/ai.raw.anysphere.cursor.spans` | Cursor hook spans that carry the source marker; the others are in `spans` | none |
| `default/ai.raw.github.copilot.cli.spans`, `default/ai.raw.github.copilot.cli.logs` | Copilot CLI telemetry that carries the source marker; the other spans are in `spans` | none |
| `default/ai.raw.aws.kiro.sessions_logs`, `default/ai.raw.aws.kiro.events_logs` | Kiro session and event records a team sends | none |
| `default/ai.raw.opensource.opencode_logs`, `default/ai.raw.opensource.opencode_spans` | OpenCode telemetry | none |
| `system/ai.coding_agents_roi_lifecycle` | PRs, tickets and session links (roi.md). Not restricted by default | none |

Codex's own telemetry (codex.md, CLI logs and spans) is still in the default `logs` and `spans`.

## Data split over two places

Three kinds of records can be in two places, and no record is in both, so read both together:

| Records | Read |
|---|---|
| Codex, ChatGPT, GPT and project streams of the OpenAI Compliance export (they moved around 2026-12-17; older records were not copied) | `source <their dataset above> \| union (source default/ai.raw.openai.compliance_logs)` |
| Cursor hook spans | `source spans \| union (source default/ai.raw.anysphere.cursor.spans)` |
| Copilot CLI spans | `source spans \| union (source default/ai.raw.github.copilot.cli.spans)` |

Put the filters after the union. One unreadable source fails the whole query: with `source does not exist`, run it again without the source the error names; with `mixing dataset_version_id selectors`, run each source alone. Then answer from what could be read and say what may be missing: for the OpenAI streams, records after (or before) the move; for spans, those that carry the marker. Never present that part as the whole.

## No access, or really 0

Every `default/ai.raw.*` dataset is restricted by default: nobody reads it until an admin grants access, dataset by dataset, so a user can read one and not another. A dataset the user may not read and one that is not there give the same error, `source does not exist`, and a restricted one is also left out of dataset lists. Decide with the metrics column above, read over 30 days:

| The query | The metrics | Say |
|---|---|---|
| Works, no rows | any | First check the time range and filters. Then: 0 in this window. A grant can also be limited to some records, so if the metrics show activity in the same window, say the user's access may be limited, not 0 |
| `source does not exist` | Have data | The data is collected, and most likely the user has no access to this dataset. Not 0 |
| `source does not exist` | Empty | This integration does not look connected. Not 0 |
| `source does not exist` | none in the table | Cannot tell: either no access or nothing was sent. If the integrations check lists the agent's `NATIVE_OTLP` or `CORALOGIX_HOOK`, no access is likely |

When access is the likely cause, name the dataset and tell the user what to ask for: an admin who can manage dataset access policies (permission `TEAM-DATASETS:UPDATEACCESSPOLICY`, in the Data Admin and Platform Admin roles) gives the user's group **Read** on that dataset. Give what the metrics can still answer. Never change access yourself.

Team API keys are denied on these datasets by default, whatever access the person has. When the connection uses a team API key, say that this is the likely cause, and that signing in as a user who has Read avoids it.
