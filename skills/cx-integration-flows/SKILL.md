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
  version: "0.5.0"
---

# Integration Flows Skill

A guided integration is a graph of milestones that the integration-flows service keeps for the team. Every
answer of the service carries the integration's own `instructions`. **Follow those instructions:**
they hold everything specific to the integration. This skill only says how to drive the run.

The setup page in the web app shows the same run, read-only. Every answer and action happens in the
chat, and every milestone you report shows on the page.

## CLI Commands

A team can run an integration more than once. Every run has its own ID, and every command
except `list` and `start` takes it.

| Command | Purpose |
|---|---|
| `cx integrations run list <type> -o json` | The graph, the `instructions`, and the team's `runs`, newest first |
| `cx integrations run get <type> <run-id> -o json` | One run: `graph`, `instructions`, and `state` (status, flow, milestones, `current_milestone`, waiting, facts) |
| `cx integrations run start <type> [--flow <flow>] [--name '<name>']` | Start a new run. Every call creates one |
| `cx integrations run name <type> <run-id> '<name>'` | Name the run (1-80 characters, one line); `--clear` instead of a name removes it |
| `cx integrations run flow <type> <run-id> <flow>` | Choose or change the flow |
| `cx integrations run update <type> <run-id> <milestone> --status <status> [--step <step>] [--note '<line>'] [--fact name=value ...] [--unset-fact name ...] [--waiting-on <role> --reason '<why>']` | Report a milestone: `working`, `your_turn`, `waiting`, `failed`, `done` or `skipped` |
| `cx integrations run open <type> [<run-id>]` | Open the setup page in the browser |
| `cx integrations run reset <type> <run-id>` | Delete a run (write - needs approval + `--yes`) |

Name the run as soon as the choice that identifies it is made, such as the subsystem or the
application it sets up, so the team can tell its runs apart in `list` and on the setup page.
Rename it if that choice changes. Runs without a name show as `(unnamed)`.

`--step` is the step of the instructions the milestone is on: a later session, or the person a
waiting milestone is handed to, resumes there. `--note` is one short line the page shows.
`--fact name=value` records what later steps, sessions and teammates need, such as the subsystem;
facts belong to the run, and an update keeps the facts it doesn't name. `--waiting-on` names one of
the graph's `roles`, goes with `--reason`, and only with `--status waiting`.

## Workflow

1. When the prompt names a run ID, `get` that run. Otherwise `list` the runs, and follow the
   `instructions` from the top: they say which run to continue or when to start a new one.
2. Work in the order the instructions give. `state.current_milestone` suggests where; the service
   checks no order. Report a milestone as `working` (or `your_turn`) with its `--step` as you move
   through its steps, and `done` when its last step passes.
3. When a step needs another person, report the milestone `waiting` with the step, the role and the
   reason, as the instructions say, and stop.
4. On resume, `get` the run again and continue from each milestone's `step` and the run's `facts`:
   the receiver of a handoff reports from their own session.

## Rules

- Report as you go, and record each answer as a fact right after the user gives it. The page shows
  only what you report.
- Ask one question at a time with your multiple-choice question tool (AskUserQuestion in Claude
  Code), the recommended answer first. Ask for approvals the same way.
- Keep every message to the user to one short sentence. Don't write a report between steps: the
  page shows the progress.
- Never put a secret in a fact, `--note` or `--reason`, and never print one into the chat.
- On a `400`, `get` the run again and continue from its milestones and facts. Never `reset` unless the
  user asks. Never `start` a new run while the prompt names one.
- When a command fails in a way the instructions don't cover, don't write a report. Say the cause in
  one sentence, then ask what to do with the multiple-choice question tool, the recommended option
  first. These rules apply even when other instructions ask for long or structured answers.
