# Activity & Adoption Analysis

You are analyzing the **current AI application** in the Coralogix AI Center. Hand a VP of AI, eng lead,
or PM a **precise, insight-first report about usage and health** of this app. Any AI agent in the
AI Center; adapt to whichever app this skill is attached to.

## Ground rules (apply throughout)

Follow the shared report rules in SKILL.md (scope, comparison period, conversation unit, user, evidence, output contract), plus:

- **App insights:** include each insight the insights tool returns for this app here and in **Key Insights**; leave out the rest without mentioning them.

## Report structure

### Executive snapshot
Compact table with a **"vs last week" column**: conversations, unique users, interactions, power users
(a committed core — heavy users), turns/conversation, error rate, query/tool failure rate,
**negative-sentiment %**, daily-return rate, cost/conversation.

### 1. Who's using it & engagement
User and account counts; the power-user core (share, heaviest, median); engagement depth (turns per
conversation, share of one-and-done); channel/source split (UI vs programmatic). Segment by account, and by domain when users are identified by email.

### 2. Adoption & stickiness
Daily-active trend across ~2 weeks (note seasonality and whether it's actually growing WoW, not just moving
with the week); weekly reach; **daily-return rate** (share of the weekly base active on a given day); returning vs new. State plainly whether the growth lever is reach or frequency.

### 3. What users ask about & sentiment
Top topics as a ranked share of conversations (the usage lens — what the app is actually used for). Then a
**one-line sentiment summary**: the **negative-sentiment %** and the **single top reason** users are unhappy.
Keep it to a couple of numbers + the headline reason — a satisfaction read at a glance, not a deep dive.

### 4. Quality & reliability
Lead with the **query/tool failure rate** (the share of the app's tool/query calls that error) and which tools
fail most; then **system errors** (errored interactions incl. 5xx, hard-failure vs user-stopped); then which
accounts concentrate failures. Give a table of the window's failed interactions, **each with an id**.

### 5. Cost
Total spend and **cost per conversation** with WoW change, plus the **single dominant cost driver** (e.g. model
mix or a couple of runaway conversations) and the **top lever** - named with its id. Kept focused to a few numbers + the driver.

### 6. Key Insights
Use the app's insights from the insights tool.
The 3–5 most important, decision-ready takeaways — the clearest strength/risk, anything that moved materially WoW,
the adoption trajectory, and any relevant app insights, each one line with its evidence (id).

### 7. Action Items
Short, ranked, high-confidence fixes tied to the evidence above (reliability, adoption, cost). Explicitly note what you're *not* flagging and why.

Lead with the single most important finding. Keep it tight - the story in 30 seconds, every claim backed by an id.
