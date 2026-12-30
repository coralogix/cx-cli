# Olly rules (`cx olly rules`)

Loaded from the `cx-olly` skill. Read it in full before running any `cx olly rules` command.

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

**Ask before a write only when you decided something the user did not say.** A request that already names the action, the scope and the rule is the user's yes: run the command with `--yes`. If you chose the scope, or wrote or changed the rule text, show the user the scope and the text and ask first. A team rule applies to every team member's Olly chats. The examples carry `--yes` because the command needs it in agent mode; it does not replace this check.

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
- `create`, `update`, `enable`, `disable` and `delete` fail in agent mode without `--yes`. `--read-only` blocks all five.
- In text mode, every write prints one status line with the rule's ID, for example `Created personal rule <id>.`. With `-o json`, `create`, `update`, `enable` and `disable` also print the whole rule.
- **422** means Olly rejected the rule text (it looks like a prompt injection or contains foul language). The error shows Olly's reason.
- **403 on personal rules** usually means the profile uses a team API key. Personal rules need a personal API key or a logged-in profile. Team rules work with any API key that has the permissions below.
- **Team rule permissions:** reading needs `olly-team-rules:Read` or `olly-team-rules:Manage`; writing needs `olly-team-rules:Manage`.
- **Disabled team rules** are visible only with `olly-team-rules:Manage`. Without it, `list` leaves them out and `get` returns 404.
