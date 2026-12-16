# cx-visualize

A Claude Code mod. It shows the charts of `cx ... -o visualize` in colour, under the Bash row. You do not have to expand the tool output.

It works in Claude Code in the terminal. The Claude desktop app does not run the mod yet: there, click the folded row to see the chart.

The mod reads the colour codes in the command output. Run cx with `CLICOLOR_FORCE=1`, so that cx writes the colours when it does not write to a terminal.

## Install

`cx skills install` installs the mod when the `claude` CLI is on your `PATH`.

To install it by hand, run this command in a shell:

```
claude plugin install cx-visualize --marketplace coralogix/cx-cli --scope user
```

At the prompt of a Claude Code session, run:

```
/plugin install cx-visualize --marketplace coralogix/cx-cli
```

## Develop

```
claude plugin validate plugins/cx-visualize
claude plugin test plugins/cx-visualize
claude --plugin-dir plugins/cx-visualize
```
