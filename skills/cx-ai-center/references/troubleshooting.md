# AI Center troubleshooting

Zero results and common gotchas. Fields are explained in data-model.md.

- **A flag never matches.** Every tag is a string and the casing varies (`guardrails.triggered` is written `True` / `False`): compare with `:string.toLowerCase() == 'true'` (data-model.md).
- **No rows for an app.** The name may be in `subsystemName` rather than `applicationName`; try the other field, or search the span fields for the name to find which field holds it and its exact value. Then widen the time window deliberately.
- **Rows from non-AI services, or numbers far too high.** The GenAI filter is missing. Add it to every query (data-model.md).
- **Interaction count does not match the app's own numbers.** The trace count counts traces; the app may count its own interaction, conversation or session ID. Find that ID and report both counts, labelled (data-model.md).
- **Empty `gen_ai.*.messages`.** The app may use the older indexed convention (`gen_ai.prompt.<n>.*`); check for `gen_ai.prompt.0.role`. If neither exists, the app is not capturing content (it is opt-in); say so.
- **Transcript full of system prompt or tool text.** You read the raw messages blob. Use the transcript extraction query for the app's convention (query-library.md).
- **Tool name is `unknown`.** Take the name from the response messages, or scope to `execute_tool` spans, which always carry `gen_ai.tool.name` (query-library.md).
- **No evaluation or guardrail tags.** Those policies are not enabled for the app. Still answer content questions by reading the messages.
- **Guarded status, configured policies, inventory, coverage or custom model pricing.** These are configuration, not span data; read them from the AI Center configuration, not with span queries.
- **Data that is not in the telemetry or the configuration** (for example scores computed outside the telemetry). It cannot be fetched; say so.
