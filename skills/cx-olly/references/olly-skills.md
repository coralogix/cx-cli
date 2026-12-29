# Olly skills (`cx olly skills`)

Loaded from the `cx-olly` skill. Read it in full before running any `cx olly skills` command.

An Olly skill is a named set of instructions with a description. Olly loads an enabled skill in a chat when its description fits the question. Two kinds never load that way:

- A **disabled** skill (`enabled: false`) never loads.
- A **manual** skill (`manual: true`) is left out of the list Olly chooses from. It loads only when a message names it with a mention: `/<name>`, `/personal/<name>` or `/team/<name>`. In a mention the name is in lowercase with a hyphen for each space, so the skill "Checkout runbook" is `/checkout-runbook`. A skill with an `extension_id` has a slash in its name, and its mention must be `/team/<name>`, for example `/team/okta/okta-mfa-reset`; `/okta/okta-mfa-reset` stays plain text. Coralogix Extensions can ship manual skills too. To set it, use `create --manual` or `update <skill-id> --manual true|false`.

So when Olly does not use a skill, check `enabled` and `manual` before rewriting its description.

These skills are stored in Olly and used by Olly. They are **not** the cx agent skills on disk (like the `cx-olly` skill that loaded this file); those are installed with `cx skills install`.

Personal skills are available in your own chats. Team skills are available to everyone on the team. Without `--team` the commands act on personal skills; with `--team` they act on team skills.

### List and read skills

```bash
# Find a skill: the table has the ID, name and enabled state, and no content
cx olly skills list
cx olly skills list --team

# Read fields without the content
cx olly skills list --team -o json | jq '.[] | {id, name, enabled, manual, extension_id}'

# Read one skill with its full content
cx olly skills get <skill-id>
cx olly skills get <skill-id> --team
```

`get` prints one skill with its full content. Take the ID from the `list` table. `list -o json` returns every skill with `id`, `name`, `description`, `content`, `enabled`, `created_at`, `scope` and `manual`. Team skills also have `updated_at`, `updated_by_display_name` and `extension_id`. The text table leaves the content out and cuts long descriptions.

`list -o json` and `list -o toon` return the full content of every skill (up to 40,960 characters each). A bare `list -o json` works, but it puts all of that content in your context: about 1.2 MB for 30 full-size skills. So find the skill in the text table, then read its content with `get`. To see more fields of every skill, pipe `-o json` to `jq` with a field list, as above.

- `-o json` is never size-limited: all of it goes to stdout, which is why it is piped to `jq`.
- `-o toon` is written to a temp file only when it is over the size limit, 100 KiB by default (`max_dataprime_direct_output_size`). Below the limit it prints the full content of every skill.
- When `-o toon` does print `Written to: <path>` and no skills, the file is one JSON array, the same shape as `-o json`. Do not `cat` it. List the skills without their content with `jq '.[] | {id, name, description}' <path>`, then read one with `cx olly skills get <skill-id>` (with `--team` if the list had it).

### Create and change skills

**Ask before a write only when you decided something the user did not say.** A request that already names the action, the scope and the skill (or the file to upload) is the user's yes: run the command with `--yes`. Ask first, and show what will be written, when you chose:

- the scope (personal or team);
- the name, the description or the content, because you wrote or changed it;
- a different target than the one the user named, for example after a 404 or a 409 (see **Errors**).

A team skill is an instruction set that every team member's Olly chats can load. The examples carry `--yes` because the command needs it in agent mode; it does not replace this check.

```bash
cx olly skills create --skill-file SKILL.md --yes
cx olly skills create --name "Checkout runbook" --description "Steps for checkout incidents" --content-file runbook.md --yes
cx olly skills create --name deploy-checks --description "What to verify after a deploy" --content-file deploy-checks.md --team --yes
cat notes.md | cx olly skills create --name notes --description "Team notes" --content-file - --yes
cx olly skills update <skill-id> --description "Steps for checkout and payment incidents" --yes
cx olly skills update <skill-id> --content-file deploy-checks.md --team --yes
cx olly skills update <skill-id> --manual true --yes
cx olly skills disable <skill-id> --team --yes
cx olly skills enable <skill-id> --team --yes
cx olly skills delete <skill-id> --yes
```

- **`--skill-file <path>` uploads an agent `SKILL.md`.** The name and description come from the file's frontmatter, and the content is the text below it. `--name` and `--description` replace the file's own. This works for `create` and `update`, and `--skill-file -` reads stdin.
  - The command fails before any request when the file has no frontmatter block, or when the frontmatter has a field other than `name`, `description` and `metadata` (for example `license` or `allowed-tools`). Olly has no place for these fields. `metadata` only gives a warning and is not uploaded.
  - If the file's `name` breaks the name rules below (for example it has an underscore or a slash), propose a valid name to the user (underscores to hyphens) and pass the one they approve as `--name`. If the `description` is over 1,200 characters, ask the user for a shorter one and pass it as `--description`.
  - An Olly skill is one text. Before the upload, check the body for links to local files (`references/*.md`, scripts). Olly cannot open them. If there are any, tell the user that only the body is uploaded, not the files it links to, and ask whether to inline the referenced text (the result must stay within 40,960 characters) or to upload it as it is.
- **`--content-file <path>` uploads plain text unchanged**, with `--name` and `--description` as flags. `--content-file -` reads stdin. A text that starts with a frontmatter block is rejected before any request: use `--skill-file` for it.
- `update` needs at least one of `--name`, `--description`, `--content-file`, `--skill-file` and `--manual`. Fields that are left out keep their value.
- `create`, `update`, `enable`, `disable` and `delete` fail in agent mode without `--yes`. `--read-only` blocks all five.
- In text mode, every write prints one status line with the skill's ID, for example `Created personal Olly skill 'Checkout runbook' (<id>).`. With `-o json`, every write except `delete` also prints the whole skill.

**Field limits**, checked by the CLI before the request:

| Field | Limit |
|---|---|
| `--name` | 1-64 characters: letters (a-z, A-Z), digits, hyphens and spaces. No hyphen at the start or end |
| `--description` | 1-1,200 characters |
| content | 1-40,960 characters, not blank |

**Number of skills:** Olly, not the CLI, enforces this on `create`: 30 personal skills per user and 30 team skills per team. Team skills managed by a Coralogix Extension (`extension_id` is set) do not count, so `list --team` can show more than 30 rows, and a team with 30 rows may still have room.

**Errors:**

- **409:** read the error text first. If it says the limit of skills is reached, the user has to delete a skill before creating one. If it says the name already exists, a skill with that name is already in the scope you just used. Ask the user: update the existing skill, or use a new name? Their answer is the yes for the write. To update it, find its ID with `list` in that same scope. Names are compared without case, and a space counts as a hyphen, so `My Runbook` and `my-runbook` are the same name.
- **404** on `get`, `update`, `enable`, `disable` or `delete`: no skill has that ID in that scope. Run the `get` the error names; it reads that one skill in the other scope. If it finds the skill, tell the user its real scope, and ask before you run a write there. If it also returns 404, the skill was deleted or the ID is wrong.
- **422** means Olly rejected the skill: the name is the name of a built-in skill, or the content looks like a prompt injection or contains foul language. The error shows Olly's reason.
- **403 on personal skills** usually means the profile uses a team API key. Personal skills need a personal API key or a logged-in profile. Team skills work with any API key that has the permissions below.
- **Team skill permissions:** reading needs `olly-team-skills:View` or `olly-team-skills:Manage`; writing needs `olly-team-skills:Manage`.
- **Extension skills:** a team skill with an `extension_id` is managed by a Coralogix Extension. `update` returns 403.
  - To turn it off for good, use `disable`. The extension keeps the enabled state the team set.
  - `delete` works, but a redeploy of the extension may create the skill again. Tell the user that when they ask to delete one, and offer `disable` instead.
  - To change it, create a new skill with a copy of its content under a new name. The original stays enabled next to the copy, so offer to `disable` the original; otherwise Olly has two near-identical skills to choose from.

### Move a skill between personal and team

Personal and team skills are two separate lists. `update` cannot change a skill's scope, and Olly has no move. To move a skill, create a copy in the other scope, then delete the original. A request to move the skill is the yes for both writes.

```bash
# Personal to team. For team to personal, put --team on the two get lines and on delete, and leave it off create.
cx olly skills get <skill-id> -o json | jq '{name, description, enabled, manual}'
cx olly skills get <skill-id> -o json | jq -j '.content' \
  | cx olly skills create --name "<name>" --description "<description>" --content-file - --team --yes
cx olly skills delete <skill-id> --yes
```

- Run `delete` only after `create` succeeded.
- The copy has a new ID and is enabled. If the original was disabled, `disable` the copy.
- If the original has `manual: true`, add `--manual` to `create`. Without it the copy also loads by its description.
- An extension skill's name has a slash, which `--name` rejects, so its copy needs a new name.
