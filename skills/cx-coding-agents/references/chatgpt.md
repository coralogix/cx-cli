# ChatGPT (Enterprise and Business workspaces)

This file covers the org's ChatGPT workspace: credits, USD cost, tokens, models, messages and members, from OpenAI's Compliance export (integration types `CHATGPT` and `CHATGPT_COMPLIANCE`). It is not Codex (codex.md) and not the OpenAI API Platform (openai-api-platform.md), although the cost ledger below also holds Codex rows.

## Is it connected

`list_code_agents_integrations` does not return ChatGPT. Check the data instead: `count(count_over_time(openai_compliance_costs_credits[30d]))` (cost ledger) and `count(count_over_time(openai_compliance_events_total[30d]))` (events). Empty means not connected or not exported: say the data is missing, never report zero.

## Data sources

| Metric | Labels | Holds |
|---|---|---|
| `openai_compliance_costs_credits` | `date`, `hour`, `product`, `model`, `sku`, `surface`, `client`, `reasoning`, `organization`; some series also carry `user_id` | Credits per UTC hour (the ledger) |
| `openai_compliance_costs_usd` | as above | USD per UTC hour, OpenAI's own amount, not credits × a rate |
| `openai_compliance_costs_tokens` | `date`, `hour`, `product`, `model`, `service_tier`, `token_type` | Tokens per UTC hour |
| `openai_compliance_events_total` | `event_type` (`CONVERSATION_MESSAGE`, `AUDIT_LOG`, `AUTH_LOG`, `APP_LOG`, `APP_AUTH_LOG`, `CODEX_LOG`, `CUSTOM_AGENTS_LOG`), `workspace_id`, `client_id`, `date` | Compliance event counts |
| `openai_compliance_user_state` | `workspace_id`, `user_id`, `role`, `status` (`active`/`inactive`), `is_scim_managed`, `date` | Seat roster; a series' presence is the membership, its value is ignored |
| `openai_compliance_user_identity` | `user_id`, email | Names a `user_id` |

`product` values: `ChatGPT` (fold a lowercase `chatgpt` into it), `Work`, other products, and `codex` (Codex, never part of a ChatGPT figure). `token_type` = `{text,image,audio}_{input,cached_input,output}_tokens`.

## How to read the ledger (credits, USD, tokens)

Rows are restated after the day ends (until about the next day's noon, backfills up to two days), so pick rows by their `date` and `hour` labels, not by sample time:

```promql
sum by (date, <labels>) (last_over_time(<metric>{product!="codex"}[<L>h]))
```

Run it as an instant query at the earlier of now and the window end + 3 days, with `<L>` = hours from the window start to that time, + 1. Keep the rows whose UTC hour (`date` + `hour`) is inside the window; days are UTC. Always `sum`: series are split per user and SKU, so a `max by` without every label collapses them.

## Definitions

- **Product scope**: a ChatGPT credits, USD, model or service-tier figure covers every product except Codex (`product!="codex"`, `Work` included). A ChatGPT input or output token total, its trend and tokens per day cover `product="ChatGPT"` only (the chat product). Name the other scope in one line when they differ.
- **Credits** and **USD**: the window sum of the in-window rows. Per UTC day: sum by `date`, then drop a day and product whose total is 0 or less. Breakdowns by `client`, `surface`, `reasoning`, `product` or `model` use the same read; a breakdown's share = row ÷ the sum of its rows.
- **Input tokens** = every `token_type` ending in `_input_tokens`, cached input included (`_cached_input_tokens` is its own type, add it). **Output tokens** = types ending in `_output_tokens`.
- **Models**: one row per model with tokens, credits or USD in the window (a credit-only model such as voice keeps its row). Trend against the previous equal window = (current - previous) ÷ previous over the model's tokens; none when the model had no tokens before (say so); a model with no usage in the window has no row.
- **Partial day**: the newest `date` is partial while it has fewer than 24 distinct `hour` values. Totals and breakdowns include it; a per-day series or a trend leaves it out (and the previous window's last day too).
- **Messages**: `openai_compliance_events_total{event_type="CONVERSATION_MESSAGE"}` summed over the window's `date` values (`by (client_id)` for the client split); it follows a `workspace_id` filter and has no user label.
- **Members** (seats): each workspace's newest `date` of `openai_compliance_user_state` (lookback at least 2 days), then one row per `user_id` with its `role` and `status`. `status="active"` is a seat state, not usage. Active users (people who chatted) need the raw compliance log, which may not be exported; say so when it is missing. Emails come from `openai_compliance_user_identity`.

## Caveats

- The ledger is org-wide: the page has no per-user cost. Per-user credits need the raw compliance log.
- Credits are OpenAI's usage unit and USD is a separate ledger amount; report both when both exist and never convert one into the other.
