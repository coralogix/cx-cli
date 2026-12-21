# CX - Coralogix CLI

[![CI](https://github.com/coralogix/cx-cli/actions/workflows/build.yml/badge.svg)](https://github.com/coralogix/cx-cli/actions/workflows/build.yml)
[![Crates.io](https://img.shields.io/crates/v/coralogix-cli)](https://crates.io/crates/coralogix-cli)
[![Homebrew](https://img.shields.io/homebrew/v/cx)](https://formulae.brew.sh/formula/cx)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)

> [!WARNING]
> **Security advisory** (Priority: Medium): On October 20, 2026, the private keys for 8 intermediate certificate authorities operated by eMudhra were reported compromised. This is an industry-wide issue, not specific to Coralogix. Update cx-cli to **v0.1.28** or later out of an abundance of caution. Re-run the [install/update script](https://github.com/coralogix/cx-cli/blob/master/docs/quickstart.md#1-install-the-cli) or download it from the [release page](https://github.com/coralogix/cx-cli/releases/tag/v0.1.28). Coralogix endpoints and internal services do not use eMudhra or emSign certificates, and we have not identified any impact to customer data.
>
> See the [eMudhra security advisory](https://coralogix.com/blog/coralogix-security-advisory-emudhra-certificate-update/) for full upgrade guidance and breaking-change details.
>
> If you have any questions or need help upgrading, our Support team is here to help. Reach out through in-app chat and mention "Security advisory eMudhra" and the required component.


The observability backbone for AI agents and engineering teams.<br/>
Connect your agents to live logs, traces, metrics, dashboards, and alerts so they can investigate incidents, explain what changed, and reason about production with real operational context.

<p align="center">
  <img src="https://github.com/coralogix/cx-cli/raw/master/assets/demo.png" alt="cx logs demo" width="700">
</p>

## What you can do

- Query any signal-logs, metrics, spans, and RUM data-with DataPrime or PromQL, and render results as tables, raw JSON, or a token-efficient format for AI agents.
- Manage Coralogix from one binary, including alerts, cases, notifications, IAM, SLOs, dashboards, Fleet Manager configuration groups and overlays, data pipeline rules, TCO policies, and more.
- Set everything up in one command-`cx init` configures a profile and installs the agent skills in a single guided run, so there is no way to end up with a CLI your agent can't use.
- Run the same command across multiple profiles or regions in a single invocation with multi-profile fan-out.
- Give your AI agent a single entry point to production observability: `cx schema` dumps the entire command tree as JSON so agents can self-discover capabilities without manual documentation.
- Prevent accidental writes from agents and automation with [client-side read-only mode](docs/configuration.md#read-only-mode). IT can require this check on managed macOS and Windows devices with an [administrator policy](docs/configuration.md#managed-read-only-policy).
- Hand agents results instead of a flooded context window: the `toon` output format is token-efficient JSON that auto-spills to a temp file once the payload exceeds 100 KiB, returning a path.
- Find the right log or span field by describing it in natural language.
- Browse the DataPrime language reference offline.
- Plug Coralogix into your AI coding agent with bundled skills for Claude Code, Cursor, Codex, and 40+ more agents.

> **Ready to get started?** Use the [Quick start guide](docs/quickstart.md) for instant installation.

## Further reading

- [Quick start](docs/quickstart.md)
- [Advanced configuration](docs/configuration.md)
- [Agent skills](skills/README.md)
- [Multi-profile fan-out](docs/multi-profile.md)
- [TOON output format](docs/toon-output.md)
- [Time syntax](docs/time-syntax.md)
- [Charts in the terminal (`-o visualize`)](docs/visualize.md)
- [Architecture](contributing/architecture.md)
- [Development guide](contributing/development.md)

## Contributing

We welcome contributions! See [CONTRIBUTING.md](CONTRIBUTING.md) for the ownership model,
PR review process, and step-by-step guides for adding commands and skills.

## License and Terms

Apache-2.0
Use of the Coralogix services through this CLI is governed by the [Coralogix Terms and Conditions](https://coralogix.com/terms-conditions/), or your separate written agreement with Coralogix where applicable, including when you use the CLI internally or incorporate it into products and services that you make available to your own customers and end users, except to the extent a specific component or dependency is covered by a different license as indicated in that component's LICENSE file.
