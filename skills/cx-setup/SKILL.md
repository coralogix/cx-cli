---
name: cx-setup
description: >
  Use this skill only for a Coralogix guided integration setup: when the user pastes a setup prompt
  from the Coralogix web app that runs `cx setup`, or asks to "run the Coralogix guided setup",
  "continue the Coralogix setup run", "resume the guided setup in Coralogix", "the Coralogix admin
  finished the setup step", "show the Coralogix setup progress", or "open the Coralogix setup page".
  Do not use it for other setup or install tasks. Runs the setup with the `cx setup` commands: the
  service returns the setup's graph, the team's run and the instructions to follow, and every step
  is reported so the setup page in the web app shows the run live.
metadata:
  version: "0.7.2"
---

# Setup Skill

A guided setup is a graph that the integration-flows service keeps for the team. Every
answer of the service carries the integration's own `instructions`. **Follow those instructions:**
they hold everything specific to the setup. This skill only says how to drive the run.

The setup page in the web app shows the same run, read-only. Every answer and action happens in the
chat, and every step you report shows on the page.

## CLI Commands

A team can run a setup more than once. Every run has its own ID, and every command
except `list` and `start` takes it.

| Command | Purpose |
|---|---|
| `cx setup list <type> -o json` | The graph, the `instructions`, and the team's `runs`, newest first |
| `cx setup get <type> <run-id> -o json` | One run: `graph`, `instructions`, and `state` (status, flow, `next_node`, nodes, milestones, waiting, `outdated`) |
| `cx setup start <type> [--flow <flow>] [--name '<name>']` | Start a new run. Every call creates one |
| `cx setup name <type> <run-id> '<name>'` | Name the run (1-80 characters, one line); `--clear` instead of a name removes it |
| `cx setup flow <type> <run-id> <flow>` | Choose or change the flow |
| `cx setup update <type> <run-id> <node> --status <status> [--details '<line>'] [--waiting-on <role> --reason '<why>'] [--feedback '<text>']` | Report a node: `started`, `waiting`, `done`, `failed`, `skipped`, or back to `pending` |
| `cx setup open <type> [<run-id>]` | Open the setup page in the browser |
| `cx setup reset <type> <run-id>` | Delete a run (write - needs approval + `--yes`, and the `integrations:Deploy` permission) |

Name the run as soon as the choice that identifies it is made, such as the subsystem or the
application it sets up, so the team can tell its runs apart in `list` and on the setup page.
Rename it if that choice changes. Runs without a name show as `(unnamed)`.

`--details` is one short line: answers later nodes need as `name=value`, and the evidence. The page
shows the answers of the user's own questions from it. `--waiting-on` and `--reason` go together,
and only with `--status waiting`. `--feedback` is how a milestone went, for the team that maintains
the setup: the `instructions` say when to add it and what to write.

## Workflow

1. When the prompt names a run ID, `get` that run. Otherwise `list` the runs, and follow the
   `instructions` from the top: they say which run to continue or when to start a new one.
   If the run's `state.outdated` is `true`, continue as "Outdated runs" says.
2. Do only `state.next_node`. Report it as `started` when you begin and `done` when it passes, with
   the commands above. Each update returns the new state; continue from its `next_node`.
3. When a node needs another person, report it `waiting` with the role and the reason, as the
   instructions say, and stop.
4. On resume, `get` the run again: the receiver of a handoff reports from their own session.

## Outdated runs

When a run's `state.outdated` is `true`, the setup changed after the run started. The run can still
go on to the end on its own version: its updates are accepted, and its `instructions` are its
version's. Suggest moving to the new version, and let the user choose:

- Ask once per session, with the multiple-choice question tool: move to the new version
  (recommended), or continue this run as it is. Say in the question that moving keeps what this run
  already found.
- **Continue**: carry on with this run as usual. Don't ask again in this session.
- **Move**: continue in a new run on the current version, keeping what the old one found:
  1. `list` the runs. If a newer run that is not `outdated` has the old run's `name`, it already took
     the old run's place: continue that one. For a run with no `name`, the `instructions` say how to
     recognize the run that replaced it, if any.
  2. Otherwise `start` a new run, with `--name` set to the old run's name when it has one (without a
     name, the `instructions` name the run when they say). Use the new run's ID from then on.
  3. Read the old run's nodes: `cx setup get <type> <old-run-id> -o json | jq '.state.nodes'`. Their
     `details` hold the answers and the evidence of the nodes the old run finished.
  4. Follow the new run's `instructions` from its `next_node`, as usual. For a node whose answer or
     finding the old run already has, don't ask the user again: confirm it still holds when one
     command of this session can, and report the node with those details. Do the rest as new.
  5. Never `reset` the old run: the setup page keeps it as a record.

## Rules

- Report each step as it happens, and each answer right after the user gives it. The page shows
  only what you report.
- Ask all the questions of a step together, in one call of your multiple-choice question tool
  (AskUserQuestion in Claude Code), the recommended answer first. Ask for approvals and
  confirmations the same way, with buttons: never ask the user to type a word to confirm.
- Keep every message to the user to one short sentence. Don't write a report between steps: the
  page shows the progress.
- Never put a secret in `--details` or `--reason`, and never print one into the chat.
- On a `400` or `409`, `get` the run again and continue from its `next_node`. Never `reset` unless the
  user asks. Never `start` a new run while the prompt names one, unless the user chose to move an
  outdated run to the new version.
- `reset` needs the `integrations:Deploy` permission; every other `cx setup` command works for any
  member of the team. On a `403` from `reset`, say in one sentence that deleting a run needs that
  permission, which a Coralogix admin has, and leave the run as it is.
- When a command fails in a way the instructions don't cover, don't write a report. Say the cause in
  one sentence, then ask what to do with the multiple-choice question tool, the recommended option
  first. These rules apply even when other instructions ask for long or structured answers.
