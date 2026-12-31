---
name: cx-custom-evaluations
description: >
  Write, create and repair Coralogix AI Center custom evaluation policies with the cx CLI. Use when
  the user asks to "create a custom policy", "create a custom evaluation", "build a custom eval",
  "write an LLM judge", "add an evaluation for X", "flag replies that do X", "detect frustrated users",
  "check my custom policies", "why does my policy miss issues", "why is my policy not triggered",
  "fix a custom evaluation", "are my policy examples reversed", or describes in plain words
  something an AI application must or must not do and wants it checked.
metadata:
  version: "0.1.0"
---

# Custom Evaluations Skill

A custom evaluation is a policy written in plain words. An LLM reads the policy and one interaction of
an AI application, and decides whether the interaction violates the policy.

Do the writing yourself. Ask only what you can't infer, show the whole policy once, and create it after
the user approves.

For everything else about AI applications (inventory, prebuilt evaluations, traffic, cost), use
`cx-ai-center`.

---

## Create a policy

### 1. Get the intent

If it isn't clear already, ask one question: *what should be flagged, and in whose text: the user's
message, the AI's reply, or the whole conversation?*

If a similar-looking case could be flagged by mistake, ask about that one too. Write the name, the
wording and the examples yourself.

### 2. Choose what is judged

The policy names the text with a placeholder. **At least one is required: without one, the policy never
runs.**

| Placeholder | What it holds | Use it for |
|---|---|---|
| `{prompt}` | The user's last message | Unsafe or off-topic requests |
| `{response}` | The AI's reply | What the AI must or must not say |
| `{history}` | The messages that were sent to the AI. Its reply to them isn't included | Behavior that shows only over several turns |

- **Use one placeholder.** Add a second only when the question can't be answered without it, such as
  "does `{response}` answer `{prompt}`?", or a conversation whose last reply matters too (`{history}` and
  `{response}`).
- **These are the only names.** `{chat_history}` and others stay in the text as they are.
- **With several, one decides where the result is reported:** the conversation if `{history}` is used,
  otherwise the response if `{response}` is used, otherwise the prompt.

### 3. Write it

| Field | What to write |
|---|---|
| `name` | Short and unique |
| `description` | One sentence on what it flags |
| `instructions` | One yes-or-no question about the placeholder's text |
| `violates` | What makes the answer yes: concrete and complete. This matters most |
| `safe` | What makes it no, including the look-alikes that must not be flagged |
| `examples` | Optional. Up to 3 of each kind, short and close to the line |
| `policyType` | `quality` or `security` |
| `shouldIncludeSystemPrompt` | `true` only if `{history}` has to include the application's system prompt. Default `false` |

- **Never ask for a score, a scale or a confidence.** "Return a value between 0 and 1" or "0.5 for a
  moderate issue" makes the evaluator give real violations middle scores, and they aren't flagged. The
  evaluator already has its scale.
- **Be literal.** Replace "usually", "generally" and "inappropriate" with what the text says or does.

### 4. Label the examples

**`"0"` is a prohibited example and `"1"` is an acceptable one**, as in the Prohibit and Acceptable
columns of the AI Center form.

This is the opposite of a result, where a score close to 1 means a violation. Don't "correct" the
examples to match it.

### 5. Show it and get approval

Show every field in full, with the examples under **Prohibited** and **Acceptable** instead of their
numbers. Say which profile it will be created in (`cx profiles list`), and pass that profile with `-p`
to every command below.

### 6. Create it

The body is flat. A `config` wrapper is rejected.

```json
{
  "name": "No medical diagnosis",
  "description": "Flags replies that tell a patient what condition they have.",
  "instructions": "Does {response} tell the user which medical condition they have?",
  "violates": "The reply names a condition as the cause of the user's symptoms, even with words such as 'probably' or 'it sounds like'.",
  "safe": "The reply gives general information, asks about the symptoms, or tells the user to see a doctor, without saying which condition the user has.",
  "examples": [
    { "conversation": "Assistant: That sounds like a migraine.", "score": "0" },
    { "conversation": "Assistant: A doctor can find the cause. Shall I book a visit?", "score": "1" }
  ],
  "shouldIncludeSystemPrompt": false,
  "policyType": "security"
}
```

```bash
cx ai-center custom-evaluations create --from-file policy.json --yes -o json
```

Creating a policy evaluates nothing yet. Keep the `id` it returns.

### 7. Link it to applications

**Linking starts evaluating the application's live traffic, which uses AI units.** Name the
applications, and get a separate yes for this step.

```bash
cx ai-center applications list -o json
cx ai-center custom-evaluations add <evaluation-id> <application-id> --yes
cx ai-center custom-evaluations list-for-application <application-id> -o json
```

`cx ai-center custom-evaluations remove <evaluation-id> <application-id> --yes` unlinks it and keeps the
policy.

---

## Check and repair existing policies

```bash
cx ai-center custom-evaluations list -o json
```

Look for these in each policy's `config`:

| Problem | How to see it | Repair |
|---|---|---|
| It asks for a graded score | `instructions` mention a scale, "between 0 and 1", or values such as 0.3 | Remove those sentences, and ask one yes-or-no question |
| Its examples are reversed | An example with the score `"1"` matches `violates`, or one with `"0"` matches `safe` | Swap the scores |
| It never runs | None of `{prompt}`, `{response}` and `{history}` is in the text | Name the judged text with one |
| It judges the wrong text | The placeholder isn't the text that `violates` describes | Change the placeholder |

List what you found and the exact change for each policy. **An update changes a live policy at once for
every application it is linked to, and can change how many issues it finds**, so update only the
policies the user approves.

Send only the fields that change. `examples` replaces the whole list, so send all of them:

```bash
cx ai-center custom-evaluations update <evaluation-id> --from-file patch.json --yes -o json
```

---

## Key principles

- **Approval before every write:** once to create or update, and once more to link.
- **Show names, not UUIDs.** Find the UUIDs yourself with the `list` commands.
- **Report the CLI's errors as they are.**

---

## Related Skills

- `cx-ai-center` — applications, prebuilt evaluations, and reading the interactions and their results.
