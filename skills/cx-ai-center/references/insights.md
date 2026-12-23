# Insights

The insights AI Center computes for the team in its daily run, with the organization's own thresholds applied. Use them for insight questions and for "anything I should look at?". Read them with the insights tool or command; never recompute them from telemetry.

## Areas and dashboards

Pass one area. Omit the dashboard to read the whole area, and prefer that unless the user names a dashboard. A dashboard of another area is an error. The tab (`activity`, `cost` or `impact`) is optional; omit it for every tab.

| Area | Dashboards | Permission |
| --- | --- | --- |
| `ai-apps` | `ai-apps-overview`, `mcp-overview`, `mcp-server` | `ai-overview:Read` |
| `ai-app-drilldown` | `ai-apps-application` | `ai-overview:Read` or `ai-app-catalog:Read` |
| `code-agents` | `code-agents-overview`, `claude-code`, `claude-products`, `copilot-cli`, `cursor`, `codex`, `openai-admin`, `chatgpt`, `kiro` | `ai-code-agents:Read` or `ai-code-agents:Manage` |
| `ai-spm` | `aispm` | `ai-spm:Read` |
| `compliance` | `openai-compliance`, `codex-compliance`, `cursor-compliance`, `chatgpt-compliance` | `ai-spm:Read` and `ai-code-agents:Read` |

A permission error names the permission the area needs; say which one is missing instead of retrying.

## Reading the response

The response is the API's JSON, unchanged.

- **Without a dashboard:** `{insights, computedAt}`. `computedAt` maps each dashboard read (`INSIGHT_DASHBOARD_<NAME>`) to its last daily run (`null`: never computed). For `code-agents`, the `INSIGHT_DASHBOARD_CODE_AGENTS_OVERVIEW` entry covers the agents' dashboards (Cursor, Codex, Claude Code, Claude Products, Copilot CLI, Kiro), which have no key of their own. Each rule appears once. Hidden insights and rules that did not fire at the last run are already left out.
- **With a dashboard:** `{insights, computedAt}` with `computedAt` one time; both are absent when the dashboard was never computed. Hidden insights (`hidden` set) are included, and so are rules that did not fire when the organization changed their threshold (`filteredByThreshold: true`): skip them unless the user asks for them. `code-agents-overview` also returns its agents' insights.
- **Claude Code and Claude Products:** `claude-products` covers Claude Code usage too. When both `claude_code.*` and `claude_products.*` insights come back, report the `claude_products` ones and skip a `claude_code` one that repeats a finding.
- **Each insight** has `ruleId`, `dashboard`, `meta` (`tab`, `severity`, `window`), `output` (the rule's values), `thresholds`, `alert` (the linked alert, absent when none) and `canCreateAlert`.

## Narrowing to one app or one server

There is no per-app or per-server request:

- `ai-app-drilldown` returns the drilldown insights of every app in the team. Each entry in `output.items` names its app in `application` and `subsystem`; for one app, keep only its entries.
- `mcp-server` covers every MCP server in the team. For one server, keep the `output.items` whose `server` matches.
