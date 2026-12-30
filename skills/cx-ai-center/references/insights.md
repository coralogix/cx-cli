# Insights

The insights AI Center computes for the team in its daily run, with the organization's own thresholds applied. Use them for insight questions and for "anything I should look at?". Read them with the insights tool or command and answer with the insight's own values (`output`, `computedAt`) as they are: never recompute, re-derive or check them from telemetry, even when a telemetry figure is close. Counts, totals and shares come from the card's own summary fields in `output` (for example a count, a total and a share): never recount `output.items` by a field, and never pool or average a share across items yourself. A rule missing after reading the area where its topic lives (below) did not fire: say so.

## Areas and dashboards

Pass one area. Omit the dashboard to read the whole area, and prefer that unless the user names a dashboard. A dashboard of another area is an error. The tab (`activity`, `cost` or `impact`) is optional: pass it when the question names one, omit it for every tab.

| Area | Dashboards | Permission |
| --- | --- | --- |
| `ai-apps` | `ai-apps-overview`, `mcp-overview`, `mcp-server` | `ai-overview:Read` |
| `ai-app-drilldown` | `ai-apps-application` | `ai-overview:Read` or `ai-app-catalog:Read` |
| `code-agents` | `code-agents-overview`, `claude-code`, `claude-products`, `copilot-cli`, `cursor`, `codex`, `openai-admin`, `chatgpt`, `kiro` | `ai-code-agents:Read` or `ai-code-agents:Manage` |
| `ai-spm` | `aispm` | `ai-spm:Read` |
| `compliance` | `openai-compliance`, `codex-compliance`, `cursor-compliance`, `chatgpt-compliance` | `ai-spm:Read` and `ai-code-agents:Read` |

A permission error names the permission the area needs; say which one is missing instead of retrying.

Where a topic lives:
- AI applications (prompts, cache, tools of the apps): area `ai-apps`, dashboard `ai-apps-overview`. MCP servers: dashboards `mcp-overview` and `mcp-server`. A question about AI applications never reports MCP rules, and the reverse.
- One app's drilldown findings: area `ai-app-drilldown`.
- A coding agent or AI vendor product (Cursor, Codex, Claude Code, Claude products, Copilot CLI, Kiro, the OpenAI org, ChatGPT): usage, seats, spend and clients are in area `code-agents`; governance and configuration risks (limits, keys, environments, members, settings, apps, automations) in area `compliance`, dashboards named `<vendor>-compliance`. When unsure, read both. A question about a vendor's insights in general ("the insights for Cursor", how many there are, what each flags) is answered from that vendor's own dashboard rules (`cursor.*`); a `<vendor>_compliance.*` rule joins the answer only when the question asks about its topic or about compliance.
- AI security posture findings: area `ai-spm`.
- A rule not found in the first area read: read the other areas before saying it is not there.
- Hidden insights and changed thresholds: read every area in the table with `include_all` (no tab), one call per area; only `include_all` reads include them. An insight is hidden when `hidden` is set, and its threshold was changed when an entry of `thresholds` has a `value` that differs from its `defaultValue`. Answer no only after every area was read with `include_all`; a no from other reads is a guess.

## Rule ids

A `ruleId` is `<dashboard in snake case>.<rule>` (`claude_products.heavySessions`). Find a rule by listing the `ruleId`s the read returned and matching them to the question by name and `output`; never filter on a guessed id. The ids of the ai-apps and compliance areas:

- `ai_apps_overview`: `largeSystemPrompt`, `longConversations`, `lowCacheHitRate`, `toolCallChains`, `truncatedResponses`, `unusedTools`.
- `ai_apps_application` (one app's drilldown): `largeSystemPrompt`, `longConversations`, `lowCacheHitRate`, `toolCallChains`, `truncatedResponses`, `unusedTools`.
- `mcp_overview`: `failingTool`, `slowTool`. `mcp_server`: `failingTool`, `slowTool`, `invalidParams`, `callerErrors`, `rejectedMethods`, `timeouts`, `slowFailures`, `runawayTraces`, `discoveryOverhead`.
- `openai_compliance` (OpenAI org projects and keys): `defaultRateLimits`, `mtlsOff`, `unrestrictedModelAccess`.
- `codex_compliance`: `formerMemberEnvironments`, `organizationExposure`, `repeatedFailedLogins`, `patchPrsOpened`, `multipleSourceIps`, `remoteControlFootprint`.
- `chatgpt_compliance`: `orphanedAutomations`, `staleAppServers`, `unprotectedDevices`.
- `cursor_compliance`: `removedMemberActing`, `offboardingIncomplete`, `orphanedAutomations`, `personalKeysRetained`, `ssoGuardWeakened`, `serviceAccountKeyUnscoped`, `controlsDeleted`, `controlEditedInPlace`, `localMcpAdded`, `externalMemberDomains`, `privilegedShare`, `disabledModelUsed`, `manyIpsPerUser`, `spendLimitRemoved`, `idleServiceAccounts`, `outdatedClients`, `shortLivedAccess`, `controlsCreatedInactive`, `newModelUsed`, `pullBurst`, `membersWithoutLimit`, `serviceAccountCostRising`.

## Reading the response

The response is the API's JSON, unchanged.

- **Without a dashboard:** `{insights, computedAt}`. `computedAt` maps each dashboard read (`INSIGHT_DASHBOARD_<NAME>`) to its last daily run (`null`: never computed). For `code-agents`, the `INSIGHT_DASHBOARD_CODE_AGENTS_OVERVIEW` entry covers the agents' dashboards (Cursor, Codex, Claude Code, Claude Products, Copilot CLI, Kiro), which have no key of their own. Each rule appears once. Hidden insights and rules that did not fire at the last run are already left out.
- **With a dashboard:** `{insights, computedAt}` with `computedAt` one time; both are absent when the dashboard was never computed. `code-agents-overview` also returns its agents' insights.
- **Hidden and not fired:** hidden insights (`hidden` set) and rules that did not fire at the last run (`filteredByThreshold: true`) come back only with `include_all`. Skip one that comes back without it. `filteredByThreshold` does not say that a threshold was changed: only a `thresholds` entry whose `value` differs from its `defaultValue` says that.
- **Claude Code and Claude Products:** `claude-products` covers Claude Code and Cowork usage too, so a Claude Code or Cowork question reads `claude_products.*` first. When `claude_products.*` and `claude_code.*` or `claude_code_cowork.*` insights come back, report the `claude_products` one, with its own values, and skip a `claude_code` or `claude_code_cowork` one with the same rule name, even when the question says "Claude Code and Cowork".
- **Each insight** has `ruleId`, `dashboard`, `meta` (`tab`, `severity`, `window`), `output` (the rule's values), `thresholds`, `alert` (the linked alert, absent when none) and `canCreateAlert`.
- **Items are capped:** each insight has at most `limit` entries in `output.items` (default 5), biggest first, and a list inside an item (for example `members`) has at most `limit` entries too. When a list was cut, `<name>Total` next to it is the full count (`output.itemsTotal`, `membersTotal`). Without a filter, take counts from the card's summary fields. With `application`, `subsystem` or `server`, the count is the number of matching items, or `output.itemsTotal` when the list was cut; skip any other field in `output`, because it counts the whole team. Raise `limit` only when the user asks for the full list.
- **Match the measure, not only the name:** rules with similar names can measure different things (`claude_products.costConcentration` is a token share on the activity tab, `claude_products.userCostConcentration` a spend share on the cost tab). Pick the rule whose `output` holds the measure the question asks for (a spend or cost share for a cost question, a token share for a usage question), and quote that field.

## Narrowing to one app or one server

- For one app, read area `ai-app-drilldown` with `application` and `subsystem`. For one MCP server, read area `ai-apps` with `server`. Each filter works only in that area. An insight with no item for the app or server is left out: say the app or server is not flagged when none comes back.
- If `output.items` of other apps or servers still come back, keep only the items that match. Any insight whose `output.items` name an app (`application` and `subsystem`, in any area): for one app, keep only the items that match both.
- A question about one app is answered from its `ai_apps_application.*` insight, never from the `ai_apps_overview.*` insight of the same rule, even when that one's items name the app: the two are computed separately and their values differ. The card shows the app's own item: its fields (for example the app's tool calls and its tools) replace the insight's team-wide totals.
- `mcp-server` covers every MCP server in the team. For one server, pass `server`, and keep only the `output.items` whose `server` matches.
