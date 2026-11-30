---
name: cx-olly
description: This skill should be used when the user asks to "chat with AI", "ask Olly", "ask the agent", "send message to AI", "continue a chat", "follow up on chat", "list chats", "find a chat ID", "show chat history", "rename a chat", "delete a chat", "share a chat", "stop Olly", "cancel a running answer", "which models does Olly support", "list Olly models", "get artifact", "download artifact", "list artifacts", "retrieve generated content", "AI-generated charts", "AI analysis", "conversational observability", "natural language query", "Olly rules", "list Olly rules", "add a rule for Olly", "team rules", "custom instructions for Olly", "Olly skills", "list Olly skills", "add a skill to Olly", "upload a SKILL.md to Olly", "team skills", "enable or disable an Olly skill", or wants to interact with the Coralogix Observability Agent (Olly) using the cx CLI.
metadata:
  version: "0.1.0"
---

# Olly Observability Agent Skill

Use this skill to interact with Coralogix's Observability Agent (Olly) via the `cx olly` CLI commands. Olly can analyze your observability data, answer questions about alerts, metrics, logs, and generate artifacts like charts and reports.

`cx olly ask` defaults `--agent-to-agent-mode` to **false**. **If you're an LLM/agent, pass `--agent-to-agent-mode`** - see "Agent-to-agent mode" below.

## CLI Commands

| Command | Purpose | Key flags |
|---|---|---|
| `cx olly ask "message"` | Send a message to the Observability Agent | `--chat-id`, `--model`, `--timeout`, `--agent-to-agent-mode` |
| `cx olly chats list` | List chats, most recently active first | `--type`, `--metadata`, `--limit`, `--offset` |
| `cx olly chats get <chat-id>` | Show a chat with its messages | - |
| `cx olly chats rename <chat-id> <title>` | Change the title | `--yes` |
| `cx olly chats delete <chat-id>` | Delete the chat and everything in it | `--yes` |
| `cx olly chats share <chat-id>` | Change who can see the chat | `--with`, `--entity-id`, `--yes` |
| `cx olly chats stop <chat-id> <interaction-id>` | Stop an answer that is still running | - |
| `cx olly models` | List the model IDs `ask --model` accepts | - |
| `cx olly artifacts list` | List generated artifacts, newest first | `--chat-id`, `--type`, `--start`/`--end` (creation time), `--limit`, `--offset` |
| `cx olly artifacts get <id>` | Get artifact content by ID | - |
| `cx olly rules list` | List rules | `--team` |
| `cx olly rules get <rule-id>` | Show one rule with its full text | `--team` |
| `cx olly rules create --rule <text>` | Create a rule | `--team`, `--yes` |
| `cx olly rules update <rule-id> --rule <text>` | Replace a rule's text | `--team`, `--yes` |
| `cx olly rules enable <rule-id>` / `disable <rule-id>` | Turn a rule on or off | `--team`, `--yes` |
| `cx olly rules delete <rule-id>` | Delete a rule | `--team`, `--yes` |
| `cx olly skills list` | List Olly's skills, with full content in `-o json` | `--team` |
| `cx olly skills create --name <name> --description <text> --content-file <path>` | Create a skill from a file | `--team`, `--yes` |
| `cx olly skills update <skill-id>` | Change the name, description or content | `--name`, `--description`, `--content-file`, `--team`, `--yes` |
| `cx olly skills enable <skill-id>` / `disable <skill-id>` | Turn a skill on or off | `--team`, `--yes` |
| `cx olly skills delete <skill-id>` | Delete a skill | `--team`, `--yes` |

**Output format:** append `-o json` or `-o toon` for machine-readable output.

**Single-profile only:** `cx olly` commands do not support multi-profile fan-out. Use `-p <profile>` to specify a single profile.

## Running Olly (async by default)

**Run `cx olly ask` asynchronously by default:** launch it as a **background process and poll it for completion** rather than blocking on it. Olly investigations routinely take minutes, so this is the normal mode for `cx olly ask`.

Only run `cx olly ask` inline (foreground, blocking) for a short question you expect Olly to answer quickly — a quick lookup or a one-line follow-up. When in doubt, run it in the background.

## Chat Commands

### Start a new conversation

```bash
cx olly ask "What alerts fired today?" --agent-to-agent-mode
```

This creates a new chat and returns a response along with a **Chat ID** that you can use for follow-up questions.
Remove `--agent-to-agent-mode` if you don't have context to share (like quick access to source files) or if the created chat is only for human usage.

### Continue an existing chat

```bash
cx olly ask "Tell me more about the error rates" --chat-id <chat-id> --agent-to-agent-mode
```

Use `--chat-id` to continue a conversation and maintain context from previous messages. Background the follow-up too when it kicks off another investigation.

### Model selection

The default is `gpt-5.2`. The available models differ by region and change over time, so list them instead of guessing:

```bash
cx olly models
cx olly ask "Explain this error" --model <model-id> --agent-to-agent-mode
```

### Timeout

For complex queries that may take longer, increase Olly's response timeout
(default: 900 seconds):

```bash
cx olly ask "Deep analysis of last week's incidents" --timeout 1800 --agent-to-agent-mode
```

`--http-timeout <SECONDS>` (or `CX_HTTP_TIMEOUT`) sets the HTTP request
deadline for all CLI commands, including Olly. It is separate from the Olly
response timeout.

### Agent-to-agent mode

`--agent-to-agent-mode` defaults to `false`, since `cx olly ask` is used directly by humans as well as by agents. **If you're an LLM/agent, pass `--agent-to-agent-mode`** to opt into shorter, sub-agent-style responses: no charts/tables, clarifying questions instead of guessing, and reliance on your broader context.

```bash
cx olly ask "Analyze this for me" --agent-to-agent-mode
```

**It's per-call, not per-chat.** `--chat-id` does not remember it - re-pass `--agent-to-agent-mode` on every follow-up turn, or the mode silently flips back to human-facing mid-conversation.

## Chats

### Find a chat

```bash
cx olly chats list
cx olly chats list --type ai_connector --limit 10
cx olly chats list --limit 50 --offset 50
cx olly chats list --metadata '{"scheduled_task_id":"<id>"}' -o json
```

Chats are listed most recently active first, 50 at a time by default (`--limit` 1-10000, `--offset` to page). Use the `id` with `cx olly ask --chat-id` or `cx olly chats get`.

- `--type` is one of `web`, `api`, `slack`, `teams`, `query_assistant`, `ai_connector`, `cases`, `scheduled`. Chats created by `cx olly ask` are `ai_connector`.
- `--metadata` takes a JSON object and returns only the chats whose metadata contains it. Invalid JSON fails before any request is sent.

### Read a chat

```bash
cx olly chats get <chat-id>
cx olly chats get <chat-id> -o json
```

Text mode prints the conversation in order (who said what). `-o json` prints the full API response, including `messages` and `interactions`. In text and toon mode a chat over the configured size limit is written to a temp file and the path is printed.

### Rename, share, delete

These change the chat, so they need confirmation. As an agent, ask the user first, then re-run with `--yes`. `--read-only` blocks them.

```bash
cx olly chats rename <chat-id> "Checkout latency investigation" --yes
cx olly chats share <chat-id> --with org --yes
cx olly chats share <chat-id> --with private --yes
cx olly chats share <chat-id> --with entities --entity-id <id> --entity-id <id> --yes
cx olly chats delete <chat-id> --yes
```

- `share --with` is `private` (only the owner), `org` (the whole organization) or `entities` (the IDs given with `--entity-id`, which is required for `entities` and rejected otherwise).
- `delete` also deletes the chat's interactions, artifacts and uploaded files. It cannot be undone. Only the chat's owner can delete it; anyone else gets a 404.

### Stop a running answer

```bash
cx olly chats stop <chat-id> <interaction-id>
```

`stop` runs without a confirmation prompt (`--read-only` still blocks it). The interaction ID is in the output of `cx olly ask -o json` and under `interactions` in `cx olly chats get <chat-id> -o json`. If the answer has already finished, the command fails with the API's message (400).

## Artifacts

Olly can generate artifacts like query results, previews, and citations. Artifact IDs appear as links in the agent's response text.

### List artifacts

```bash
cx olly artifacts list
cx olly artifacts list -o json
cx olly artifacts list --chat-id <chat-id>
cx olly artifacts list --type coralogix_metrics --start now-1d
cx olly artifacts list --limit 5 --offset 5
```

With no flags it returns the newest 100 artifacts across all chats. Narrow it with:

| Flag | Meaning |
|---|---|
| `--chat-id <id>` | Only artifacts from one chat (the chat ID that `cx olly ask` prints) |
| `--type <type>` | One of `coralogix_dataprime`, `coralogix_metrics`, `kubernetes_query_results`, `alert_watch_data`, `github_file_content`, `sandbox_generated_file`, `schema_health_suggestions` |
| `--start <time>` / `--end <time>` | Creation time window, inclusive. ISO 8601 or relative (`now-1h`) |
| `--limit <n>` / `--offset <n>` | Paging. `--limit 5 --offset 5` is the second page of five |

Each row has `id`, `type`, `chat_id`, `chat_title`, `chat_type`, `interaction_id` and `created_at`. The list carries no content. Use `artifacts get <id>` for the content.

### Get artifact content

```bash
cx olly artifacts get <artifact-id>
cx olly artifacts get <artifact-id> -o json
```

The `artifacts get` command automatically:
1. Fetches artifact metadata
2. Downloads content from the presigned URL
3. **Decompresses gzip** content
4. **Parses JSON** and uses spill logic for large content
5. Saves non-JSON text to a temp file

Output behavior:
- **JSON content**: Displayed directly, or spilled to file if large
- **Text content**: Saved to temp file (e.g., `/tmp/cx_results_artifact_<id>_<hash>.txt`)

## Rules

Rules are instructions Olly follows when it answers. Personal rules apply to your own chats. Team rules apply to everyone on the team. Without `--team` the commands act on personal rules; with `--team` they act on team rules.

### List and read rules

```bash
cx olly rules list
cx olly rules list --team -o json
cx olly rules get <rule-id>
cx olly rules get <rule-id> --team -o json
```

A rule has `id`, `rule` (the text), `enabled` and `created_at`. The `list` table cuts long rule text; `-o json` and `rules get` show the full text.

### Create and change rules

```bash
cx olly rules create --rule "Answer in English" --yes
cx olly rules create --rule "Always link the runbook" --team --yes
cat rule.txt | cx olly rules create --rule - --yes
cx olly rules update <rule-id> --rule "Answer in English, briefly" --yes
cx olly rules disable <rule-id> --team --yes
cx olly rules enable <rule-id> --team --yes
cx olly rules delete <rule-id> --yes
```

- `--rule -` reads the rule text from stdin.
- `create`, `update`, `enable`, `disable` and `delete` ask for confirmation. In agent mode they fail without `--yes`: ask the user to confirm, then re-run with `--yes`. `--read-only` blocks all five.
- `create` and `update` print the rule with `-o json`, so the new rule's `id` can be read from the output.
- **422** means Olly rejected the rule text (it looks like a prompt injection or contains foul language). The error shows Olly's reason.
- **403 on personal rules** usually means the profile uses a team API key. Personal rules need a personal API key or a logged-in profile. Team rules work with any API key that has the permissions below.
- **Team rule permissions:** reading needs `olly-team-rules:Read` or `olly-team-rules:Manage`; writing needs `olly-team-rules:Manage`.
- **Disabled team rules** are visible only with `olly-team-rules:Manage`. Without it, `list` leaves them out and `get` returns 404.

## Olly Skills

An Olly skill is a named set of instructions, with a description, that Olly loads in a chat when the description fits the question. These skills are stored in Olly and used by Olly. They are **not** the cx agent skills on disk (like this file); those are installed with `cx skills install`.

Personal skills are available in your own chats. Team skills are available to everyone on the team. Without `--team` the commands act on personal skills; with `--team` they act on team skills.

### List and read skills

```bash
cx olly skills list
cx olly skills list --team
cx olly skills list -o json
cx olly skills list -o json | jq '.[] | select(.name == "Checkout runbook")'
```

There is no `skills get`. `list -o json` returns every skill with `id`, `name`, `description`, `content`, `enabled`, `created_at`, `scope` and `manual`. Team skills also have `updated_at`, `updated_by_display_name` and `extension_id`. The text table leaves the content out and cuts long descriptions.

### Create and change skills

```bash
cx olly skills create --name "Checkout runbook" --description "Steps for checkout incidents" --content-file SKILL.md --yes
cx olly skills create --name deploy-checks --description "What to verify after a deploy" --content-file SKILL.md --team --yes
cat SKILL.md | cx olly skills create --name notes --description "Team notes" --content-file - --yes
cx olly skills update <skill-id> --description "Steps for checkout and payment incidents" --yes
cx olly skills update <skill-id> --content-file SKILL.md --team --yes
cx olly skills disable <skill-id> --team --yes
cx olly skills enable <skill-id> --team --yes
cx olly skills delete <skill-id> --yes
```

- `--content-file <path>` uploads the file's content unchanged. `--content-file -` reads it from stdin.
- `update` needs at least one of `--name`, `--description` and `--content-file`. Fields that are left out keep their value.
- `create`, `update`, `enable`, `disable` and `delete` ask for confirmation. In agent mode they fail without `--yes`: ask the user to confirm, then re-run with `--yes`. `--read-only` blocks all five.
- With `-o json` every write except `delete` prints the skill, so the new skill's `id` can be read from the output.

**Limits**, checked by the CLI before the request:

| Field | Limit |
|---|---|
| `--name` | 1-64 characters: letters (a-z, A-Z), digits, hyphens and spaces. No hyphen at the start or end |
| `--description` | 1-1,200 characters |
| content | 1-40,960 characters, not blank |
| Number of skills | 30 per user (personal), 30 per team (team) |

**Errors:**

- **409** means the name is already taken or the limit of 30 skills is reached. Names are compared without case, and a space counts as a hyphen, so `My Runbook` and `my-runbook` are the same name. Run `cx olly skills list` to see which it is.
- **422** means Olly rejected the skill: the name is the name of a built-in skill, or the content looks like a prompt injection or contains foul language. The error shows Olly's reason.
- **403 on personal skills** usually means the profile uses a team API key. Personal skills need a personal API key or a logged-in profile. Team skills work with any API key that has the permissions below.
- **Team skill permissions:** reading needs `olly-team-skills:View` or `olly-team-skills:Manage`; writing needs `olly-team-skills:Manage`.
- **Extension skills:** a team skill with an `extension_id` is managed by a Coralogix Extension. It can be enabled, disabled or deleted, but `update` returns 403. To change it, create a new skill with a copy of its content.

## Workflow Examples

### Investigate an issue

```bash
# Start investigation — run in the background and poll for completion
cx olly ask "Why is the checkout service showing high latency? Check logs with 'checkout:' strings and aws related metrics" --agent-to-agent-mode

# Follow up with the chat ID from the response — also background and poll
cx olly ask "What changed in the last hour?" --chat-id 3f2b8c1e-7a4d-4e9b-9c2a-1d5e6f7a8b9c --agent-to-agent-mode

# Once the interaction has completed, get any generated charts
cx olly artifacts list --chat-id 3f2b8c1e-7a4d-4e9b-9c2a-1d5e6f7a8b9c -o json | jq -r '.[].id'
cx olly artifacts get <artifact-id>
```

### Get JSON output for scripting

```bash
# Get response as JSON
cx olly ask "List top 5 error messages" -o json --agent-to-agent-mode | jq '.response'

# Parse artifacts
cx olly artifacts list -o json | jq '.[] | {id, type, chat_title, created_at}'
```

### Detailed analysis with specific model

```bash
cx olly ask "Perform root cause analysis for the outage on 2024-01-15" \
  --model claude-sonnet-4-5 \
  --timeout 1800 \
  --agent-to-agent-mode
```

## Key Principles

- **Async by default** - run `cx olly ask` as a background process and poll it for completion; only run inline (blocking) for short questions you expect Olly to answer quickly
- **Chat IDs enable context** - save the Chat ID from responses to continue conversations; `cx olly chats list` finds one you lost
- **Do not guess model IDs** - run `cx olly models`
- **Use `-o json` for scripting** - pipe to `jq` for filtering and extraction
- **Artifact IDs are in response text** - look for markdown links like `[Chart](https://...artifact_view/<id>)`
- **Single-profile only** - `cx olly` does not support multi-profile queries
- **Olly skills are not cx skills** - `cx olly skills` manages the skills Olly uses in chats; `cx skills install` installs the agent skills for coding agents
- **Large artifacts auto-spill** - JSON content over the configured limit is saved to temp files
- **Check source code before asking** - give Olly concrete context from the source code if available, such as which metric to start investigating from, before calling it
- **Limit investigation scope** - guide Olly to the correct limited scope, for example limit to just logs or to specific time ranges
- **Pass `--agent-to-agent-mode` when calling as an LLM/agent** - it defaults to `false` (human-facing); agents should opt in for shorter, sub-agent-style responses

## Related Skills

- **`cx-telemetry-querying`** - for direct DataPrime/PromQL queries without AI agent assistance (covers logs, spans, metrics, RUM)
- **`cx-alerts`** - for managing alert definitions
