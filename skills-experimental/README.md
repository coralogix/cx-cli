# Experimental skills

These skills belong to experimental features and may change or be removed. To install a feature's skills, turn the feature on at the top of `~/.cx/config.toml`:

```toml
experimental = ["<feature>"]
```

Then run `cx skills install --global`.

`CX_EXPERIMENTAL=<feature>` also turns a feature on, but only while it is set. The feature's commands need it too, not only the install.

Turning a feature off does not remove its installed skills. The skills are marked internal, so `npx skills add` does not list them by default.
