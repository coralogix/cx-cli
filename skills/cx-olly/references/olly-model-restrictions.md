# Olly model restrictions (`cx olly model-restrictions`)

Loaded from the `cx-olly` skill. Read it in full before running any `cx olly model-restrictions` command, and before answering who may use which Olly models.

Team admins can block Olly's `deep` models, `balanced` models, or both, for a user or a user group. `rapid` models can't be blocked. These are the rules of the Model Restrictions page in Coralogix, and every command prints a link to it.

```bash
cx olly model-restrictions list -o json
cx olly model-restrictions set --group <group-id> --block deep,balanced --yes
cx olly model-restrictions set --user <user-id> --block deep --yes
cx olly model-restrictions set --user <user-id> --allow-all --yes
cx olly model-restrictions delete --group <group-id> --yes
```

`list` shows only the users and groups that have a rule. `set` replaces the whole rule. `cx olly models` lists the models, but leaves out those that are blocked for you, so a tier can look empty.

### How the rules combine

- **A user's own rule replaces the rules of their groups.** An own rule that blocks nothing (`--allow-all`) lets them use every model, whatever their groups block.
- **Without an own rule, a tier is blocked only if every group of theirs that has a rule blocks it.** Groups without a rule don't count, and a user in no group with a rule is not blocked from anything. So a user in a group that blocks `deep` and `balanced` and in another that blocks only `deep` is blocked only from `deep`.
- A new rule on one group can therefore also unblock a tier for people who are in another blocking group.

### Who can't use a tier

Combine `list` with each user's `group_ids`; don't read a group's rule as its members' rule.

1. Run `cx olly model-restrictions list -o json`.
2. Get every user with their groups: `cx iam users search --all -o json` has `user_id` and `group_ids`.
3. A user with an own rule follows only that rule. Anyone else is blocked only if they are in at least one listed group and all of the listed groups they are in block the tier.

### Change a rule

Changes apply at once. Confirm who it is for and the tiers with the user first, then run the command with `--yes`. `--read-only` blocks `set` and `delete`.

- **Giving a user their own rule** replaces what their groups block. Find their groups (`group_ids` in `cx iam users search --query <name-or-email> -o json`) in `list`. The user is blocked now only from the tiers that every one of those groups with a rule blocks. Keep those tiers in `--block`, unless the admin wants them unblocked. If none of their groups has a rule, nothing is blocked for them now, so there is nothing to keep. If you can't read the user's groups, say so, and go on only if the admin confirms.
- **Unblocking everything for a group:** delete its rule; `--allow-all` works only for a user. Members who are also in another group with a rule then follow that rule, which can keep a tier blocked or even block a new one, so check the other rules first and tell the admin.
- **Deleting a user's rule** makes the rules of their groups apply again. To let them use every model, use `set --allow-all` instead.
- **Blocking `balanced`** also blocks Olly's default model: chats then start on a rapid model.
- **Deleting with a wrong ID succeeds too**, so check the ID in `list` before and the result after.

### IDs

- `--user` takes the `user_id` (a UUID) from `cx iam users search --query <name-or-email> -o json`, not the `user_account_id`. If several people match, ask which one.
- `--group` takes the numeric `group_id` from `cx iam groups list -o json`.
- Only active users can get a rule. **404** on `set` means the user or group is not in this team, or the user is not active.

### Permissions

Every command needs `team-ai-settings:Manage`. If an API key that has it still gets a **403**, the region may not accept API keys for this yet: use a logged-in profile (`cx profiles add --oauth`).
