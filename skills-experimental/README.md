# Experimental skills

Nothing here is a stable contract. Each skill belongs to an experimental feature in `src/experimental.rs`, and `cx skills install` adds it only while that feature is on:

```bash
CX_EXPERIMENTAL=agent-context cx skills install --global
```

Or set `experimental = ["agent-context"]` in `~/.cx/config.toml`. The skills are marked internal, so a plain `npx skills add` does not show them.
