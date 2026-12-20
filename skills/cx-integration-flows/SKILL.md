---
name: cx-integration-flows
description: >
  Use this skill when the user asks to "set up an integration with a guided flow", "run the
  integration flow", "start the guided integration", "continue the integration setup", "resume the
  setup", "pick up where we left off", "the admin finished the step", "show the setup progress",
  "open the setup page", or pastes a setup prompt from the Coralogix web app that runs
  `cx integrations run`. Runs a guided integration with the `cx integrations run` commands: the
  integration-flows service returns the integration's graph, the team's run and the instructions to
  follow, and every step is reported so the setup page in the web app shows the run live.
metadata:
  version: "0.4.0"
---

# Integration Flows Skill

A guided integration is a graph that the integration-flows service keeps for the team. Every
answer of the service carries the integration's own `instructions`. **Follow those instructions:**
they hold everything specific to the integration. This skill only says how to drive the run.

The setup page in the web app shows the same run, read-only. Every answer and action happens in the
chat, and every step you report shows on the page.

## CLI Commands

A team can run an integration more than once. Every run has its own ID, and every command
except `list` and `start` takes it.

| Command | Purpose |
|---|---|
| `cx integrations run list <type> -o json` | The graph, the `instructions`, and the team's `runs`, newest first |
| `cx integrations run get <type> <run-id> -o json` | One run: `graph`, `instructions`, and `state` (status, flow, `next_node`, nodes, milestones, waiting) |
| `cx integrations run start <type> [--flow <flow>] [--name '<name>']` | Start a new run. Every call creates one |
| `cx integrations run name <type> <run-id> '<name>'` | Name the run (1-80 characters, one line); `--clear` instead of a name removes it |
| `cx integrations run flow <type> <run-id> <flow>` | Choose or change the flow |
| `cx integrations run update <type> <run-id> <node> --status <status> [--details '<line>'] [--waiting-on <role> --reason '<why>']` | Report a node: `started`, `waiting`, `done`, `failed`, `skipped`, or back to `pending` |
| `cx integrations run open <type> [<run-id>]` | Open the setup page in the browser |
| `cx integrations run reset <type> <run-id>` | Delete a run (write - needs approval + `--yes`) |

Name the run as soon as the choice that identifies it is made, such as the subsystem or the
application it sets up, so the team can tell its runs apart in `list` and on the setup page.
Rename it if that choice changes. Runs without a name show as `(unnamed)`.

`--details` is one short line: answers later nodes need as `name=value`, and the evidence. The page
shows the answers of the user's own questions from it. `--waiting-on` and `--reason` go together,
and only with `--status waiting`.

## Workflow

1. When the prompt names a run ID, `get` that run. Otherwise `list` the runs, and follow the
   `instructions` from the top: they say which run to continue or when to start a new one.
2. Do only `state.next_node`. Report it as `started` when you begin and `done` when it passes, with
   the commands above. Each update returns the new state; continue from its `next_node`.
3. When a node needs another person, report it `waiting` with the role and the reason, as the
   instructions say, and stop.
4. On resume, `get` the run again: the receiver of a handoff reports from their own session.

## Rules

- Report each step as it happens, and each answer right after the user gives it. The page shows
  only what you report.
- Ask one question at a time with your multiple-choice question tool (AskUserQuestion in Claude
  Code), the recommended answer first. Ask for approvals the same way.
- Keep every message to the user to one short sentence. Don't write a report between steps: the
  page shows the progress.
- Never put a secret in `--details` or `--reason`, and never print one into the chat.
- On a `400` or `409`, `get` the run again and continue from its `next_node`. Never `reset` unless the
  user asks. Never `start` a new run while the prompt names one.
- When a command fails in a way the instructions don't cover, don't write a report. Say the cause in
  one sentence, then ask what to do with the multiple-choice question tool, the recommended option
  first. These rules apply even when other instructions ask for long or structured answers.
