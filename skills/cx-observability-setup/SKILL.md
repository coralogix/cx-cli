---
name: cx-observability-setup
description: >
  Use this skill when the user asks to "set up monitoring", "configure observability",
  "onboard new service", "create saved view", "set up notifications",
  "configure webhook", "set up Slack integration", "outgoing webhook",
  "automation action", "webhook for alerts", "create view", "saved view",
  "view folder", "organize dashboards", "install integration",
  "configure extension", "contextual data", "connect external service",
  "create notification connector", "set up email alerts", "configure PagerDuty",
  "notification routing", "deploy extension", "test webhook",
  "notification preset", "test notification", "webhook actions",
  "manage Fleet configuration groups", "manage configuration overlays",
  "configure Fleet collectors", "update a collector configuration group",
  or wants to set up, configure, or manage the observability stack for a service or team.
metadata:
  version: "0.1.0"
---

# Observability Setup Skill

Use this skill when setting up or configuring the observability stack - saved views, webhook integrations, notification channels, and external integrations. This is the "day 1 setup" skill for onboarding a new service or reconfiguring notification pipelines.

---

## CLI Commands

### Views

| Command | Purpose |
|---|---|
| `cx views list` | List all saved views |
| `cx views get <id>` | Get a view definition |
| `cx views create --from-file` | Create a saved view |
| `cx views update <id> --from-file` | Update a saved view |
| `cx views delete <id>` | Delete a saved view |
| `cx views folders list` | List view folders |
| `cx views folders get <id>` | Get a folder |
| `cx views folders create --from-file` | Create a folder |
| `cx views folders update <id> --from-file` | Update a folder |
| `cx views folders delete <id>` | Delete a folder |

### Webhooks

| Command | Purpose |
|---|---|
| `cx webhooks list` | List all outgoing webhooks |
| `cx webhooks get <id>` | Get webhook details |
| `cx webhooks create --from-file` | Create a webhook |
| `cx webhooks update <id> --from-file` | Update a webhook |
| `cx webhooks delete <id>` | Delete a webhook |
| `cx webhooks test <id>` | Test a webhook |
| `cx webhooks types` | List available webhook types |
| `cx webhooks actions list` | List automation actions |
| `cx webhooks actions get <id>` | Get action details |
| `cx webhooks actions create --from-file` | Create an action |
| `cx webhooks actions update --from-file` | Update an action |
| `cx webhooks actions delete <id>` | Delete an action |
| `cx webhooks actions batch --from-file` | Batch execute actions |
| `cx webhooks actions reorder --from-file` | Reorder actions |

### Notifications

| Command | Purpose |
|---|---|
| `cx notifications connectors list` | List notification connectors |
| `cx notifications connectors recipients` | List email, Slack and Microsoft Teams connectors with who they notify |
| `cx notifications connectors get <id>` | Get connector details |
| `cx notifications connectors create --from-file` | Create a connector |
| `cx notifications connectors update --from-file` | Update a connector |
| `cx notifications connectors delete <id>` | Delete a connector |
| `cx notifications connectors types` | List connector types |
| `cx notifications connectors entity-types` | List entity types |
| `cx notifications connectors entity-subtypes --type <type>` | List entity subtypes |
| `cx notifications routers list` | List notification routers |
| `cx notifications routers get <id>` | Get router details |
| `cx notifications routers create --from-file` | Create a router |
| `cx notifications routers update --from-file` | Update a router |
| `cx notifications routers delete <id>` | Delete a router |
| `cx notifications routers validate-matcher --from-file` | Test entity label matcher |
| `cx notifications presets list` | List notification presets |
| `cx notifications presets get <id>` | Get preset details |
| `cx notifications presets create --from-file` | Create a custom preset |
| `cx notifications presets update --from-file` | Update a custom preset |
| `cx notifications presets delete <id>` | Delete a custom preset |
| `cx notifications presets set-default <id>` | Set default preset |
| `cx notifications test connector --from-file` | Test connector config |
| `cx notifications test destination --from-file` | Test destination |
| `cx notifications test preset --from-file` | Test preset config |
| `cx notifications test routing-condition --from-file` | Test routing condition |
| `cx notifications test template-render --from-file` | Test template rendering |

### Integrations

| Command | Purpose |
|---|---|
| `cx integrations list` | List all integrations |
| `cx integrations get <id>` | Get integration details |
| `cx integrations create --from-file` | Create an integration |
| `cx integrations update <id> --from-file` | Update an integration |
| `cx integrations delete <id>` | Delete an integration |
| `cx integrations test --from-file` | Test integration config |
| `cx integrations template --integration-id <deployed-id>` | Get the template of a deployed (managed) integration |
| `cx integrations definition <id>` | Get integration definition |
| `cx integrations deployed <id>` | Get deployed integration |
| `cx integrations extensions list` | List available extensions |
| `cx integrations extensions get <id>` | Get extension details |
| `cx integrations extensions deployed` | List deployed extensions |
| `cx integrations extensions deploy --from-file` | Deploy an extension |
| `cx integrations extensions update --from-file` | Update deployed extension |
| `cx integrations extensions undeploy --from-file` | Undeploy an extension |
| `cx integrations contextual-data list` | List contextual data integrations |
| `cx integrations contextual-data get <id>` | Get contextual data details |
| `cx integrations contextual-data create --from-file` | Create contextual data integration |
| `cx integrations contextual-data update <id> --from-file` | Update contextual data integration |
| `cx integrations contextual-data delete <id>` | Delete contextual data integration |
| `cx integrations contextual-data definition <id>` | Get contextual data definition |
| `cx integrations contextual-data test <id>` | Test contextual data integration |

### Fleet Manager Configuration

Use these commands to manage collector configurations and overlays in Fleet Manager.

| Command | Purpose |
|---|---|
| `cx configuration-groups list` | List configuration groups; use `--include-archived`, `--page-size`, and `--page-token` as needed |
| `cx configuration-groups get <id>` | Get the latest group family, its remote configurations, agent status counts, and upgrade progress |
| `cx configuration-groups create --from-file <file>` | Create a group with a raw Collector configuration or preset family, optionally with an upgrade or an agent selector override |
| `cx configuration-groups update <id> --update-mask <fields> --from-file <file>` | Update only the listed group fields |
| `cx configuration-groups archive <id>` | Archive a group |
| `cx configuration-overlays list` | List configuration overlays, including optional archived and page filters |
| `cx configuration-overlays get <id>` | Get an overlay's configuration, targets, and schedules |
| `cx configuration-overlays create --from-file <file>` | Create a custom configuration overlay |
| `cx configuration-overlays update <id> --update-mask <fields> --from-file <file>` | Update only the listed overlay fields |
| `cx configuration-overlays archive <id>` | Archive an overlay |

**Update masks are required.** The API applies only fields named by `--update-mask`. A field named in the mask but omitted from the JSON body may be cleared or reset to its default, so include every intended value in the body. For example, `--update-mask description` should be paired with a body like `{"description":"Updated description"}`.

**Create a group with exactly one of `family.preset` or `family.raw`.** The group cannot switch between them later. With a preset, Coralogix generates the Collector configurations from a template. `observabilityFeatures` is a JSON object encoded as a string, and `CHART_NAME_OTEL_INTEGRATION` (Kubernetes) needs `ClusterName` in `metadata`. `agentSelectorOverride` and `upgrade` are optional; both are explained below.

```json
{
  "name": "production-kubernetes",
  "family": {
    "active": false,
    "preset": {
      "chartName": "CHART_NAME_OTEL_INTEGRATION",
      "chartVersion": "0.0.289",
      "observabilityFeatures": "{\"logs\":{\"enabled\":true}}",
      "metadata": { "ClusterName": "production-eu2", "KubernetesRunningOn": "openshift" },
      "agentSelectorOverride": { "cx.cluster.name": "production-eu2" }
    }
  }
}
```

With `raw`, you write each Collector configuration and its `agentSelector.attributes`. When `collectorVersion` is set and there is no `upgrade`, every selector needs `service.version` with that same version.

```json
{
  "name": "production-hosts",
  "family": {
    "active": false,
    "raw": {
      "collectorVersion": "0.161.0",
      "remoteConfigurations": [
        {
          "name": "agent",
          "rawConfiguration": "receivers:\n  otlp:\n    protocols:\n      grpc: {}\nexporters:\n  debug: {}\nservice:\n  pipelines:\n    traces:\n      receivers: [otlp]\n      exporters: [debug]\n",
          "agentSelector": { "attributes": { "cx.agent.type": "agent" } }
        }
      ]
    },
    "upgrade": { "batched": { "stepPercent": 25 } }
  }
}
```

```bash
cx configuration-groups create --from-file group.json
```

To start from an existing group, read it with `cx configuration-groups get <id> -o json` and keep only the settings. Drop IDs, `version`, hashes, timestamps, `agentStatusCounts`, `rollout`, and a preset's `collectorVersion` and `remoteConfigurations`: the API sets those.

**Check whether agents applied a configuration.** `family.agentStatusCounts` counts agents by the last apply status they reported: `applied`, `applying`, `failed`, and `unmanaged` (they match but do not accept remote configuration). Values are strings, and only agents that reported in the last 6 minutes count. `get` and `list` return it while the family is active; when it is absent, the latest family is inactive, but an older family can still be active, so do not report it as zero agents.

```bash
cx configuration-groups list -o json | jq '.groups[] | {name, counts: .family.agentStatusCounts}'
```

**Upgrade collectors with `family.upgrade`.** Set `{"simple": {}}` to offer the family's Collector version to all matching agents at once, or `{"batched": {"stepPercent": 25}}` to go in batches; a failed agent blocks the next batch. A raw family also needs `raw.collectorVersion`. Track progress with `family.rollout` from `get` (not `list`), because `agentStatusCounts` leaves out agents that wait for a batch. Mask `family.upgrade` with no `upgrade` in the body to turn upgrades off. A raw family with a `collectorVersion` then needs that same `service.version` in every agent selector, or the update is rejected.

```bash
echo '{"family":{"upgrade":{"batched":{"stepPercent":25}}}}' | cx configuration-groups update <id> --update-mask family.upgrade
```

**Choose a preset's agents with `family.preset.agentSelectorOverride`.** It is a flat map of agent attributes that replaces the generated selector on every remote configuration of the preset; an agent must match all of them. A `service.version` set there stays fixed, so agents can stop matching after a `chartVersion` change or an upgrade. `CHART_NAME_OTEL_INTEGRATION` keeps its own `cx.agent.type` on each remote configuration and rejects one in the override. An empty map restores the generated selector.

```bash
echo '{"family":{"preset":{"agentSelectorOverride":{"cx.cluster.name":"production-eu2"}}}}' | cx configuration-groups update <id> --update-mask family.preset.agentSelectorOverride
```

`--update-mask family.preset` replaces the whole preset and clears an `agentSelectorOverride` that the body omits. To change one preset field, mask only that field, such as `family.preset.chartVersion`.

**Keep changes inactive unless activation is requested.** New groups and overlays default to inactive. Activating a group family can deliver its Collector configuration to matching agents. Activating an overlay requires at least one target and can change the configuration delivered to those agents. Use a non-production profile for lifecycle testing.

List responses are paginated. The JSON/TOON response includes a `next_page_tokens` map keyed by profile. Continue each profile separately with its token, keeping the same `--include-archived` and `--page-size` options. Do not reuse one profile's token for another profile.

Create, update, and archive are writes that require explicit approval from the user for the specific resource and operation. Do not pass `--yes` based on your own assessment that a change is safe; wait for the user's approval, then pass `--yes` to proceed non-interactively. Archive removes a resource from default lists; retrieve archived resources with `--include-archived`. An active overlay must be deactivated before it can be archived.

All commands support `-o json` for structured output and `-p <profile>` for profile selection.

---

## New Service Setup Workflow

When onboarding a new service, follow this checklist:

### 1. Create Saved Views

Set up views for the service's key log queries:

```bash
cx views folders create --from-file folder.json
cx views create --from-file view.json
```

### 2. Set Up Notification Connectors

Configure channels (Slack, PagerDuty, email):

```bash
cx notifications connectors types -o json
cx notifications connectors create --from-file slack-connector.json
```

### 3. Configure Notification Routing

Route alerts to the right channels. A router picks up alerts by routing labels: the router's `routingLabels` use bare keys (`{"team": "payments"}`), and the alert carries the same values in `entityLabels` with a `routing.` prefix (`"routing.team": "payments"`). This works in both notification modes. Each rule's `entityType` says which mode it serves: `CASES` for Cases-mode alerts (the default for alerts made with the `cx-alerts` skill), `ALERTS` for alerts that set `notificationGroup.router`. Add `CASES` rules unless the user explicitly wants alert-based notifications. The `routingLabels` already choose which alerts reach the router, so a rule's `condition` is usually `"true"`; use a condition only to filter further, for example by priority.

```json
{
  "router": {
    "name": "payments",
    "routingLabels": { "team": "payments" },
    "rules": [{
      "name": "payments-cases",
      "condition": "true",
      "entityType": "CASES",
      "targets": [{ "connectorId": "<connector-id>", "presetId": "<preset-id>" }]
    }],
    "fallbackTargets": []
  }
}
```

```bash
cx notifications routers create --from-file router.json
```

### 4. Set Up Webhooks

Configure outgoing webhooks for external integrations:

```bash
cx webhooks types -o json
cx webhooks create --from-file webhook.json
cx webhooks test <webhook-id>
```

### 5. Install Integrations

Deploy relevant integrations and extensions:

```bash
cx integrations list -o json
cx integrations create --from-file integration.json
cx integrations extensions deploy --from-file extension.json
```

### 6. Create Dashboard

Use the `cx-dashboards` skill for the full dashboard creation workflow.

### 7. Create SLOs

Use the `cx-slos` skill for SLO creation and monitoring.

---

## Notification Setup Workflow

Detailed notification channel configuration:

### 1. List Available Connector Types

```bash
cx notifications connectors types -o json
```

### 2. Create a Connector

```bash
cx notifications connectors create --from-file connector.json
```

### 3. Create a Router

```bash
cx notifications routers create --from-file router.json
```

### 4. Assign or Create a Preset

```bash
cx notifications presets list -o json
cx notifications presets create --from-file preset.json
cx notifications presets set-default <preset-id>
```

### 5. Test End-to-End

```bash
cx notifications test connector --from-file test-connector.json
cx notifications test destination --from-file test-destination.json
cx notifications test routing-condition --from-file test-condition.json
```

---

## Webhook Setup

### 1. List Webhook Types

```bash
cx webhooks types -o json
```

### 2. Create Webhook

Template from an existing webhook if possible:

```bash
cx webhooks get <existing-id> -o json > webhook-template.json
cx webhooks create --from-file webhook.json
```

### 3. Test Webhook

```bash
cx webhooks test <webhook-id>
```

### 4. Create Automation Actions (Optional)

```bash
cx webhooks actions create --from-file action.json
cx webhooks actions reorder --from-file order.json
```

---

## Key Principles

- **Always test after setup** - use `cx notifications test`, `cx webhooks test`, `cx integrations test`
- **Use `--from-file`** for complex JSON payloads - pipe from stdin or use a file
- **Template from existing** - `cx <command> get <id> -o json > template.json` before creating
- **Check connector types first** - `cx notifications connectors types` and `cx webhooks types` before creating

---

## Related Skills

- **`cx-dashboards`** - dashboard creation and replace workflow
- **`cx-slos`** - SLO creation and error-budget monitoring
- **`cx-cases`** - triage the cases raised when alerts fire
- **`cx-alerts`** - alert definitions that trigger notifications
- **`cx-telemetry-querying`** - verify data flows after setup
