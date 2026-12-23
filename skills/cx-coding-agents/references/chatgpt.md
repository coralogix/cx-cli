# ChatGPT (Enterprise and Business workspaces)

This file covers the org's ChatGPT workspace: credits, USD cost, tokens, models, messages and members, from OpenAI's Compliance export (integration types `CHATGPT` and `CHATGPT_COMPLIANCE`). It is not Codex (codex.md) and not the OpenAI API Platform (openai-api-platform.md), although the cost ledger below also holds Codex rows. Messages per person, apps, connectors, plugins, skills, library and devices come from the raw records and inventory metrics in openai-compliance.md, which names each stream's dataset (chat messages are in `default/ai.raw.openai.chatgpt.logs`, older ones in `default/ai.raw.openai.compliance_logs`).

## Is it connected

The integrations check does not return ChatGPT. Check the data instead: `count(count_over_time(openai_compliance_costs_credits[30d]))` (cost ledger) and `count(count_over_time(openai_compliance_events_total[30d]))` (events). Empty means not connected or not exported: say the data is missing, never report zero.

## Data sources

| Metric | Labels | Holds |
|---|---|---|
| `openai_compliance_costs_credits` | `date`, `hour`, `product`, `model`, `sku`, `surface`, `client`, `reasoning`, `organization`, `user_id` | Credits per UTC hour (the ledger) |
| `openai_compliance_costs_usd` | as above | USD per UTC hour, OpenAI's own amount, not credits × a rate |
| `openai_compliance_costs_tokens` | `date`, `hour`, `product`, `model`, `service_tier`, `token_type` | Tokens per UTC hour |
| `openai_compliance_events_total` | `event_type` (`CONVERSATION_MESSAGE`, `AUDIT_LOG`, `AUTH_LOG`, `APP_LOG`, `APP_AUTH_LOG`, `CODEX_LOG`, `CUSTOM_AGENTS_LOG`), `workspace_id`, `client_id`, `date` | Compliance event counts |
| `openai_compliance_user_state` | `workspace_id`, `user_id`, `role`, `status` (`active`/`inactive`), `is_scim_managed`, `date` | Seat roster; a series' presence is the membership, its value is ignored |
| `openai_compliance_user_identity` | `user_id`, email | Names a `user_id` |

`product` values: `ChatGPT` (fold a lowercase `chatgpt` into it), `Work`, other products, and `codex` (Codex, never part of a ChatGPT figure). `token_type` = `{text,image,audio}_{input,cached_input,output}_tokens`.

## How to read the ledger (credits, USD, tokens)

Rows are restated after the day ends (until about the next day's noon, backfills up to two days), so pick rows by their `date` and `hour` labels, not by sample time.

**By model, in any unit: always this union, never one metric alone.** A model with spend but no tokens, or tokens but no spend, keeps its row at 0. Send all three lines as one query: the first line alone (its `> 0`) drops every spend-only model. Put the asked unit's metric in the first line and keep `0 *` on the other two; for products per model add `product` to the `by` of all three lines:

```promql
(sum by (model) (last_over_time(openai_compliance_costs_tokens{product!="codex",<D>}[<L>h])) > 0)
or 0 * (sum by (model) (last_over_time(openai_compliance_costs_credits{product!="codex",<D>}[<L>h])) > 0)
or 0 * (sum by (model) (last_over_time(openai_compliance_costs_usd{product!="codex",<D>}[<L>h])) > 0)
```

Every other read (totals, by `date`, `client`, `surface`, `product`):

```promql
sum by (date, <labels>) (last_over_time(<metric>{product!="codex"}[<L>h]))
```

Run either as an instant query at the earlier of now and the window end + 3 days, with `<L>` = hours from the window start to that time, + 1. `<D>` pins the window's `date` values; keep the rows whose UTC hour (`date` + `hour`) is inside the window (filter `hour` too when the window is not whole UTC days); days are UTC. Always `sum`: series are split per user and SKU, so a `max by` without every label collapses them.

## Definitions

- **Product scope**: every ChatGPT figure covers every product except Codex (`product!="codex"`, `Work` and other products included): credits, USD, and tokens per model, per person, per service tier and model shares. Only the workspace-wide input and output token totals and their daily series are narrower, `product="ChatGPT"` (the chat product); give the all-products figure beside them when they differ. An empty `product="ChatGPT"` read is a scope miss, never "no usage".
- **Credits** and **USD**: the window sum of the in-window rows. Per UTC day: sum by `date`, then drop a day and product whose total is 0 or less. Breakdowns by `client`, `surface`, `reasoning` or `product` use the same read (by `model`: the union above); a breakdown's share = row ÷ the sum of its rows.
- **Input tokens** = every `token_type` ending in `_input_tokens`, cached input included (`_cached_input_tokens` is its own type, add it). **Output tokens** = types ending in `_output_tokens`.
- **Models**: one row per model with tokens, credits or USD in the current window, whatever unit the question asks for: the by-model union above (a spend-only model keeps its row with 0 tokens, a token-only model keeps its row with 0 credits). A model's products are every product carrying its tokens or spend. A trend or comparison never adds rows from the previous window: a model seen only there has none. Sort by tokens, then credits. Share = model tokens ÷ all models' tokens. Trend against the previous equal window = (current - previous) ÷ previous over the model's tokens: none when the model had no tokens before (say so), flat under 0.5%. Users of a model = distinct `user_id` with credits above 0 on it.
- **Partial day**: the newest `date` is partial while it has fewer than 24 distinct `hour` values. Totals and breakdowns include it; a per-day series or a trend leaves it out (and the previous window's last day too).
- **Messages**: `openai_compliance_events_total{event_type="CONVERSATION_MESSAGE"}` is a counter: read counter totals over the window (openai-compliance.md), `by (date)` per day with dates outside the window dropped, `by (client_id)` for the client split. It follows a `workspace_id` filter and has no user label.
- **Members** (seats): each workspace's newest `date` of `openai_compliance_user_state` (lookback at least 2 days), then one row per `user_id` with its `role` and `status`. `status="active"` is a seat state, not usage. **Active users** = distinct `user_id` with non-Codex credits above 0 in the window (the ledger). People who chatted (openai-compliance.md) is a different, usually smaller count: give it only when asked who sent messages. Emails come from `openai_compliance_user_identity`: every answer that lists people shows them by email, never by raw `user_id`.

## Caveats

- Per-person credits, USD and tokens: the ledger metrics by `user_id`. Only when they lack that label, the raw `costs` stream (openai-compliance.md).
- Credits are OpenAI's usage unit and USD is a separate ledger amount; report both when both exist and never convert one into the other.
