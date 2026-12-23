# Experimental skills

Nothing here is a stable contract. Each skill belongs to an experimental feature in `src/experimental.rs`, and `cx skills install` adds it only while that feature is on. Turn it on at the top of `~/.cx/config.toml`:

```toml
experimental = ["<feature>"]
```

Then run `cx skills install --global`. `CX_EXPERIMENTAL=<feature>` also works, but it has to stay set: the feature's commands do not run without it. The skills are marked internal, so a plain `npx skills add` does not show them.
