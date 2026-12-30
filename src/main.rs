use std::ffi::OsStr;
use std::path::PathBuf;

use anyhow::{bail, Context as _, Result};
use clap::parser::ValueSource;
use clap::{ArgGroup, Args, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use clap_complete::aot::Shell;
use clap_complete::engine::ArgValueCompleter;
use clap_complete::env::CompleteEnv;
use clap_complete::CompletionCandidate;
use config::{OutputArg, OutputFormat};

use coralogix_cli::banner;
use coralogix_cli::commands;
use coralogix_cli::commands::dataprime::DataprimeFilter;
use coralogix_cli::commands::visualize::entry::{self, VisualizeFlags, VisualizeRange};
use coralogix_cli::config;
use coralogix_cli::execution::build_targets;
use coralogix_cli::experimental;
use coralogix_cli::managed_policy;
use coralogix_cli::onboarding;
use coralogix_cli::safety;
use coralogix_cli::safety::confirm_destructive;
use coralogix_cli::update_check;
use coralogix_cli::Tier;

/// Returns profile names from `~/.cx/profiles/` as completion candidates.
fn complete_profile_names(current: &OsStr) -> Vec<CompletionCandidate> {
    let prefix = current.to_str().unwrap_or("");
    config::list_profile_names()
        .unwrap_or_default()
        .into_iter()
        .filter(|name| name.starts_with(prefix))
        .map(CompletionCandidate::new)
        .collect()
}

/// Value parser for `cx init --install-completions <shell>`. Restricts the
/// choice to the shells the guided flow can install to a known default path
/// (zsh, bash, fish); other shells need an explicit path, available via the
/// interactive picker's "Other" option or `cx completions install --path`.
fn parse_completions_shell(value: &str) -> Result<Shell, String> {
    match value {
        "zsh" => Ok(Shell::Zsh),
        "bash" => Ok(Shell::Bash),
        "fish" => Ok(Shell::Fish),
        other => Err(format!(
            "unsupported shell '{other}' (choose zsh, bash, or fish; \
             for other shells use `cx completions install <shell> --path ...`)"
        )),
    }
}

fn parse_target_percentage(value: &str) -> Result<f64, String> {
    value
        .parse::<f64>()
        .ok()
        .filter(|target| (0.0..=100.0).contains(target))
        .ok_or_else(|| format!("'{value}' is not a percentage from 0 to 100"))
}

/// How `search-fields` searches: by semantic description or by value content.
#[derive(Debug, Clone, ValueEnum, Default)]
pub enum SearchType {
    /// Semantic / description-based field search (default).
    #[default]
    Semantic,
    /// Search for fields by value content.
    Value,
}

/// Dataset for `search-fields`. `all` is only valid with `--search-type value`.
#[derive(Debug, Clone, ValueEnum)]
pub enum SearchByValueDataset {
    Logs,
    Spans,
    All,
}

#[derive(Subcommand)]
enum DatasetsCmd {
    /// List the datasets queryable by the current team's API key.
    ///
    /// Each row is a fully qualified `<dataspace>/<dataset>` name usable in a
    /// DataPrime `source` command. Only read-enabled, latest-version datasets
    /// are returned.
    #[command(after_help = "\
Examples:
  cx datasets list
  cx datasets list --filter \"<v1> \\$d.pillar == 'logs'\"
  cx datasets list --filter \"<v1> \\$d.dataspace == 'default'\" -o json")]
    List {
        /// DPXL filter over $d.dataspace, $d.dataset, $d.pillar, $d.entityType and $d.teamId.
        /// Must start with the version tag, e.g. "<v1> \$d.pillar == 'logs'".
        #[arg(long)]
        filter: Option<String>,
    },

    /// Search the fields (DataPrime keypaths) observed in one or more datasets, with their
    /// DataPrime types.
    ///
    /// Repeating --exact, --prefix or --contains means any of its values; different flags must
    /// all hold.
    #[command(after_help = "\
Examples:
  cx datasets fields --contains pod
  cx datasets fields --prefix '$d.kubernetes' --prefix '$d.k8s'
  cx datasets fields --prefix '$l' --prefix '$m' --dataset logs --dataset spans
  cx datasets fields --exact \"\\$d.tags['http.method']\" --label-filter subsystemName=api --start now-24h")]
    Fields(FieldsSearchArgs),

    /// Show sample values of one field.
    ///
    /// Repeating --exact, --prefix or --contains means any of its values. Values are matched
    /// against the samples Schema Store keeps, not every value in the data.
    #[command(after_help = "\
Examples:
  cx datasets field-values '$m.severity'
  cx datasets field-values \"\\$d.tags['http.method']\" --label-filter applicationName=checkout --label-filter applicationName=payments
  cx datasets field-values '$l.subsystemName' --dataset logs --dataset spans --start now-6h
  cx datasets field-values '$d.kubernetes.pod_name' --prefix checkout- --prefix payments-")]
    FieldValues(FieldValuesArgs),
}

#[derive(Args)]
struct FieldsSearchArgs {
    /// Dataset as 'dataset' (in the default dataspace) or 'dataspace/dataset'. Repeat for
    /// several (up to 100); results are the union.
    #[arg(long = "dataset", default_value = "logs")]
    datasets: Vec<String>,

    /// Exactly this field, in DataPrime syntax (case-insensitive). Repeatable.
    #[arg(long)]
    exact: Vec<String>,

    /// Fields starting with this, e.g. '$d.kubernetes', or '$l' for all labels
    /// (case-insensitive). Without '$d', '$l' or '$m' it is user data. Repeatable.
    #[arg(long)]
    prefix: Vec<String>,

    /// Fields containing this (case-insensitive). Repeatable.
    #[arg(long)]
    contains: Vec<String>,

    /// Only fields seen with this label value, as 'name=value'. Repeat a name to allow
    /// several values; different names must all match.
    #[arg(long = "label-filter")]
    labels: Vec<String>,

    /// Start time in ISO 8601 or relative format (at most 7 days before --end).
    #[arg(long, default_value = "now-1h")]
    start: String,

    /// End time in ISO 8601 or relative format.
    #[arg(long, default_value = "now")]
    end: String,

    /// Maximum number of fields (server default 100, at most 1000).
    #[arg(long)]
    limit: Option<u32>,
}

#[derive(Args)]
struct FieldValuesArgs {
    /// Field in DataPrime syntax, as `datasets fields` prints it.
    keypath: String,

    /// Dataset as 'dataset' (in the default dataspace) or 'dataspace/dataset'. Repeat for
    /// several (up to 100); results are the union.
    #[arg(long = "dataset", default_value = "logs")]
    datasets: Vec<String>,

    /// Only values that are exactly this (case-insensitive). Repeatable.
    #[arg(long)]
    exact: Vec<String>,

    /// Only values starting with this (case-insensitive). Repeatable.
    #[arg(long)]
    prefix: Vec<String>,

    /// Only values containing this (case-insensitive). Repeatable.
    #[arg(long)]
    contains: Vec<String>,

    /// Only values seen with this label value, as 'name=value'. Repeat a name to allow
    /// several values; different names must all match.
    #[arg(long = "label-filter")]
    labels: Vec<String>,

    /// Start time in ISO 8601 or relative format (at most 7 days before --end).
    #[arg(long, default_value = "now-1h")]
    start: String,

    /// End time in ISO 8601 or relative format.
    #[arg(long, default_value = "now")]
    end: String,

    /// Maximum number of values (server default 20, at most 100).
    #[arg(long)]
    limit: Option<u32>,
}

/// Root help's hand-written command list; `cli_command` adds the hidden `context` line.
const ROOT_HELP: &str = "\
\x1b[1m\x1b[4mQuery:\x1b[0m
  \x1b[1mlogs\x1b[0m               Query logs using DataPrime syntax
  \x1b[1mspans\x1b[0m              Query spans using DataPrime syntax
  \x1b[1mmetrics\x1b[0m            Query metrics using PromQL
  \x1b[1mdataprime\x1b[0m          DataPrime language reference and raw queries
  \x1b[1mdocs\x1b[0m               Search and fetch official Coralogix product documentation
  \x1b[1msearch-fields\x1b[0m      Search log/span fields by description or value content
  \x1b[1mdatasets\x1b[0m           Inspect datasets, their fields and sample values

\x1b[1m\x1b[4mObserve:\x1b[0m
  \x1b[1mdashboards\x1b[0m         Manage dashboards and dashboard folders
  \x1b[1mviews\x1b[0m              Manage saved views and view folders
  \x1b[1mslos\x1b[0m               Manage SLO definitions
  \x1b[1minfra\x1b[0m              Query infrastructure resources and manage health rules
  \x1b[1mservice-catalog\x1b[0m    Query service-catalog entities, their RED/health/saturation data, and insights
  \x1b[1mprofiling\x1b[0m          Query continuous-profiling data: services, metrics, flame graphs
  \x1b[1mrum\x1b[0m                Map RUM stack traces to source code with uploaded source maps
  \x1b[1mproduct-analytics\x1b[0m  Query RUM product analytics: funnels, pathways, heatmaps, views, actions

\x1b[1m\x1b[4mAI:\x1b[0m
  \x1b[1mai-center\x1b[0m (risky)  Manage AI Center applications, evaluations, policies, pricing, and insights

\x1b[1m\x1b[4mDetect & Respond:\x1b[0m
  \x1b[1malerts\x1b[0m             Manage alert definitions and suppression rules
  \x1b[1mcases\x1b[0m               Manage and triage cases

\x1b[1m\x1b[4mNotifications:\x1b[0m
  \x1b[1mnotifications\x1b[0m      Manage connectors, routers, presets, and notification testing
  \x1b[1mwebhooks\x1b[0m           Manage outgoing webhooks and automation actions

\x1b[1m\x1b[4mData Pipeline:\x1b[0m
  \x1b[1mparsing-rules\x1b[0m      Manage log parsing rules
  \x1b[1menrichments\x1b[0m        Manage enrichment rules and custom enrichment tables
  \x1b[1me2m\x1b[0m                Manage Events2Metrics definitions
  \x1b[1mrecording-rules\x1b[0m    Manage Prometheus recording rule groups

\x1b[1m\x1b[4mFleet Management:\x1b[0m
  \x1b[1mconfiguration-groups\x1b[0m   Manage Fleet Manager configuration groups
  \x1b[1mconfiguration-overlays\x1b[0m Manage Fleet Manager configuration overlays

\x1b[1m\x1b[4mCost & Storage:\x1b[0m
  \x1b[1musage\x1b[0m              View data usage and consumption metrics
  \x1b[1mtco\x1b[0m                Manage TCO policies and settings
  \x1b[1mretentions\x1b[0m         Manage data retention settings
  \x1b[1marchive\x1b[0m (risky)    Manage data archive storage configuration

\x1b[1m\x1b[4mIntegrations:\x1b[0m
  \x1b[1mintegrations\x1b[0m       Manage integrations, extensions, and contextual data
  \x1b[1msetup\x1b[0m              Guided setup of an integration, with progress the web app shows
  \x1b[1mdeployments\x1b[0m        Send deployment (CD) events from CI or a CD system

\x1b[1m\x1b[4mAccess:\x1b[0m
  \x1b[1miam\x1b[0m (risky)        Manage API keys, roles, scopes, users, groups, and IP access
  \x1b[1mwhoami\x1b[0m             Show the team ID, team, and user behind each profile

\x1b[1m\x1b[4mAgent:\x1b[0m
  \x1b[1mschema\x1b[0m             Output the full command tree as JSON for agent consumption
  \x1b[1molly\x1b[0m               Interact with the AI assistant

\x1b[1m\x1b[4mLocal:\x1b[0m
  \x1b[1minit\x1b[0m               One-step onboarding: configure a profile and install the agent skills
  \x1b[1mprofiles\x1b[0m           Manage profiles (list, add, labels, delete, set-default)
  \x1b[1mskills\x1b[0m             Install or update the cx agent skills for coding agents
  \x1b[1mcleanup\x1b[0m            Remove stale temp files";

const ROOT_HELP_OLLY_LINE: &str =
    "  \x1b[1molly\x1b[0m               Interact with the AI assistant\n";
const ROOT_HELP_CONTEXT_LINE: &str =
    "  \x1b[1mcontext\x1b[0m            Read and save team memories and instructions\n";

/// Coralogix CLI - the observability backbone for AI agents and engineering teams.
#[derive(Parser)]
#[command(
    name = "cx",
    version,
    about,
    long_about = None,
    help_template = "{before-help}{about-with-newline}\n{usage-heading} {usage}{after-help}\n\n\x1b[1m\x1b[4mGlobal Options:\x1b[0m\n{options}",
    after_help = ROOT_HELP
)]
struct Cli {
    /// Profile(s) to use. Repeat to fan out across multiple profiles simultaneously.
    /// Overrides the default profile set in config.
    #[arg(
        long,
        short = 'p',
        global = true,
        env = "CX_PROFILE",
        help_heading = "Global Options",
        add = ArgValueCompleter::new(complete_profile_names)
    )]
    profile: Vec<String>,

    /// Run against every profile that has one of these labels. Repeat the flag
    /// or pass a comma-separated list (`--label prod,eu`). Matching profiles
    /// fan out like repeated --profile and can be combined with it.
    #[arg(
        long,
        global = true,
        value_name = "LABEL",
        help_heading = "Global Options"
    )]
    label: Vec<String>,

    /// Coralogix API key (overrides a single profile; incompatible with multiple --profile).
    #[arg(
        long,
        global = true,
        env = "CX_API_KEY",
        // Never echo the key in `--help`; agents read help into their transcripts.
        hide_env_values = true,
        help_heading = "Global Options"
    )]
    api_key: Option<String>,

    /// Coralogix region (overrides a single profile; incompatible with multiple --profile).
    #[arg(
        long,
        global = true,
        env = "CX_REGION",
        help_heading = "Global Options"
    )]
    region: Option<String>,

    /// HTTP request timeout in seconds.
    #[arg(
        long = "http-timeout",
        global = true,
        env = "CX_HTTP_TIMEOUT",
        help_heading = "Global Options"
    )]
    http_timeout: Option<u64>,

    /// Output format: text, json, toon, or visualize. Overrides the default set in config.
    #[arg(long, short = 'o', global = true, help_heading = "Global Options")]
    output: Option<OutputArg>,

    /// Skip confirmation prompts for destructive operations.
    #[arg(long, global = true, help_heading = "Global Options")]
    yes: bool,

    /// Block all write operations. Useful for safe agent/automation access.
    #[arg(long, global = true, help_heading = "Global Options")]
    read_only: bool,

    /// Suppress "View in Coralogix" console links (stderr line).
    #[arg(long, global = true, help_heading = "Global Options")]
    no_console_link: bool,

    #[command(subcommand)]
    command: Commands,
}

/// Separate CLI parser for the `profiles` command - no global API flags.
#[derive(Parser)]
#[command(
    name = "cx",
    version,
    about = "Coralogix CLI - the observability backbone for AI agents and engineering teams."
)]
struct ProfilesCli {
    #[command(subcommand)]
    command: ProfilesTopLevel,
}

#[derive(Subcommand)]
enum ProfilesTopLevel {
    /// Manage profiles (list, add, labels, delete, set-default).
    #[command(alias = "profile")]
    Profiles {
        #[command(subcommand)]
        cmd: ProfilesCmd,
    },
}

#[derive(Subcommand)]
enum CompletionsCmd {
    /// Print a completion script to stdout.
    ///
    /// Pipe to a file to install manually, or use `cx completions install` to
    /// let cx choose a default path and track it for future refreshes.
    #[command(after_help = "\
Examples:
  cx completions generate zsh > ~/.zfunc/_cx
  cx completions generate bash > ~/.local/share/bash-completion/completions/cx
  cx completions generate fish > ~/.config/fish/completions/cx.fish")]
    Generate {
        /// Shell to generate completions for.
        shell: Shell,
    },
    /// Install a completion script to a standard path and register it for refresh.
    ///
    /// Default install paths:
    ///   zsh:   ~/.zfunc/_cx
    ///   bash:  ~/.local/share/bash-completion/completions/cx
    ///   fish:  ~/.config/fish/completions/cx.fish
    #[command(after_help = "\
Examples:
  cx completions install zsh
  cx completions install bash
  cx completions install zsh --path /usr/local/share/zsh/site-functions/_cx")]
    Install {
        /// Shell to install completions for.
        shell: Shell,
        /// Override the default install path.
        #[arg(long)]
        path: Option<PathBuf>,
    },
    /// Regenerate all completion scripts previously installed by cx.
    Refresh,
}

#[derive(Subcommand)]
enum SkillsCmd {
    /// Install or update the cx agent skills bundle via the `skills` npx installer.
    ///
    /// By default this asks one question (install scope) and then runs the
    /// installer fully non-interactively with agent auto-detection. Installs
    /// the skills from this cx version's release tag; re-running updates
    /// already-installed skills. After a cx upgrade, a global install refreshes
    /// itself in the background (`auto_update_skills` in config.toml).
    /// Requires Node.js (npx).
    #[command(after_help = "\
Examples:
  cx skills install                     # asks global vs local, then installs
  cx skills install --global            # no questions asked (also updates in place)
  cx skills install --local --agent claude-code
  cx skills install --interactive       # walk the installer's full flow")]
    Install {
        /// Install skills globally (~/), available in every project.
        #[arg(long, conflicts_with_all = ["local", "interactive"])]
        global: bool,

        /// Install skills locally (./), for this project only.
        #[arg(long, conflicts_with = "interactive")]
        local: bool,

        /// Target specific agents (passed through to the installer's -a;
        /// overrides its auto-detection). Repeatable.
        #[arg(long = "agent", value_name = "NAME", conflicts_with = "interactive")]
        agents: Vec<String>,

        /// Walk the skills installer's full interactive flow (skill/agent
        /// selection, scope, install method) instead of the default
        /// non-interactive install.
        #[arg(long)]
        interactive: bool,
    },

    /// Started in the background by the update check after a cx upgrade:
    /// repeats the recorded global install with this version's skills.
    #[command(hide = true)]
    AutoRefresh,
}

#[derive(Subcommand)]
#[allow(clippy::large_enum_variant)]
enum Commands {
    /// One-step onboarding: configure a profile and install the cx agent skills.
    ///
    /// Interactive by default (OAuth browser login); pass `--api-key` (or set
    /// CX_API_KEY) to authenticate with an API key instead. With `--url` and
    /// an API key the profile step is prompt-free; add `--global-skills`/
    /// `--local-skills` (or `--no-skills`) to also answer the skills-scope
    /// question and get a fully
    /// prompt-free run for CI and coding agents — without a scope flag, a run
    /// with no terminal skips the skills install with a warning. `--oauth`
    /// works without a terminal too: the sign-in URL is printed for you (or an
    /// agent's user) to approve in a browser, then the command waits for the
    /// approval — handy when no API key is on hand, but because it needs a
    /// browser it is not suited to fully headless CI (use `--api-key` there).
    /// Idempotent: if a profile already exists the profile step is skipped
    /// (reconfigure with `cx profiles add --force`).
    #[command(after_help = "\
Examples:
  cx init                                              # interactive walkthrough
  cx init --url https://myteam.app.eu2.coralogix.com --api-key $CX_API_KEY --global-skills
  cx init --oauth --url https://myteam.app.eu2.coralogix.com
  cx init --signup --region eu2                        # new to Coralogix: create an account
  cx init --no-skills                                  # skip the agent-skills install")]
    Init {
        /// Coralogix URL to derive the region from (e.g. your browser URL).
        /// Unrecognized URLs are used as a custom API endpoint (BYOC / private link).
        #[arg(long)]
        url: Option<String>,
        /// Force OAuth browser login, ignoring any supplied API key
        /// (--api-key / CX_API_KEY). Without a key, OAuth is used anyway.
        /// No terminal required: the sign-in URL is printed and the command
        /// waits while it is approved in a browser, so an agent can onboard
        /// with OAuth by surfacing the URL to its user.
        #[arg(long)]
        oauth: bool,
        /// No Coralogix account yet? Sign up in the browser instead of signing
        /// in (implies --oauth): create the account and a team, and this
        /// profile is set up with it. Waits up to 30 minutes, since signup
        /// includes confirming your email.
        #[arg(long)]
        signup: bool,
        /// Skip the agent-skills install step (installed by default).
        #[arg(long, conflicts_with_all = ["global_skills", "local_skills", "agents"])]
        no_skills: bool,
        /// Install skills globally (~/), available in every project.
        #[arg(long, conflicts_with = "local_skills")]
        global_skills: bool,
        /// Install skills locally (./), for this project only.
        #[arg(long)]
        local_skills: bool,
        /// Target specific agents for the skills install (passed through to the
        /// installer's -a; overrides its auto-detection). Repeatable.
        #[arg(long = "agent", value_name = "NAME")]
        agents: Vec<String>,
        /// Install shell completions for the given shell (zsh, bash, or fish)
        /// without prompting. Omit to be asked interactively (a picker with a
        /// "don't install" default); a non-interactive run then skips the step.
        /// Ignored when completions are already installed - use
        /// `cx completions install <shell>` to add a shell or reinstall.
        #[arg(long, value_name = "SHELL", value_parser = parse_completions_shell)]
        install_completions: Option<Shell>,
    },

    /// Manage profiles (list, add, labels, delete, set-default).
    #[command(alias = "profile")]
    Profiles {
        #[command(subcommand)]
        cmd: ProfilesCmd,
    },

    /// Generate, install, or refresh shell completion scripts.
    Completions {
        #[command(subcommand)]
        cmd: CompletionsCmd,
    },

    /// Remove stale cx_results* files (older than 30 minutes) from the temp directory.
    Cleanup,

    /// Install or update the cx agent skills for coding agents (Claude Code, Cursor, Codex, ...).
    ///
    /// Re-run `cx skills install` anytime to update already-installed skills
    /// to the latest published bundle.
    Skills {
        #[command(subcommand)]
        cmd: SkillsCmd,
    },

    /// Query logs using DataPrime syntax.
    #[command(after_help = "\
Examples:
  cx logs 'filter $m.severity == ERROR'
  cx logs \"filter \\$d.message ~ 'timeout'\" --start now-6h --tier archive
  cx logs \"filter \\$l.applicationname == 'api'\" --limit 200 -o json

RUM (frontend) data: query cx dataprime query --source rum.events '<query>' first.
Legacy cx_rum logs are only a fallback when rum.events has no data.")]
    Logs {
        /// DataPrime query string. e.g. 'filter $m.severity == ERROR'
        query: String,

        /// Start time in ISO 8601 or relative format. e.g. "2024-01-01T00:00:00Z" or "now-1h"
        #[arg(long, default_value = "now-1h")]
        start: String,

        /// End time in ISO 8601 or relative format.
        #[arg(long, default_value = "now")]
        end: String,

        /// Maximum number of results. Ignored with -o visualize.
        #[arg(long, default_value_t = 100)]
        limit: u32,

        /// Storage tier to search. Overrides the profile's default_tier setting.
        /// If neither is set, defaults to archive.
        #[arg(long)]
        tier: Option<Tier>,

        #[command(flatten)]
        query_options: commands::dataprime::QueryOptions,

        #[command(flatten)]
        visualize: VisualizeFlags,
    },

    /// Query metrics using PromQL.
    Metrics {
        #[command(subcommand)]
        cmd: MetricsCmd,
    },

    /// Query spans using DataPrime syntax.
    #[command(after_help = "\
Examples:
  cx spans \"filter \\$d.traceID == 'abc123'\"
  cx spans \"filter \\$l.serviceName == 'checkout'\" --start now-2h --limit 50
  cx spans 'groupby $l.operationName aggregate avg($m.duration) as avg_latency'
  cx spans 'filter $m.duration > 1000000' --tier archive -o json")]
    Spans {
        /// DataPrime query string. 'source spans' is automatically prepended if not present.
        #[arg(required_unless_present = "trace")]
        query: Option<String>,

        /// Start time in ISO 8601 or relative format. e.g. "2024-01-01T00:00:00Z" or "now-1h"
        #[arg(long, default_value = "now-1h")]
        start: String,

        /// End time in ISO 8601 or relative format.
        #[arg(long, default_value = "now")]
        end: String,

        /// Maximum number of results. Ignored with -o visualize.
        #[arg(long, default_value_t = 200)]
        limit: u32,

        /// Storage tier to search. Overrides the profile's default_tier setting.
        /// If neither is set, defaults to archive.
        #[arg(long)]
        tier: Option<Tier>,

        #[command(flatten)]
        query_options: commands::dataprime::QueryOptions,

        /// Draw one trace as a waterfall: its ID, or the first 8 or more characters. Needs -o visualize.
        #[arg(long, help_heading = "Visualize Options")]
        trace: Option<String>,

        #[command(flatten)]
        visualize: VisualizeFlags,
    },

    /// Manage and inspect dashboards.
    #[command(after_long_help = r#"Per-series color overrides
  Omit colorOverrides by default. Add entries only for explicitly requested
  series colors, at the dashboard root or in the supported chart or query settings.
  For example:
    "colorOverrides": {"failure": {"preset": "SERIES_COLOR_RED_600"}}
  A chart or query override takes precedence over a dashboard override.
  Preserve unrelated entries when editing. See the cx-dashboards skill for
  supported locations and series key matching."#)]
    Dashboards {
        #[command(subcommand)]
        cmd: DashboardsCmd,
    },

    /// Manage alert definitions and suppression rules.
    Alerts {
        #[command(subcommand)]
        cmd: AlertsCmd,
    },

    /// Manage and triage cases.
    #[command(after_help = "\
Examples:
  cx cases get <case-id>
  cx cases create --title \"Payments latency\" --priority P2 --description \"p99 up 3x since 10:00 UTC\"
  cx cases assign <case-id> --user alice@example.com
  cx cases acknowledge <case-id>
  cx cases resolve <case-id> --reason \"Mitigated by rollback\"
  cx cases close <case-id>
  cx cases comment <case-id> --text \"Investigating the root cause\"
  cx cases mute <case-id>
  cx cases set-parent <child-case-id> --parent <parent-case-id> --mute-child
  cx cases linked <case-id>
  cx cases events list <case-id>
  cx cases notifications <case-id>")]
    Cases {
        #[command(subcommand)]
        cmd: CasesCmd,
    },

    /// Manage connectors, routers, presets, and notification testing.
    #[command(after_help = "\
Examples:
  cx notifications connectors list
  cx notifications routers list
  cx notifications presets list
  cx notifications test connector --from-file test.json")]
    Notifications {
        #[command(subcommand)]
        cmd: NotificationsCmd,
    },

    /// View data usage and consumption metrics.
    #[command(
        name = "usage",
        after_help = "\
Examples:
  cx usage summary
  cx usage daily --type processed-gbs
  cx usage logs-count
  cx usage spans-count --start now-24h --end now
  cx usage capabilities
  cx usage query --from-file query.json"
    )]
    DataUsage {
        #[command(subcommand)]
        cmd: DataUsageCmd,
    },

    /// Manage TCO (Total Cost of Ownership) policies.
    #[command(
        name = "tco",
        after_help = "\
Examples:
  cx tco list
  cx tco get <policy-id>
  cx tco create --from-file policy.json
  cx tco settings"
    )]
    TcoPolicies {
        #[command(subcommand)]
        cmd: TcoPoliciesCmd,
    },

    /// Manage data retention settings.
    #[command(after_help = "\
Examples:
  cx retentions list
  cx retentions status
  cx retentions update --from-file retentions.json")]
    Retentions {
        #[command(subcommand)]
        cmd: RetentionsCmd,
    },

    /// Manage Events2Metrics definitions.
    #[command(after_help = "\
Examples:
  cx e2m list
  cx e2m get <e2m-id>
  cx e2m create --from-file e2m.json
  cx e2m update --from-file e2m.json
  cx e2m delete <e2m-id>
  cx e2m limits")]
    E2m {
        #[command(subcommand)]
        cmd: E2mCmd,
    },

    /// Manage Prometheus recording rule groups.
    #[command(after_help = "\
Examples:
  cx recording-rules list
  cx recording-rules get <group-id>
  cx recording-rules create --from-file rules.json
  cx recording-rules update --from-file rules.json <group-id>
  cx recording-rules delete <group-id>")]
    RecordingRules {
        #[command(subcommand)]
        cmd: RecordingRulesCmd,
    },

    /// Manage log parsing rules.
    #[command(
        name = "parsing-rules",
        after_help = "\
Examples:
  cx parsing-rules list
  cx parsing-rules get <group-id>
  cx parsing-rules create --from-file group.json
  cx parsing-rules update --from-file group.json <group-id>
  cx parsing-rules delete <group-id>
  cx parsing-rules usage-limits"
    )]
    ParsingRules {
        #[command(subcommand)]
        cmd: ParsingRulesCmd,
    },

    /// Manage Fleet Manager configuration groups.
    #[command(after_help = "\
Examples:
  cx configuration-groups list
  cx configuration-groups list --include-archived --page-size 25
  cx configuration-groups get <group-id>
  cx configuration-groups create --from-file group.json
  cx configuration-groups update <group-id> --update-mask name,description --from-file group.json
  cx configuration-groups archive <group-id> --yes

Create uses the complete JSON request body. Update changes only fields listed
in `--update-mask`; a masked field omitted from the body may be cleared or reset.
`archive` is irreversible; `get` and `list` can include archived groups.

Family fields: `agentStatusCounts` (read-only), `upgrade`, `rollout` (read-only, from
`get`), and `preset.agentSelectorOverride`. Masking the whole `family.preset` clears
an agentSelectorOverride that the body omits.")]
    ConfigurationGroups {
        #[command(subcommand)]
        cmd: ConfigurationGroupsCmd,
    },

    /// Manage Fleet Manager configuration overlays.
    #[command(after_help = "\
Examples:
  cx configuration-overlays list
  cx configuration-overlays list --include-archived --page-size 25
  cx configuration-overlays get <overlay-id>
  cx configuration-overlays create --from-file overlay.json
  cx configuration-overlays update <overlay-id> --update-mask description --from-file overlay.json
  cx configuration-overlays archive <overlay-id> --yes

Create uses the complete JSON request body. Update changes only fields listed
in `--update-mask`; a masked field omitted from the body may be cleared or reset.
`archive` is irreversible; `get` and `list` can include archived overlays.")]
    ConfigurationOverlays {
        #[command(subcommand)]
        cmd: ConfigurationOverlaysCmd,
    },

    /// Manage enrichment rules and custom enrichment tables.
    #[command(after_help = "\
Examples:
  cx enrichments list
  cx enrichments add --from-file enrichments.json
  cx enrichments limit
  cx enrichments settings
  cx enrichments custom list")]
    Enrichments {
        #[command(subcommand)]
        cmd: EnrichmentsCmd,
    },

    /// Manage integrations, extensions, and contextual data.
    #[command(after_help = "\
Examples:
  cx integrations list
  cx integrations get <id>
  cx integrations extensions list
  cx integrations contextual-data list")]
    Integrations {
        #[command(subcommand)]
        cmd: IntegrationsCmd,
    },

    /// Guided setup of an integration, with progress the web app shows.
    ///
    /// The integration-flows service keeps the team's runs of a setup's
    /// graph: which node is done, which waits on someone, which is next. The
    /// agent reports each step with `update`; the setup page in the web app
    /// (`open`) shows the same run live.
    #[command(after_help = "\
Examples:
  cx setup list claude-code
  cx setup get claude-code <run-id>
  cx setup start claude-code
  cx setup flow claude-code <run-id> A
  cx setup update claude-code <run-id> key.create --status done --details 'evidence=query'
  cx setup update claude-code <run-id> key.create --status waiting --waiting-on coralogix_admin --reason 'cx answered 403'
  cx setup open claude-code
  cx setup reset claude-code <run-id> --yes")]
    Setup {
        #[command(subcommand)]
        cmd: SetupCmd,
    },

    /// Send deployment (CD) events to Coralogix from CI or a CD system.
    ///
    /// Events land in the ops.cd_events dataset and drive deployment markers
    /// and Olly Deployments.
    #[command(after_help = "\
Examples:
  cx deployments event --phase finished --status success --service payments-api --environment production --revision $GITHUB_SHA --send-key-file ~/.cx/send.key
  cx deployments event --phase finished --status failure --system argocd --pipeline deploy-production --dry-run")]
    Deployments {
        #[command(subcommand)]
        cmd: DeploymentsCmd,
    },

    /// Manage outgoing webhooks and automation actions.
    #[command(after_help = "\
Examples:
  cx webhooks list
  cx webhooks get <id>
  cx webhooks types
  cx webhooks actions list")]
    Webhooks {
        #[command(subcommand)]
        cmd: WebhooksCmd,
    },

    /// Manage saved views and view folders.
    #[command(after_help = "\
Examples:
  cx views list
  cx views get <id>
  cx views folders list
  cx views folders get <id>")]
    Views {
        #[command(subcommand)]
        cmd: ViewsCmd,
    },

    /// Manage API keys, roles, scopes, users, groups, and IP access.
    #[command(after_help = "\
Examples:
  cx iam api-keys list
  cx iam roles list
  cx iam scopes list
  cx iam users search
  cx iam groups list
  cx iam ip-access get")]
    Iam {
        #[command(subcommand)]
        cmd: IamCmd,
    },

    /// Manage data archive storage configuration.
    #[command(
        name = "archive",
        after_help = "\
Examples:
  cx archive metrics get
  cx archive logs get"
    )]
    DataArchive {
        #[command(subcommand)]
        cmd: DataArchiveCmd,
    },

    /// Manage AI Center (GenAI) applications, evaluations, policies, pricing, and insights.
    #[command(
        name = "ai-center",
        after_help = "\
Examples:
  cx ai-center applications list
  cx ai-center evaluations list --application <app> --subsystem <sub>
  cx ai-center coverage
  cx ai-center custom-evaluations list
  cx ai-center model-pricing get
  cx ai-center insights --area code-agents --dashboard cursor --tab cost -o json"
    )]
    AiCenter {
        #[command(subcommand)]
        cmd: AiCenterCmd,
    },

    /// Manage SLO definitions.
    #[command(after_help = "\
Examples:
  cx slos list
  cx slos get <slo-id>
  cx slos status <slo-id> --last 4h
  cx slos create --from-file slo.json
  cx slos update --from-file slo.json
  cx slos delete <slo-id>")]
    Slos {
        #[command(subcommand)]
        cmd: SlosCmd,
    },

    /// Query infrastructure resources and manage health rules.
    #[command(after_help = "\
Examples:
  cx infra resources types
  cx infra resources list --category Hosts --type EC2_Instances
  cx infra health-rules list")]
    Infra {
        #[command(subcommand)]
        cmd: InfraCmd,
    },

    /// Query service-catalog v2 entities: RED metrics, health, resource
    /// saturation (k8s-pod/jvm), and dependency columns.
    #[command(after_help = "\
Examples:
  cx service-catalog entity-types
  cx service-catalog schema service
  cx service-catalog entities service
  cx service-catalog facets service --facet cluster
  cx service-catalog data service --start now-1h --end now --column p99
  cx service-catalog entity-data service checkout --start now-1h --end now --column p99
  cx service-catalog insights service --category deployment
  cx service-catalog entity-insights service checkout")]
    ServiceCatalog {
        #[command(subcommand)]
        cmd: ServiceCatalogCmd,
    },

    /// Query continuous-profiling data: profiled services, profile types,
    /// filters, usage over time, and flame graphs.
    #[command(after_help = "\
Examples:
  cx profiling services --category cpu --limit 10
  cx profiling metadata checkout
  cx profiling filters checkout --profile-type cpu
  cx profiling metrics checkout --profile-type cpu --sum-by k8s.pod.name
  cx profiling flame-graph checkout --profile-type cpu --top-functions 10")]
    Profiling {
        #[command(subcommand)]
        cmd: ProfilingCmd,
    },

    /// Map minified RUM stack traces back to source code with uploaded source maps.
    #[command(after_help = "\
Examples:
  cx rum source-maps list --application shop
  cx rum stacktrace --application shop --version 1.2.3 --frame https://shop.com/main.js:1:5
  cx rum stacktrace --application shop --version 1.2.3 --from-file stack.json")]
    Rum {
        #[command(subcommand)]
        cmd: RumCmd,
    },

    #[command(
        about = "Query RUM Product Analytics: applications, views, actions, funnels, pathways, heatmaps, and settings",
        after_help = "\
Examples:
  cx product-analytics applications list
  cx product-analytics views list --app web-shop --start now-7d
  cx product-analytics actions list --app web-shop --type click
  cx product-analytics filter-values --app web-shop --field browser-name
  cx product-analytics funnels list --app web-shop
  cx product-analytics funnels query 42 --start now-30d
  cx product-analytics funnels matching-users 42 --outcome dropped
  cx product-analytics pathways query --app web-shop --view /cart --direction forward
  cx product-analytics heatmaps query 43 --top-n 10
  cx product-analytics settings get

Time ranges: --start/--end (default now-1h to now); a saved object run without them uses its saved range.
Filters, breakdowns and inline funnel definitions go in a JSON request file (--from-file)."
    )]
    ProductAnalytics {
        #[command(subcommand)]
        cmd: ProductAnalyticsCmd,
    },

    /// Search log/span fields by description or by value content.
    #[command(after_help = "\
Examples:
  cx search-fields \"http response status code\"
  cx search-fields \"error severity level\" --dataset spans --limit 10
  cx search-fields \"payment\" -s value --dataset logs
  cx search-fields \"kubernetes pod\" -s value --dataset all --limit 20 --offset 10")]
    SearchFields {
        /// Description or value to search for.
        text: String,

        /// Search type: semantic (description-based, default) or value (by field value content).
        #[arg(short = 's', long, default_value = "semantic")]
        search_type: SearchType,

        /// Dataset to search: logs or spans (semantic); logs, spans, or all (value).
        #[arg(long, default_value = "logs")]
        dataset: SearchByValueDataset,

        /// Maximum number of results to return.
        #[arg(long, default_value_t = 10)]
        limit: u32,

        /// Number of results to skip for pagination (only used with -s value).
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },

    /// Inspect datasets, their fields and sample values.
    Datasets {
        #[command(subcommand)]
        cmd: DatasetsCmd,
    },

    /// DataPrime language reference and documentation.
    Dataprime {
        #[command(subcommand)]
        cmd: DataprimeCmd,
    },

    /// Search and fetch official Coralogix product documentation (not live tenant data).
    Docs {
        #[command(subcommand)]
        cmd: DocsCmd,
    },

    /// Output the full command tree as JSON for agent consumption.
    Schema,

    /// Show the team ID, team name, and user behind each profile's credentials.
    Whoami,

    /// Interact with the AI assistant (single-profile only).
    #[command(after_help = "\
Examples:
  cx olly ask \"What alerts fired today?\"
  cx olly ask \"Show me error logs\" --chat-id <id>
  cx olly ask \"Analyze this metric\" --model claude-balanced
  cx olly ask \"Investigate the checkout latency\" --no-wait
  cx olly ask \"What is wrong in this screenshot?\" --file error.png
  cx olly interactions get <chat-id> <interaction-id>
  cx olly chats list
  cx olly chats get <chat-id>
  cx olly models
  cx olly automations list
  cx olly automations runs <task-id>
  cx olly artifacts list --chat-id <chat-id>
  cx olly artifacts get <artifact-id>
  cx olly rules list
  cx olly rules create --rule \"Answer in English\" --team --yes
  cx olly skills list
  cx olly skills create --name \"Checkout runbook\" --description \"Steps for checkout incidents\" --content-file runbook.md --yes")]
    Olly {
        #[command(subcommand)]
        cmd: OllyCmd,
    },

    /// Read and save team memories and instructions for investigations (single-profile only).
    Context {
        #[command(subcommand)]
        cmd: ContextCmd,
    },
}

impl Commands {
    fn is_risky(&self) -> bool {
        matches!(
            self,
            Self::Iam { .. } | Self::DataArchive { .. } | Self::AiCenter { .. }
        )
    }

    fn is_olly(&self) -> bool {
        matches!(self, Self::Olly { .. })
    }
}

/// Builds the command tree for the parser, `cx schema`, completions and the
/// completion entry point, so experimental commands are hidden in all of them.
fn cli_command() -> clap::Command {
    command_with_hidden(&experimental::hidden_commands(&experimental::enabled()))
}

/// clap_complete still offers a hidden command when it is the only match for
/// a typed prefix, and clap cannot remove a command, so completion gets the
/// hidden experimental commands under names no typed prefix matches. A
/// command already typed in full keeps its name, so its own arguments still
/// complete.
fn completion_command() -> clap::Command {
    let hidden = experimental::hidden_commands(&experimental::enabled());
    let typed: Vec<std::ffi::OsString> = std::env::args_os().collect();
    let mut cmd = command_with_hidden(&hidden);
    for name in hidden {
        if typed.iter().any(|arg| arg == name) {
            continue;
        }
        let unmatchable: &'static str = format!("\0{name}").leak();
        cmd = cmd.mut_subcommand(name, |c| c.name(unmatchable));
    }
    cmd
}

fn command_with_hidden(hidden: &[&str]) -> clap::Command {
    let mut cmd = Cli::command();
    if !hidden.contains(&"context") {
        cmd = cmd.after_help(ROOT_HELP.replace(
            ROOT_HELP_OLLY_LINE,
            &format!("{ROOT_HELP_OLLY_LINE}{ROOT_HELP_CONTEXT_LINE}"),
        ));
    }
    for name in hidden {
        cmd = cmd.mut_subcommand(name, |c| c.hide(true));
    }
    cmd
}

async fn run_context_entry_cmd(
    targets: &[std::sync::Arc<coralogix_cli::execution::ExecutionTarget>],
    kind: commands::context::api::Kind,
    cmd: ContextEntryCmd,
    confirmation: commands::context::Confirmation,
    output: OutputFormat,
) -> Result<()> {
    use commands::context as ctx;
    match cmd {
        ContextEntryCmd::Create { args } => {
            ctx::run_create(targets, kind, args, confirmation, output).await
        }
        ContextEntryCmd::Search {
            pattern,
            patterns,
            fixed,
            filter,
        } => {
            let all = pattern.into_iter().chain(patterns).collect();
            ctx::run_query(targets, kind, all, fixed, &filter, output).await
        }
        ContextEntryCmd::List { filter } => {
            ctx::run_query(targets, kind, Vec::new(), false, &filter, output).await
        }
        ContextEntryCmd::Get { id, revision } => {
            ctx::run_entry_get(targets, kind, &id, revision, output).await
        }
        ContextEntryCmd::Revisions { id, paging } => {
            ctx::run_entry_revisions(targets, kind, &id, paging.limit, paging.offset, output).await
        }
        ContextEntryCmd::Update { id, args } => {
            ctx::run_update(targets, kind, &id, args, confirmation, output).await
        }
        ContextEntryCmd::Delete {
            id,
            expected_revision,
        } => ctx::run_delete(targets, kind, &id, expected_revision, confirmation, output).await,
        ContextEntryCmd::Revert {
            id,
            to_revision,
            expected_revision,
        } => {
            ctx::run_revert(
                targets,
                kind,
                &id,
                to_revision,
                expected_revision,
                confirmation,
                output,
            )
            .await
        }
    }
}

#[derive(Subcommand)]
enum ContextCmd {
    /// Read the instructions and memories for subjects (team-wide instructions
    /// and recent memories without subjects).
    Get {
        /// Subjects as `type` or `type:value` (split on the first colon).
        #[arg(value_name = "SUBJECT")]
        subjects: Vec<String>,

        #[command(flatten)]
        paging: commands::context::Paging,
    },

    /// List changes across the team.
    History {
        #[command(flatten)]
        filter: commands::context::HistoryFilter,
    },

    /// List the subject types in use and the Coralogix types with their ID form.
    Subjects,

    /// Show or change whether agent context is on for the team.
    Settings {
        #[command(subcommand)]
        cmd: ContextSettingsCmd,
    },

    /// Search, read and change memories.
    Memories {
        #[command(subcommand)]
        cmd: ContextEntryCmd,
    },

    /// Search, read and change instructions.
    Instructions {
        #[command(subcommand)]
        cmd: ContextEntryCmd,
    },
}

#[derive(Subcommand)]
enum ContextSettingsCmd {
    /// Show whether agent context is enabled for the team.
    Get,
    /// Turn agent context on or off for the whole team [requires --yes].
    Update {
        #[arg(long, required = true, action = clap::ArgAction::Set, help = "true to enable, false to disable")]
        enabled: bool,
    },
}

#[derive(Subcommand)]
enum ContextEntryCmd {
    /// Search titles, summaries and bodies line by line (case-insensitive).
    Search {
        /// Regular expression (or fixed string with -F). Optional when -e is given.
        #[arg(required_unless_present = "patterns")]
        pattern: Option<String>,

        /// Another pattern; a line matching any pattern matches. Repeatable.
        #[arg(short = 'e', value_name = "PATTERN")]
        patterns: Vec<String>,

        /// Treat all patterns as fixed strings.
        #[arg(short = 'F')]
        fixed: bool,

        #[command(flatten)]
        filter: commands::context::Filter,
    },

    /// List entries, most recently updated first.
    List {
        #[command(flatten)]
        filter: commands::context::Filter,
    },

    /// Read one entry in full.
    Get {
        /// Entry ID.
        id: String,

        /// Read this revision instead of the current one.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        revision: Option<u64>,
    },

    /// Create an entry. [requires --yes]
    #[command(group(ArgGroup::new("scope").required(true).args(["subjects", "team_wide"])))]
    Create {
        #[command(flatten)]
        args: commands::context::CreateArgs,
    },

    /// Replace fields of an entry; others are kept. [requires --yes]
    Update {
        /// Entry ID.
        id: String,

        #[command(flatten)]
        args: commands::context::UpdateArgs,
    },

    /// Delete an entry (it can be restored with revert). [requires --yes]
    Delete {
        /// Entry ID.
        id: String,

        /// Revision the change is based on.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        expected_revision: u64,
    },

    /// Show the revisions of one entry, newest first.
    Revisions {
        /// Entry ID.
        id: String,

        #[command(flatten)]
        paging: commands::context::Paging,
    },

    /// Make an earlier revision's content the newest revision. [requires --yes]
    Revert {
        /// Entry ID.
        id: String,

        /// Revision whose content to restore.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        to_revision: u64,

        /// Revision the change is based on.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        expected_revision: u64,
    },
}

#[derive(Subcommand)]
enum ProfilesCmd {
    /// List all configured profiles.
    ///
    /// `--label` filters the table. Repeat the flag or pass a comma-separated
    /// list. A profile is shown when it has any of the given labels.
    List {
        /// Only show profiles that have any of these labels.
        ///
        /// Repeat the flag (`--label prod --label eu`) or pass a comma-separated
        /// list (`--label prod,eu`). A profile matches when it has at least one
        /// of the labels. Matching is exact after surrounding whitespace is trimmed.
        #[arg(long = "label", value_name = "LABEL")]
        label: Vec<String>,
    },
    /// Add or reconfigure a profile.
    ///
    /// Values supplied via flags/env are never prompted for. On a terminal,
    /// missing values are prompted interactively. Without a terminal (or when
    /// both an API key and a region/URL are supplied), nothing is prompted:
    /// missing required values are errors, and existing profiles are only
    /// overwritten with --force.
    #[command(after_help = "\
Examples:
  cx profiles add                                        # fully interactive
  cx profiles add prod --region eu2                      # region answered, rest prompted
  cx profiles add --oauth --region eu2                   # straight to browser login
  cx profiles add --url https://myteam.app.eu2.coralogix.com --api-key $KEY
  cx profiles add prod --region eu2 --label prod --label eu
  CX_API_KEY=$KEY cx profiles add --region us1 --force   # non-interactive overwrite")]
    Add {
        /// Profile name to configure (prompted if not provided; defaults to
        /// "default" when running non-interactively).
        #[arg(add = ArgValueCompleter::new(complete_profile_names))]
        name: Option<String>,
        /// Profile name to configure (alternative to the positional NAME).
        /// Named --name to stay clear of the global --profile selector.
        #[arg(long = "name", conflicts_with = "name", value_name = "NAME")]
        name_flag: Option<String>,
        /// Coralogix URL to derive the region from (e.g. your browser URL).
        /// Unrecognized URLs are used as a custom API endpoint (BYOC / private link).
        #[arg(long, conflicts_with = "region")]
        url: Option<String>,
        /// Region short-name (us1, us2, us3, eu1, eu2, ap1, ap2, ap3). Alternative to --url.
        #[arg(long)]
        region: Option<String>,
        /// API key (Team Key or Personal Key). Also read from CX_API_KEY.
        #[arg(long, env = "CX_API_KEY", hide_env_values = true, value_name = "KEY")]
        api_key: Option<String>,
        /// Use OAuth browser login, skipping the auth-method prompt. Takes
        /// precedence over --api-key / CX_API_KEY. Prints the sign-in URL, so
        /// it also works without a terminal (requires --url or --region there).
        #[arg(long)]
        oauth: bool,
        /// No Coralogix account yet? Sign up in the browser instead of signing
        /// in (implies --oauth). Waits up to 30 minutes for email confirmation.
        #[arg(long)]
        signup: bool,
        /// Overwrite an existing profile without prompting.
        #[arg(long)]
        force: bool,
        /// Set this profile as the default without prompting.
        #[arg(long)]
        set_default: bool,
        /// When creating the first profile, disable the Olly AI assistant
        /// (`cx olly`). Olly is enabled by default; this opts out. Only
        /// affects first-profile setup, where the global Olly setting is
        /// written. No prompt either way.
        #[arg(long)]
        disable_olly: bool,
        /// Labels for this profile, such as `prod` or `eu`.
        ///
        /// Repeat the flag or pass a comma-separated list (`--label prod,eu`).
        /// Whitespace is trimmed; empty values and duplicates are dropped.
        /// When reconfiguring, omit this flag to keep the profile's existing labels.
        #[arg(long = "label", value_name = "LABEL")]
        label: Vec<String>,
    },
    /// Sign an OAuth profile in again, keeping its settings.
    ///
    /// Opens the browser sign-in with the profile's team preselected and saves
    /// the new tokens only when the sign-in is for that same team. Region,
    /// credential storage, output format and labels are not changed. To change
    /// those, use `cx profiles add <name>`.
    Refresh {
        /// Profile name to sign in again.
        #[arg(add = ArgValueCompleter::new(complete_profile_names))]
        name: String,
    },
    /// Delete a profile and its stored credentials.
    Delete {
        /// Profile name to delete.
        #[arg(add = ArgValueCompleter::new(complete_profile_names))]
        name: String,
        /// Skip confirmation prompt.
        #[arg(long, short = 'f')]
        force: bool,
    },
    /// Set the default profile.
    SetDefault {
        /// Profile name to set as default.
        #[arg(add = ArgValueCompleter::new(complete_profile_names))]
        name: String,
    },
    /// Recreate OS-store credentials using this cx binary's Keychain backend.
    ///
    /// This is useful after switching between a Coralogix-signed installation
    /// and a Homebrew, Cargo, or other unsigned installation.
    #[cfg(target_os = "macos")]
    Migrate,
    /// Show or change a profile's labels without reconfiguring it.
    ///
    /// Credentials, region and settings are not touched.
    #[command(after_help = "\
Examples:
  cx profiles labels get team-a                        # show labels
  cx profiles labels add team-a --label kuku           # add one label
  cx profiles labels remove team-a --label staging     # remove one label
  cx profiles labels set team-a --label prod,eu        # replace all labels
  cx profiles labels clear team-a                      # remove every label")]
    Labels {
        #[command(subcommand)]
        cmd: ProfileLabelsCmd,
    },
}

/// `cx profiles labels <verb> <NAME>`: the profile name is the one positional;
/// labels always travel behind `--label`, the same flag as `cx profiles add`
/// and the global selector. Each verb owns its own `label` arg, so the global
/// `--label` is not propagated into it.
#[derive(Subcommand)]
enum ProfileLabelsCmd {
    /// Show a profile's labels.
    Get {
        /// Profile name.
        #[arg(add = ArgValueCompleter::new(complete_profile_names))]
        name: String,
    },
    /// Add labels. Labels already on the profile are kept.
    Add {
        /// Profile name.
        #[arg(add = ArgValueCompleter::new(complete_profile_names))]
        name: String,
        /// Labels to add. Repeat the flag or pass a comma-separated list.
        #[arg(long = "label", value_name = "LABEL", required = true)]
        label: Vec<String>,
    },
    /// Remove labels. Labels not on the profile are ignored.
    Remove {
        /// Profile name.
        #[arg(add = ArgValueCompleter::new(complete_profile_names))]
        name: String,
        /// Labels to remove. Repeat the flag or pass a comma-separated list.
        #[arg(long = "label", value_name = "LABEL", required = true)]
        label: Vec<String>,
    },
    /// Replace every label with the given list.
    Set {
        /// Profile name.
        #[arg(add = ArgValueCompleter::new(complete_profile_names))]
        name: String,
        /// The new labels. Repeat the flag or pass a comma-separated list.
        #[arg(long = "label", value_name = "LABEL", required = true)]
        label: Vec<String>,
    },
    /// Remove every label.
    Clear {
        /// Profile name.
        #[arg(add = ArgValueCompleter::new(complete_profile_names))]
        name: String,
    },
}

impl ProfileLabelsCmd {
    fn run(self) -> Result<()> {
        use commands::profiles::{run_label, LabelEdit};
        match self {
            Self::Get { name } => run_label(name, LabelEdit::default()),
            Self::Add { name, label } => run_label(
                name,
                LabelEdit {
                    add: label,
                    ..LabelEdit::default()
                },
            ),
            Self::Remove { name, label } => run_label(
                name,
                LabelEdit {
                    remove: label,
                    ..LabelEdit::default()
                },
            ),
            Self::Set { name, label } => run_label(
                name,
                LabelEdit {
                    set: label,
                    ..LabelEdit::default()
                },
            ),
            Self::Clear { name } => run_label(
                name,
                LabelEdit {
                    clear: true,
                    ..LabelEdit::default()
                },
            ),
        }
    }
}

#[derive(Subcommand)]
enum DeploymentsCmd {
    /// Send one CD event to the ops-events gateway on the ingress host.
    ///
    /// Flags win over the environment. Without flags, the service and
    /// environment come from OTEL_SERVICE_NAME / OTEL_RESOURCE_ATTRIBUTES, and
    /// the revision, repository, pipeline and run from GitHub Actions
    /// (GITHUB_*), GitLab CI (CI_*) or Azure Pipelines (BUILD_*). Values are
    /// checked locally with the gateway's rules before sending.
    ///
    /// Flags marked [experimental field], the systems argo_rollouts, flux and
    /// other, and --phase started (status RUNNING) need --experimental-fields:
    /// send them only when the new ops-events gateway runs in your region.
    ///
    /// The key in --send-key-file needs the OpsEvents preset
    /// (ops-events:AppendData); the profile's own key is not used. The ingress
    /// host comes from --ingress-url, else --region, else the profile's region.
    /// On gov and IBM domains, pass --ingress-url until their ops-events
    /// ingress host is confirmed.
    #[command(after_help = "\
Examples:
  cx deployments event --phase finished --status success --service payments-api \\
    --environment production --revision abc123 --system argocd --pipeline deploy-production \\
    --send-key-file ~/.cx/send.key
  cx deployments event --phase started --experimental-fields --release-id payments-2026.12.26-1 \\
    --step 1 --total-steps 4 --weight 25 --strategy canary --send-key-file ~/.cx/send.key
  cx deployments event --phase finished --status failure --message 'health check failed' \\
    --experimental-fields --dry-run")]
    Event(DeploymentEventCli),

    /// Shadow gate after a deploy: judge the new version (judge v1) and
    /// report what Olly would decide. Dry run only: it never blocks.
    ///
    /// Reads 1-minute span metrics (calls_total, duration_ms_bucket) of the
    /// new and the baseline version from the PromQL API with the key in
    /// --query-key-file, runs the deterministic checks (error rate, p95,
    /// throughput: one-sided Mann-Whitney U at 98 % plus effect floors), and
    /// writes "Olly would have blocked: ..." to $GITHUB_STEP_SUMMARY when it
    /// is set. With --send-key-file it sends one ops customEvent with
    /// gate.result (pass, fail or inconclusive) and dryRun = true.
    ///
    /// Exits 0 for every result. When the query API fails the result is
    /// inconclusive, never pass.
    #[command(after_help = "\
Examples:
  cx deployments gate --dry-run --service payments-api --environment production \\
    --new-version 2.4.1 --deployed-at now --max-wait 15m \\
    --query-key-file ~/.cx/query.key --send-key-file ~/.cx/send.key --region eu2
  cx deployments gate --dry-run --service s --environment e --input fixture-input.json")]
    Gate(DeploymentGateCli),
}

#[derive(clap::Args)]
struct DeploymentGateCli {
    #[command(flatten)]
    gate: commands::deployments::gate::GateArgs,
}

#[derive(clap::Args)]
struct DeploymentEventCli {
    #[command(flatten)]
    event: commands::deployments::event::EventArgs,

    /// File with a Send-Your-Data key with the OpsEvents preset
    /// (ops-events:AppendData), for example from
    /// `cx iam api-keys ensure --preset OpsEvents --value-file <path>`.
    /// Keys with other presets get 403.
    #[arg(long, env = "CX_SEND_KEY_FILE")]
    send_key_file: Option<PathBuf>,

    /// Ingress base URL, such as https://ingress.eu2.coralogix.com. Needed for
    /// a domain without an `api.` host (BYOC, private link). On gov and IBM
    /// domains pass it too until their ops-events ingress host is confirmed.
    #[arg(long)]
    ingress_url: Option<String>,

    /// Print the JSON body and send nothing.
    #[arg(long)]
    dry_run: bool,
}

#[derive(Subcommand)]
enum DocsCmd {
    /// Search official Coralogix docs by title or path.
    #[command(after_help = "\
Examples:
  cx docs search \"explore spans\" --limit 5
  cx docs search \"OpenTelemetry traces\"")]
    Search {
        /// Search text (short keywords work best).
        query: String,

        /// Maximum number of results (1–20).
        #[arg(long, default_value_t = 5)]
        limit: u32,
    },

    /// Fetch one Coralogix docs page as markdown.
    #[command(after_help = "\
Example:
  cx docs fetch user-guides/data_exploration/spans.md")]
    Fetch {
        /// Path suffix from `cx docs search` (not a full URL).
        suffix: String,
    },
}

#[derive(Subcommand)]
enum DataprimeCmd {
    /// List all available DataPrime commands and functions.
    List {
        /// Filter by type: commands, functions, or all.
        #[arg(long, default_value = "all")]
        filter: DataprimeFilter,

        /// Filter by name pattern (substring match).
        #[arg(long)]
        name: Option<String>,
    },

    /// Show detailed documentation for a command or function.
    Show {
        /// Name of the command or function.
        name: String,
    },

    /// Execute a raw DataPrime query. Either include a `source` command in the
    /// query itself or use `--source` to set the default source.
    #[command(after_help = "\
Examples:
  cx dataprime query 'source logs | filter $m.severity == ERROR'
  cx dataprime query --source logs 'filter $m.severity == ERROR'
  cx dataprime query --source spans 'filter $m.duration > 1000000' --start now-6h
  cx dataprime query 'source logs | groupby $l.subsystemname aggregate count()' --limit 50")]
    Query {
        /// DataPrime query string. Include a `source` command in the query
        /// or use --source to set the default source.
        query: String,

        /// Default source for the query (e.g. "logs", "spans"). Equivalent to
        /// starting the query with `source <value>`. Ignored if the query
        /// already contains an explicit `source` command.
        #[arg(long, short = 's')]
        source: Option<String>,

        /// Start time in ISO 8601 or relative format. e.g. "2024-01-01T00:00:00Z" or "now-1h"
        #[arg(long, default_value = "now-1h")]
        start: String,

        /// End time in ISO 8601 or relative format.
        #[arg(long, default_value = "now")]
        end: String,

        /// Maximum number of results.
        #[arg(long, default_value_t = 100)]
        limit: u32,

        /// Storage tier to search. Overrides the profile's default_tier setting.
        /// If neither is set, defaults to archive.
        #[arg(long)]
        tier: Option<Tier>,

        #[command(flatten)]
        query_options: commands::dataprime::QueryOptions,
    },
}

#[derive(Subcommand)]
enum OllyCmd {
    /// Send a message to the AI assistant.
    #[command(after_help = "\
Examples:
  cx olly ask \"What alerts fired today?\"
  cx olly ask \"Show me error logs\" --chat-id <uuid>
  cx olly ask \"Analyze this\" --model claude-balanced
  cx olly ask \"Find error logs that start with 'Cart Not Found' in the last 6 hours\" --agent-to-agent-mode
  cx olly ask \"Investigate the checkout latency\" --no-wait
  cx olly ask \"What is wrong in this screenshot?\" --file error.png --file requests.csv")]
    Ask {
        /// The message to send to the assistant.
        message: String,

        /// Continue an existing chat (omit to create a new chat).
        #[arg(long, value_parser = parse_chat_id)]
        chat_id: Option<String>,

        /// Model alias from `cx olly models` [default: chosen by Olly].
        #[arg(long)]
        model: Option<String>,

        /// How much reasoning the model applies [default: the model's own].
        /// `cx olly models` lists the efforts each model accepts.
        #[arg(long, value_parser = REASONING_EFFORTS)]
        reasoning_effort: Option<String>,

        /// Maximum seconds to wait for an Olly response.
        #[arg(long, default_value_t = 900)]
        timeout: u32,

        /// Attach a file to the message. Repeat the flag for several files.
        /// Types: PNG, JPEG, WebP, PDF, JSON, CSV, plain text (.txt) and
        /// Markdown (.md). Olly limits the number and size of files.
        #[arg(long = "file", value_name = "PATH")]
        files: Vec<std::path::PathBuf>,

        /// Return the chat and interaction IDs at once instead of waiting for
        /// the answer. Check on it with `cx olly interactions get`.
        #[arg(long, conflicts_with = "timeout")]
        no_wait: bool,

        /// Ask Olly as a sub-agent (agent-to-agent mode): shorter responses, no
        /// charts/tables, asks clarifying questions instead of guessing.
        /// Defaults to false (human-facing); pass this flag if you're an
        /// LLM/agent calling `cx` to opt into shorter, sub-agent-style responses.
        #[arg(long)]
        agent_to_agent_mode: bool,
    },

    /// Manage automations: prompts Olly runs on a schedule.
    #[command(after_help = "\
Automations need a personal API key or a logged-in profile. Team API keys
are not supported.

Examples:
  cx olly automations list
  cx olly automations create --title \"Daily errors\" --prompt \"Summarize new errors\" \\
      --model <alias> --start-at now+1h --every 1d --yes
  cx olly automations run <task-id> --yes
  cx olly automations runs <task-id>")]
    Automations {
        #[command(subcommand)]
        cmd: OllyAutomationsCmd,
    },

    /// Check on interactions (one question and its answer).
    Interactions {
        #[command(subcommand)]
        cmd: OllyInteractionsCmd,
    },

    /// Manage artifacts from assistant responses.
    Artifacts {
        #[command(subcommand)]
        cmd: OllyArtifactsCmd,
    },

    /// List, read and manage chats.
    Chats {
        #[command(subcommand)]
        cmd: OllyChatsCmd,
    },

    /// List the model aliases available in this region (the values to pass to `--model`).
    #[command(after_help = "\
Examples:
  cx olly models
  cx olly models -o json
  cx olly ask \"What alerts fired today?\" --model <alias>")]
    Models,

    /// Manage rules: instructions Olly follows in your chats, or in everyone's with --team.
    #[command(after_help = "\
Without --team the commands act on your personal rules. Personal rules need a
personal API key or a logged-in profile; a team API key gets a 403.
With --team they act on team rules, which apply to everyone on the team.
Changing team rules needs the olly-team-rules:Manage permission.

Examples:
  cx olly rules list
  cx olly rules list --team -o json
  cx olly rules create --rule \"Answer in English\" --yes
  cx olly rules disable <rule-id> --team --yes")]
    Rules {
        /// Act on team rules instead of your personal rules.
        #[arg(long, global = true)]
        team: bool,

        #[command(subcommand)]
        cmd: OllyRulesCmd,
    },

    /// Manage Olly's own skills: instructions Olly loads in your chats, or in everyone's with --team.
    #[command(after_help = "\
These are the skills Olly uses, stored in Olly. They are not the cx agent
skills for coding agents; for those see `cx skills install`.

Without --team the commands act on your personal skills. Personal skills need
a personal API key or a logged-in profile; a team API key gets a 403.
With --team they act on team skills, which every chat on the team can use.
Changing team skills needs the olly-team-skills:Manage permission.

`list` leaves out the content of the skills. To read one skill, use `get`.

Examples:
  cx olly skills list
  cx olly skills list --team -o json
  cx olly skills get <skill-id> --team
  cx olly skills create --name \"Checkout runbook\" --description \"Steps for checkout incidents\" --content-file runbook.md --yes
  cx olly skills disable <skill-id> --team --yes")]
    Skills {
        /// Act on team skills instead of your personal skills.
        #[arg(long, global = true)]
        team: bool,

        #[command(subcommand)]
        cmd: OllySkillsCmd,
    },
}

#[derive(Subcommand)]
enum OllyChatsCmd {
    /// List chats, most recently active first.
    #[command(after_help = "\
Examples:
  cx olly chats list
  cx olly chats list --type ai_connector --limit 10
  cx olly chats list --limit 50 --offset 50
  cx olly chats list --metadata '{\"automation_id\":\"<id>\"}' -o json")]
    List {
        /// Only chats of this type. Chats created by `cx olly ask` are `ai_connector`.
        #[arg(long = "type", value_parser = [
            "web", "api", "slack", "teams", "query_assistant", "ai_connector", "cases", "scheduled",
        ])]
        chat_type: Option<String>,

        /// Only chats whose metadata contains this JSON object.
        #[arg(long, value_name = "JSON", value_parser = parse_json_object)]
        metadata: Option<String>,

        /// Maximum number of chats to return.
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=10000))]
        limit: u32,

        /// Number of chats to skip, for paging.
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },

    /// Show a chat with its messages.
    #[command(after_help = "\
Examples:
  cx olly chats get <chat-id>
  cx olly chats get <chat-id> -o json")]
    Get {
        /// Chat ID (from `cx olly chats list` or the output of `cx olly ask`).
        #[arg(value_parser = parse_chat_id)]
        chat_id: String,
    },

    /// Change a chat's title [requires --yes].
    #[command(after_help = "\
Examples:
  cx olly chats rename <chat-id> \"Checkout latency investigation\" --yes")]
    Rename {
        /// Chat ID.
        #[arg(value_parser = parse_chat_id)]
        chat_id: String,

        /// The new title.
        title: String,
    },

    /// Delete a chat with its interactions, artifacts and uploaded files [requires --yes].
    #[command(after_help = "\
Only the chat's owner can delete it.

Examples:
  cx olly chats delete <chat-id> --yes")]
    Delete {
        /// Chat ID.
        #[arg(value_parser = parse_chat_id)]
        chat_id: String,
    },

    /// Change who can see a chat [requires --yes].
    #[command(after_help = "\
Examples:
  cx olly chats share <chat-id> --with org --yes
  cx olly chats share <chat-id> --with private --yes
  cx olly chats share <chat-id> --with entities --entity-id <id> --entity-id <id> --yes")]
    Share {
        /// Chat ID.
        #[arg(value_parser = parse_chat_id)]
        chat_id: String,

        /// Who can see the chat: `private` (only you), `org` (the whole
        /// organization) or `entities` (the IDs given with --entity-id).
        #[arg(long, value_parser = ["private", "org", "entities"])]
        with: String,

        /// An entity to share with (repeatable). Replaces the chat's current
        /// list, so pass everyone who should keep access. Required with
        /// `--with entities`, not allowed otherwise.
        #[arg(long, value_name = "ID", required_if_eq("with", "entities"))]
        entity_id: Vec<String>,
    },

    /// Stop an answer that is still running. Runs without a confirmation prompt.
    #[command(after_help = "\
Find the chat with `cx olly chats list`, then the running interaction (status
`in_progress`) under `interactions` in `cx olly chats get <chat-id> -o json`.
Stopping an answer that has already finished fails with the API's message.

Examples:
  cx olly chats stop <chat-id> <interaction-id>")]
    Stop {
        /// Chat ID.
        #[arg(value_parser = parse_chat_id)]
        chat_id: String,

        /// The interaction (one question and its answer) to stop.
        #[arg(value_parser = parse_olly_id)]
        interaction_id: String,
    },
}

/// Chat IDs go into the URL path, so reject anything but a UUID before the
/// request: an empty ID would hit the chat list, `models` the model list.
fn parse_chat_id(raw: &str) -> Result<String, String> {
    match uuid::Uuid::parse_str(raw) {
        Ok(id) => Ok(id.hyphenated().to_string()),
        Err(_) => Err("not a chat ID. Chat IDs are UUIDs; see `cx olly chats list`".to_string()),
    }
}

/// Interaction and artifact IDs go into the URL path too, so the same rule
/// applies: `..` or a `/` in one would send the request to another endpoint.
fn parse_olly_id(raw: &str) -> Result<String, String> {
    match uuid::Uuid::parse_str(raw) {
        Ok(id) => Ok(id.hyphenated().to_string()),
        Err(_) => Err("not a valid ID. Interaction and artifact IDs are UUIDs".to_string()),
    }
}

/// Accept a flag value only when it is a JSON object, so a typo fails before
/// any request is sent.
fn parse_json_object(raw: &str) -> Result<String, String> {
    match serde_json::from_str::<serde_json::Value>(raw) {
        Ok(serde_json::Value::Object(_)) => Ok(raw.to_string()),
        Ok(_) => Err("must be a JSON object, for example '{\"key\":\"value\"}'".to_string()),
        Err(e) => Err(format!("invalid JSON: {e}")),
    }
}

#[derive(Subcommand)]
enum OllyRulesCmd {
    /// List rules.
    #[command(after_help = "\
Disabled team rules are listed only for callers with olly-team-rules:Manage.
The table cuts long rule text; -o json has the full text.

Examples:
  cx olly rules list
  cx olly rules list --team
  cx olly rules list -o json")]
    List,

    /// Show one rule with its full text.
    #[command(after_help = "\
Examples:
  cx olly rules get <rule-id>
  cx olly rules get <rule-id> --team -o json")]
    Get {
        /// Rule ID (from `cx olly rules list`).
        #[arg(value_parser = parse_rule_id)]
        rule_id: String,
    },

    /// Create a rule [requires --yes].
    #[command(after_help = "\
Olly checks the text and rejects prompt injection and foul language (422).

Examples:
  cx olly rules create --rule \"Answer in English\" --yes
  cx olly rules create --rule \"Always link the runbook\" --team --yes
  cat rule.txt | cx olly rules create --rule - --yes")]
    Create {
        /// The rule text. Pass `-` to read it from stdin.
        #[arg(long, value_name = "TEXT", allow_hyphen_values = true)]
        rule: String,
    },

    /// Replace a rule's text [requires --yes].
    #[command(after_help = "\
Examples:
  cx olly rules update <rule-id> --rule \"Answer in English, briefly\" --yes
  cat rule.txt | cx olly rules update <rule-id> --rule - --team --yes")]
    Update {
        /// Rule ID.
        #[arg(value_parser = parse_rule_id)]
        rule_id: String,

        /// The new rule text. Pass `-` to read it from stdin.
        #[arg(long, value_name = "TEXT", allow_hyphen_values = true)]
        rule: String,
    },

    /// Turn a rule on [requires --yes].
    #[command(after_help = "\
Examples:
  cx olly rules enable <rule-id> --yes
  cx olly rules enable <rule-id> --team --yes")]
    Enable {
        /// Rule ID.
        #[arg(value_parser = parse_rule_id)]
        rule_id: String,
    },

    /// Turn a rule off without deleting it [requires --yes].
    #[command(after_help = "\
Examples:
  cx olly rules disable <rule-id> --yes
  cx olly rules disable <rule-id> --team --yes")]
    Disable {
        /// Rule ID.
        #[arg(value_parser = parse_rule_id)]
        rule_id: String,
    },

    /// Delete a rule [requires --yes].
    #[command(after_help = "\
Examples:
  cx olly rules delete <rule-id> --yes
  cx olly rules delete <rule-id> --team --yes")]
    Delete {
        /// Rule ID.
        #[arg(value_parser = parse_rule_id)]
        rule_id: String,
    },
}

/// Rule IDs are UUIDs. Checking here keeps a typo, or an empty value, from
/// reaching another endpoint as part of the URL path. The parser also accepts
/// the braced, `urn:uuid:` and unhyphenated forms, so the ID is rewritten to
/// the hyphenated form the API uses.
fn parse_rule_id(raw: &str) -> Result<String, String> {
    match uuid::Uuid::parse_str(raw) {
        Ok(id) => Ok(id.hyphenated().to_string()),
        Err(_) => Err("not a rule ID. Rule IDs are UUIDs; see `cx olly rules list`".to_string()),
    }
}

#[derive(Subcommand)]
enum OllySkillsCmd {
    /// List Olly skills.
    #[command(after_help = "\
The content is left out. To read one skill, use `cx olly skills get`. For the
content of every skill, add --include-content to -o json or -o toon. The table
never shows it, and cuts long descriptions. With -o toon, a list over the
configured size limit is written to a temp file and the path is printed.

Examples:
  cx olly skills list
  cx olly skills list --team
  cx olly skills list -o json
  cx olly skills list --team --include-content -o toon")]
    List {
        /// Add the full content of every skill (up to 40,960 characters each) to -o json and -o toon.
        #[arg(long)]
        include_content: bool,
    },

    /// Show one Olly skill with its full content.
    #[command(after_help = "\
Examples:
  cx olly skills get <skill-id>
  cx olly skills get <skill-id> --team -o json")]
    Get {
        /// Skill ID (from `cx olly skills list`).
        #[arg(value_parser = parse_skill_id)]
        skill_id: String,
    },

    /// Create an Olly skill [requires --yes].
    #[command(after_help = "\
The name has 1-64 characters (letters, digits, hyphens and spaces; no hyphen at
the start or end) and must not be the name of a built-in skill. The description
has 1-1,200 characters and the content 1-40,960. A user, and a team, can have
30 skills.
Olly checks the content and rejects prompt injection and foul language (422).

Examples:
  cx olly skills create --skill-file SKILL.md --yes
  cx olly skills create --skill-file SKILL.md --name \"Checkout runbook\" --team --yes
  cx olly skills create --name \"Checkout runbook\" --description \"Steps for checkout incidents\" --content-file runbook.md --yes
  cx olly skills create --name deploy-checks --description \"What to verify after a deploy\" --content-file deploy-checks.md --team --yes
  cat notes.md | cx olly skills create --name notes --description \"Team notes\" --content-file - --yes")]
    Create {
        /// Skill name: 1-64 letters, digits, hyphens and spaces. Replaces the name in --skill-file.
        #[arg(long, required_unless_present = "skill_file")]
        name: Option<String>,

        /// What the skill is for, 1-1,200 characters. Olly reads it to decide when to load the skill. Replaces the description in --skill-file.
        #[arg(long, value_name = "TEXT", required_unless_present = "skill_file")]
        description: Option<String>,

        /// File with the skill content, up to 40,960 characters. Pass `-` to read stdin. For a file with a frontmatter block, use --skill-file.
        #[arg(
            long,
            value_name = "PATH",
            required_unless_present = "skill_file",
            conflicts_with = "skill_file"
        )]
        content_file: Option<String>,

        /// An agent SKILL.md: the name and description come from its frontmatter, the content is the rest. Pass `-` to read stdin.
        #[arg(long, value_name = "PATH")]
        skill_file: Option<String>,

        /// Load the skill only when a message names it (`/<name>`), never by its description.
        #[arg(long)]
        manual: bool,
    },

    /// Change a skill's name, description, content or manual setting [requires --yes].
    #[command(
        group(ArgGroup::new("field").required(true).multiple(true).args(["name", "description", "content_file", "skill_file", "manual"])),
        after_help = "\
Pass at least one of --name, --description, --content-file, --skill-file and
--manual. The fields you leave out keep their value. --skill-file also changes
the name and description when its frontmatter has them. A team skill managed by
a Coralogix Extension can only be enabled, disabled or deleted.

Examples:
  cx olly skills update <skill-id> --description \"Steps for checkout and payment incidents\" --yes
  cx olly skills update <skill-id> --content-file deploy-checks.md --team --yes
  cat runbook.md | cx olly skills update <skill-id> --content-file - --yes
  cx olly skills update <skill-id> --skill-file SKILL.md --yes
  cx olly skills update <skill-id> --manual true --yes"
    )]
    Update {
        /// Skill ID (from `cx olly skills list`).
        #[arg(value_parser = parse_skill_id)]
        skill_id: String,

        /// New name: 1-64 letters, digits, hyphens and spaces.
        #[arg(long)]
        name: Option<String>,

        /// New description, 1-1,200 characters.
        #[arg(long, value_name = "TEXT")]
        description: Option<String>,

        /// File with the new content, up to 40,960 characters. Pass `-` to read stdin. For a file with a frontmatter block, use --skill-file.
        #[arg(long, value_name = "PATH", conflicts_with = "skill_file")]
        content_file: Option<String>,

        /// An agent SKILL.md with the new name, description and content. --name and --description replace the file's own. Pass `-` to read stdin.
        #[arg(long, value_name = "PATH")]
        skill_file: Option<String>,

        /// `true`: load the skill only when a message names it (`/<name>`). `false`: also by its description.
        #[arg(long)]
        manual: Option<bool>,
    },

    /// Turn a skill on [requires --yes].
    #[command(after_help = "\
Examples:
  cx olly skills enable <skill-id> --yes
  cx olly skills enable <skill-id> --team --yes")]
    Enable {
        /// Skill ID.
        #[arg(value_parser = parse_skill_id)]
        skill_id: String,
    },

    /// Turn a skill off without deleting it [requires --yes].
    #[command(after_help = "\
Examples:
  cx olly skills disable <skill-id> --yes
  cx olly skills disable <skill-id> --team --yes")]
    Disable {
        /// Skill ID.
        #[arg(value_parser = parse_skill_id)]
        skill_id: String,
    },

    /// Delete a skill [requires --yes].
    #[command(after_help = "\
Examples:
  cx olly skills delete <skill-id> --yes
  cx olly skills delete <skill-id> --team --yes")]
    Delete {
        /// Skill ID.
        #[arg(value_parser = parse_skill_id)]
        skill_id: String,
    },
}

/// Skill IDs are UUIDs; see [`parse_rule_id`].
fn parse_skill_id(raw: &str) -> Result<String, String> {
    match uuid::Uuid::parse_str(raw) {
        Ok(id) => Ok(id.hyphenated().to_string()),
        Err(_) => Err("not a skill ID. Skill IDs are UUIDs; see `cx olly skills list`".to_string()),
    }
}

#[derive(Subcommand)]
enum OllyInteractionsCmd {
    /// Show an interaction's status and, once Olly has produced one, the answer.
    #[command(after_help = "\
Statuses: in_progress, completed, error, stopped, timed_out.

Examples:
  cx olly interactions get <chat-id> <interaction-id>
  cx olly interactions get <chat-id> <interaction-id> -o json")]
    Get {
        /// Chat ID (printed by `cx olly ask`).
        #[arg(value_parser = parse_chat_id)]
        chat_id: String,

        /// Interaction ID (printed by `cx olly ask --no-wait`).
        #[arg(value_parser = parse_olly_id)]
        interaction_id: String,
    },
}

#[derive(Subcommand)]
enum OllyArtifactsCmd {
    /// List artifacts, newest first.
    #[command(after_help = "\
Examples:
  cx olly artifacts list
  cx olly artifacts list -o json
  cx olly artifacts list --chat-id <chat-id>
  cx olly artifacts list --type coralogix_metrics --start now-1d
  cx olly artifacts list --start 2026-01-01T00:00:00Z --end 2026-01-02T00:00:00Z
  cx olly artifacts list --limit 5 --offset 5
  cx olly artifacts list --chat-id <chat-id> --type sandbox_generated_file --limit 20 -o json")]
    List {
        /// Only artifacts from this chat.
        #[arg(long)]
        chat_id: Option<String>,

        /// Only artifacts of this type.
        #[arg(
            long = "type",
            value_name = "ARTIFACT_TYPE",
            value_parser = clap::builder::PossibleValuesParser::new(commands::olly::api::ARTIFACT_TYPES)
        )]
        artifact_type: Option<String>,

        /// Only artifacts created at or after this time (ISO 8601 or relative, e.g. now-1h).
        #[arg(long)]
        start: Option<String>,

        /// Only artifacts created at or before this time (ISO 8601 or relative).
        #[arg(long)]
        end: Option<String>,

        /// Maximum number of artifacts to return. The server returns 100 when unset.
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
        limit: Option<u32>,

        /// Number of artifacts to skip, for paging.
        #[arg(long)]
        offset: Option<u32>,
    },

    /// Get an artifact's download URL.
    #[command(after_help = "\
Examples:
  cx olly artifacts get <artifact-id>
  cx olly artifacts get <artifact-id> -o json")]
    Get {
        /// Artifact ID (UUID from the assistant's response).
        #[arg(value_parser = parse_olly_id)]
        artifact_id: String,
    },
}

const REASONING_EFFORTS: [&str; 6] = ["none", "minimal", "low", "medium", "high", "xhigh"];

#[derive(Subcommand)]
enum OllyAutomationsCmd {
    /// List your automations.
    #[command(after_help = "\
Examples:
  cx olly automations list
  cx olly automations list --kind watch_dashboard
  cx olly automations list --shared
  cx olly automations list --dashboard <dashboard-id> -o json")]
    List {
        /// Only tasks of this kind. Cannot be combined with --dashboard.
        #[arg(long, value_parser = ["standard", "watch_dashboard"], conflicts_with = "dashboard")]
        kind: Option<String>,

        /// List the tasks other users shared with you instead of your own.
        #[arg(long)]
        shared: bool,

        /// Only the tasks that watch this dashboard. Cannot be combined with --kind.
        #[arg(long, value_name = "ID", value_parser = commands::olly::parse_id)]
        dashboard: Option<String>,
    },

    /// Show one automation.
    #[command(after_help = "\
You can see a task when you own it or it is shared with you.

Examples:
  cx olly automations get <task-id>
  cx olly automations get <task-id> -o json > task.json")]
    Get {
        /// Task ID (from `cx olly automations list`).
        #[arg(value_parser = commands::olly::parse_id)]
        task_id: String,
    },

    /// Create an automation from flags or from a JSON file [requires --yes].
    #[command(after_help = "\
Flags cover a plain task. Use --from-file for a notification, a dashboard
watch, sharing or more than one fixed run time (`future_runs`): the file is
the API's create body, so the output of `get -o json` can be edited and
created again (give its `trigger` a new `next_run_at`).

--start-at (`trigger.next_run_at` in a file) must be in the future and at
most one month ahead. Without --every or --monthly the task runs once.

Example file (only title, prompt, model_choice and trigger are required):
  {
    \"title\": \"Checkout dashboard watch\",
    \"prompt\": \"Check the checkout dashboard for anomalies\",
    \"model_choice\": \"<alias>\",
    \"reasoning_effort\": \"medium\",
    \"trigger\": {
      \"type\": \"scheduled\",
      \"next_run_at\": \"<ISO-8601 time>\",
      \"interval_seconds\": 86400
    },
    \"enabled\": true,
    \"kind\": \"watch_dashboard\",
    \"metadata\": {\"dashboard_url\": \"https://<team>.app.coralogix.com/#/dashboards/<id>\"},
    \"notification\": {
      \"type\": \"on_condition\",
      \"condition\": \"error rate above 5%\",
      \"delivery\": \"notification_center\",
      \"connector_ids\": [\"<id from `cx notifications connectors recipients`>\"]
    },
    \"shared_options\": {\"shared_type\": \"entire_organization\"}
  }

The schedule is the `trigger`; `next_run_at` and the intervals as top-level
keys are no longer read. `interval_seconds` is a whole number of hours from
3600 to 604800; use `interval_months: 1` instead for monthly. A one-off task
(no interval) may add up to 5 more run times in `future_runs`, each 1 hour to
1 month after the one before. `kind` is `standard` (default, no
`metadata`) or `watch_dashboard`. `notification.type` is `every_run`,
`olly_judges` or `on_condition` (the only one with `condition`). `every_run`
takes no `delivery`; `olly_judges` and `on_condition` need it. `every_run` and
`notification_center` delivery take 1 to 5 email, Slack or Microsoft Teams
connectors in `connector_ids`; `case` delivery opens a Coralogix case instead
and needs `\"connector_ids\": []` and `case_priority_prompt` (how Olly picks
the case priority, P1 to P5). Olly shares a case task with the
whole organization.
A key the API does not read (a typo, for example) fails the command before
any request.

Examples:
  cx olly automations create --title \"Daily errors\" --prompt \"Summarize new errors\" \\
      --model <alias> --start-at now+1h --every 1d --yes
  cx olly automations create --title \"Deploy check\" --prompt \"Did the deploy raise errors?\" \\
      --model <alias> --start-at now+1d --yes
  cx olly automations create --from-file task.json --yes
  cat task.json | cx olly automations create --from-file - --yes")]
    Create {
        /// Path to a JSON file with the task (`-` reads stdin). Cannot be
        /// combined with the other flags.
        #[arg(long, value_name = "PATH", conflicts_with_all = [
            "title", "prompt", "model", "reasoning_effort", "start_at", "every", "monthly",
        ])]
        from_file: Option<String>,

        /// The task's title.
        #[arg(long, required_unless_present = "from_file")]
        title: Option<String>,

        /// The prompt Olly runs each time.
        #[arg(long, required_unless_present = "from_file")]
        prompt: Option<String>,

        /// Model alias from `cx olly models`.
        #[arg(long, required_unless_present = "from_file")]
        model: Option<String>,

        /// How much reasoning the model applies [default: medium].
        #[arg(long, value_parser = REASONING_EFFORTS)]
        reasoning_effort: Option<String>,

        /// First run: `now+1h`, `now+3d` or an ISO-8601 time with a timezone.
        #[arg(long, value_name = "TIME", required_unless_present = "from_file",
              value_parser = commands::olly::parse_start_at)]
        start_at: Option<String>,

        /// Repeat on this interval: whole hours from `1h` to `1w` (`6h`, `1d`).
        #[arg(long, value_name = "DURATION", conflicts_with = "monthly",
              value_parser = commands::olly::parse_every)]
        every: Option<u64>,

        /// Repeat every month.
        #[arg(long)]
        monthly: bool,
    },

    /// Change a task's title, prompt, model, reasoning effort or notification [requires --yes].
    #[command(
        group(clap::ArgGroup::new("change").required(true).multiple(true)
            .args(["from_file", "title", "prompt", "model", "reasoning_effort"])),
        after_help = "\
Only the fields you pass change. The notification can only be set from a
file; `\"notification\": null` stops notifications. A file may hold title,
prompt, model_choice, reasoning_effort and notification; any other key fails
the command. A notification is replaced whole, so give every key the new one
needs (`create --help` lists them); when `delivery` changes, drop the keys the
new delivery does not take. To change when the task runs, use `set-schedule`.

Example file:
  {
    \"notification\": {\"type\": \"every_run\", \"connector_ids\": [\"<connector-id>\"]}
  }

Examples:
  cx olly automations update <task-id> --title \"Daily error summary\" --yes
  cx olly automations update <task-id> --model <alias> --reasoning-effort high --yes
  cx olly automations update <task-id> --from-file changes.json --yes")]
    Update {
        /// Task ID.
        #[arg(value_parser = commands::olly::parse_id)]
        task_id: String,

        /// Path to a JSON file with the fields to change (`-` reads stdin).
        /// Cannot be combined with the other flags.
        #[arg(long, value_name = "PATH", conflicts_with_all = [
            "title", "prompt", "model", "reasoning_effort",
        ])]
        from_file: Option<String>,

        /// The new title.
        #[arg(long)]
        title: Option<String>,

        /// The new prompt.
        #[arg(long)]
        prompt: Option<String>,

        /// The new model alias, from `cx olly models`.
        #[arg(long)]
        model: Option<String>,

        /// The new reasoning effort.
        #[arg(long, value_parser = REASONING_EFFORTS)]
        reasoning_effort: Option<String>,
    },

    /// Change when a task runs [requires --yes].
    #[command(after_help = "\
This replaces the whole schedule, so a one-off task's `future_runs` are
cleared. --start-at must be in the future and at most one month ahead.
Without --every or --monthly the task becomes a one-off. A disabled
task is turned on, as the API does; run `disable` afterwards to keep it
paused.

Examples:
  cx olly automations set-schedule <task-id> --start-at now+1h --every 6h --yes
  cx olly automations set-schedule <task-id> --start-at now+1d --monthly --yes
  cx olly automations set-schedule <task-id> --start-at now+2d --yes")]
    SetSchedule {
        /// Task ID.
        #[arg(value_parser = commands::olly::parse_id)]
        task_id: String,

        /// First run: `now+1h`, `now+3d` or an ISO-8601 time with a timezone.
        /// At most one month ahead.
        #[arg(long, value_name = "TIME", value_parser = commands::olly::parse_start_at)]
        start_at: String,

        /// Repeat on this interval: whole hours from `1h` to `1w` (`6h`, `1d`).
        #[arg(long, value_name = "DURATION", conflicts_with = "monthly",
              value_parser = commands::olly::parse_every)]
        every: Option<u64>,

        /// Repeat every month.
        #[arg(long)]
        monthly: bool,
    },

    /// Turn a task's schedule back on [requires --yes].
    #[command(after_help = "\
The task keeps its schedule, including a one-off task's `future_runs`. Run
times that passed while the task was disabled are skipped, not run late: the
task moves to its next run time that is still ahead. A one-off task with no
run time left cannot be enabled; give it a new time with `set-schedule`, which
also enables it.

Examples:
  cx olly automations enable <task-id> --yes")]
    Enable {
        /// Task ID.
        #[arg(value_parser = commands::olly::parse_id)]
        task_id: String,
    },

    /// Pause a task: it keeps its schedule but does not run [requires --yes].
    #[command(after_help = "\
The task keeps its schedule, including a one-off task's `future_runs`.

Examples:
  cx olly automations disable <task-id> --yes")]
    Disable {
        /// Task ID.
        #[arg(value_parser = commands::olly::parse_id)]
        task_id: String,
    },

    /// Change who can see a task, its run history and its run chats [requires --yes].
    #[command(after_help = "\
An entity ID is a user's `user_id` from `cx iam users search` (300 per page;
add --page-token 300, 600 and so on for more), not a team group's ID.

Examples:
  cx olly automations share <task-id> --with org --yes
  cx olly automations share <task-id> --with private --yes
  cx olly automations share <task-id> --with entities --entity-id <id> --entity-id <id> --yes")]
    Share {
        /// Task ID.
        #[arg(value_parser = commands::olly::parse_id)]
        task_id: String,

        /// Who can see the task: only you, the whole organization, or the
        /// entities named with --entity-id.
        #[arg(long, value_parser = ["private", "org", "entities"])]
        with: String,

        /// An entity to share with (repeatable). Required with `--with entities`,
        /// not allowed otherwise.
        #[arg(long, value_name = "ID", required_if_eq("with", "entities"))]
        entity_id: Vec<String>,
    },

    /// Delete an automation [requires --yes].
    #[command(after_help = "\
Only the task's owner can delete it.

Examples:
  cx olly automations delete <task-id> --yes")]
    Delete {
        /// Task ID.
        #[arg(value_parser = commands::olly::parse_id)]
        task_id: String,
    },

    /// Run a task now, without waiting for its schedule [requires --yes].
    #[command(after_help = "\
The run starts in the background and sends the task's notifications like a
scheduled run. Follow it with `runs`, which shows its status and chat ID.

Examples:
  cx olly automations run <task-id> --yes
  cx olly automations runs <task-id>")]
    Run {
        /// Task ID.
        #[arg(value_parser = commands::olly::parse_id)]
        task_id: String,
    },

    /// Show a task's run history, newest first.
    #[command(after_help = "\
Each run has a status (pending, running, succeeded, failed, stopped), and a
failed run has an error reason. Read a run's answer with its chat ID.

Examples:
  cx olly automations runs <task-id>
  cx olly automations runs <task-id> -o json
  cx olly chats get <chat-id>
  cx olly ask \"Summarize this run\" --chat-id <chat-id>")]
    Runs {
        /// Task ID.
        #[arg(value_parser = commands::olly::parse_id)]
        task_id: String,
    },
}

#[derive(Subcommand)]
enum MetricsCmd {
    /// Execute a PromQL instant query.
    #[command(after_help = "\
Examples:
  cx metrics query 'up'
  cx metrics query 'rate(http_requests_total[5m])' --time 2026-03-21T00:00:00Z")]
    Query {
        /// PromQL expression. e.g. 'up' or 'rate(http_requests_total[5m])'
        expr: String,

        /// Evaluation timestamp (Unix timestamp or RFC3339). Defaults to now.
        #[arg(long)]
        time: Option<String>,

        #[command(flatten)]
        visualize: VisualizeFlags,
    },

    /// Execute a PromQL range query.
    #[command(after_help = "\
Examples:
  cx metrics query-range 'rate(http_requests_total[5m])'
  cx metrics query-range 'sum by (service) (rate(http_requests_total[5m]))' --start now-6h --step 30s")]
    QueryRange {
        /// PromQL expression. e.g. 'rate(http_requests_total[5m])'
        expr: String,

        /// Start time (Unix timestamp or RFC3339).
        #[arg(long, default_value = "now-1h")]
        start: String,

        /// End time (Unix timestamp or RFC3339).
        #[arg(long, default_value = "now")]
        end: String,

        /// Query resolution step. e.g. "1m", "30s". Default 1m; without --step, -o visualize picks one for the range.
        #[arg(long)]
        step: Option<String>,

        #[command(flatten)]
        visualize: VisualizeFlags,
    },

    /// Search available metric names.
    #[command(after_help = "\
Examples:
  cx metrics search --name 'http_*'
  cx metrics search --description \"request error rate\"")]
    Search {
        /// Filter by metric name using a substring or wildcard pattern (* matches any sequence).
        #[arg(long, conflicts_with = "description")]
        name: Option<String>,

        /// Filter by description (semantic search using embeddings).
        #[arg(long, conflicts_with = "name")]
        description: Option<String>,
    },

    /// Retrieve all label names for a specific metric.
    GetLabels {
        /// Metric name to retrieve labels for. e.g. 'http_requests_total'
        metric: String,
    },
}

#[derive(Subcommand)]
enum DashboardsCmd {
    /// List all dashboards in the catalog.
    #[command(after_help = "\
Examples:
  cx dashboards catalog
  cx dashboards catalog -o json")]
    Catalog,
    /// Get a single dashboard by ID.
    Get {
        /// Dashboard ID.
        dashboard_id: String,

        /// Draw only the widget with this title (not case-sensitive). Needs -o visualize.
        #[arg(long, help_heading = "Visualize Options")]
        widget: Option<String>,

        #[command(flatten)]
        range: VisualizeRange,

        #[command(flatten)]
        visualize: VisualizeFlags,
    },
    /// Create a new dashboard from a JSON definition file [requires --yes].
    #[command(after_help = "\
Examples:
  cx dashboards create --from-file dashboard.json
  cx dashboards create --from-file dashboard.json --folder <folder-id>
  cat dashboard.json | cx dashboards create")]
    Create {
        /// Path to a JSON file with the dashboard definition. Use '-' for stdin.
        /// Accepts a bare dashboard document or a `{"dashboard": {...}}` wrapper.
        /// The `requestId` envelope field is generated automatically.
        /// Add colorOverrides only for explicitly requested series colors.
        /// See `cx dashboards --help` for an example.
        #[arg(long, default_value = "-")]
        from_file: String,

        /// Optional folder ID to place the dashboard in. Look up with
        /// `cx dashboards folders list`.
        #[arg(long)]
        folder: Option<String>,
    },
    /// Replace an existing dashboard with an updated JSON definition [requires --yes].
    #[command(after_help = "\
Examples:
  cx dashboards get <id> -o json > dash.json
  # edit dash.json...
  cx dashboards replace --from-file dash.json
  cat dash.json | cx dashboards replace")]
    Replace {
        /// Path to a JSON file with the updated dashboard definition. Use '-' for stdin.
        /// The JSON must include the dashboard `id` field. Accepts a bare dashboard
        /// document or a `{"dashboard": {...}}` wrapper. The `requestId` envelope field
        /// is generated automatically.
        /// Edit colorOverrides only for explicitly requested series colors. Preserve other entries.
        /// See `cx dashboards --help` for an example.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Validate a dashboard definition without persisting it (CheckDashboard).
    ///
    /// Read-only. Exits non-zero if any error-severity issue is found (CI gate).
    /// In multi-profile fan-out, any profile returning error-severity issues
    /// causes a non-zero exit, even if other profiles are clean.
    #[command(after_help = "\
Examples:
  cx dashboards check --from-file dash.json
  cx dashboards check --from-file -            # read from stdin
  cx dashboards check 01234abcd                 # validate a stored dashboard by id
  cx -p prod -p staging dashboards check 01234abcd   # multi-profile")]
    Check {
        /// Path to a JSON file with the dashboard definition. Use '-' for stdin.
        /// Accepts a bare dashboard document or a `{"dashboard": {...}}` wrapper.
        /// Mutually exclusive with <DASHBOARD_ID>.
        /// Add colorOverrides only for explicitly requested series colors.
        /// See `cx dashboards --help` for an example.
        #[arg(long, conflicts_with = "dashboard_id")]
        from_file: Option<String>,

        /// Validate an existing dashboard by id. Mutually exclusive with --from-file.
        #[arg(conflicts_with = "from_file")]
        dashboard_id: Option<String>,
    },
    /// Delete a dashboard [requires --yes].
    Delete {
        /// Dashboard ID.
        dashboard_id: String,
    },
    /// Search dashboards semantically by description.
    #[command(after_help = "\
Examples:
  cx dashboards search \"kubernetes pod memory\"
  cx dashboards search \"latency over time\" --limit 5")]
    Search {
        /// Natural-language description to search for.
        description: String,

        /// Maximum number of results to return.
        #[arg(long, default_value_t = 10)]
        limit: u32,
    },

    /// Search dashboard queries by field reference or description.
    #[command(after_help = "\
Examples:
  cx dashboards query-search --field \"$d.http.status\"
  cx dashboards query-search --description \"http error rate\"
  cx dashboards query-search --description \"cpu usage\" --limit 5")]
    QuerySearch {
        /// Find queries that reference a specific field path.
        #[arg(long, conflicts_with = "description")]
        field: Option<String>,

        /// Find queries matching a natural-language description.
        #[arg(long, conflicts_with = "field")]
        description: Option<String>,

        /// Maximum number of results to return.
        #[arg(long, default_value_t = 10)]
        limit: u32,
    },

    /// Manage dashboard folders.
    Folders {
        #[command(subcommand)]
        cmd: FoldersCmd,
    },
}

#[derive(Subcommand)]
enum FoldersCmd {
    /// List all dashboard folders.
    #[command(after_help = "\
Examples:
  cx dashboards folders list
  cx dashboards folders list -o json")]
    List,
    /// Create a new dashboard folder [requires --yes].
    #[command(after_help = "\
Examples:
  cx dashboards folders create --name \"My Service\"
  cx dashboards folders create --name \"Sub-folder\" --parent-id <folder-id>")]
    Create {
        /// Folder name (required, must be unique within its parent).
        #[arg(long)]
        name: String,

        /// Optional parent folder ID. Omit to create a top-level folder.
        #[arg(long)]
        parent_id: Option<String>,
    },
    /// Delete a dashboard folder [requires --yes].
    Delete {
        /// Folder ID.
        id: String,
    },
}

#[derive(Subcommand)]
enum AlertsCmd {
    /// List all alerts.
    #[command(after_help = "\
Examples:
  cx alerts list
  cx alerts list --name \"payment\"")]
    List {
        /// Filter by name (case-insensitive substring match).
        #[arg(long)]
        name: Option<String>,
    },
    /// Get a single alert definition by ID.
    Get {
        /// Alert definition ID or alert version ID (UUID). The alert definition ID is tried
        /// first; if not found, the ID is retried as an alert version ID.
        alert_id: String,

        #[command(flatten)]
        range: VisualizeRange,

        #[command(flatten)]
        visualize: VisualizeFlags,
    },
    /// Create an alert from a JSON definition file [requires --yes].
    #[command(after_help = "\
Examples:
  cx alerts create --from-file alert.json
  cat alert.json | cx alerts create")]
    Create {
        /// Path to JSON file with the alert definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Delete an alert [requires --yes].
    Delete {
        /// Alert definition ID (UUID).
        alert_id: String,
    },
    /// Enable an alert [requires --yes].
    Enable {
        /// Alert definition ID (UUID).
        alert_id: String,
    },
    /// Disable an alert [requires --yes].
    Disable {
        /// Alert definition ID (UUID).
        alert_id: String,
    },
    /// List alert events (trigger instances).
    #[command(after_help = "\
Examples:
  cx alerts events
  cx alerts events --alert-version-id <version-id>
  cx alerts events --alert-version-id <version-id> --start now-24h")]
    Events {
        /// Filter by alert version ID. Repeat to include multiple alert versions.
        #[arg(long)]
        alert_version_id: Vec<String>,

        /// Start time filter (ISO 8601 or relative).
        #[arg(long)]
        start: Option<String>,

        /// End time filter (ISO 8601 or relative).
        #[arg(long)]
        end: Option<String>,
    },
    /// Get alert event statistics.
    EventStats,
    /// Manage alert suppression rules.
    #[command(after_help = "\
Examples:
  cx alerts suppression-rules list
  cx alerts suppression-rules get <rule-id>
  cx alerts suppression-rules create --from-file rule.json
  cx alerts suppression-rules update --from-file rule.json
  cx alerts suppression-rules delete <rule-id>

Rule IDs:
  Rules carry two IDs. 'uniqueIdentifier' is the rule's own, stable ID and is
  what get/update/delete and console links take. 'id' is the rule *version* ID
  and changes on every update - it is not addressable. Use the ID column of
  `list`, or the 'uniqueIdentifier' field in -o json output.

Request bodies:
  create/update take the rule wrapped in an 'alertSchedulerRule' object, and
  update must identify the rule by 'uniqueIdentifier':

  {\"alertSchedulerRule\": {\"uniqueIdentifier\": \"<rule-id>\", \"name\": \"...\", ...}}")]
    SuppressionRules {
        #[command(subcommand)]
        cmd: SuppressionRulesCmd,
    },
}

#[derive(Subcommand)]
enum CasesCmd {
    /// Create a case manually.
    #[command(after_help = "\
A manually created case is not linked to any alert or other indicator. The Cases
service never updates, resolves, or reopens it on its own: you own its whole
lifecycle (acknowledge, assign, resolve, close). The description is the only
context the case carries, so put the evidence there - what is wrong, impact,
time window, links to queries or dashboards.

Labels feed filtering, category derivation, and notification routing
(routing.* labels).

Examples:
  cx cases create --title \"Payments latency\" --priority P2 \\
    --description \"p99 latency on payments-api up 3x since 10:00 UTC.\"
  cx cases create --title \"Suspicious logins\" --priority P1 \\
    --description \"...\" --case-label routing.team=security --assignee alice@example.com")]
    Create {
        /// Case title.
        #[arg(long)]
        title: String,
        /// Case description - the only context a manual case carries.
        #[arg(long)]
        description: String,
        /// Priority (P1, P2, P3, P4, P5).
        #[arg(long)]
        priority: String,
        /// Case label as key=value (repeatable). Not `--label`, which selects
        /// profiles for fan-out.
        #[arg(long = "case-label", value_name = "KEY=VALUE")]
        labels: Vec<String>,
        /// Assignee - an email address (resolved via the team-members
        /// directory) or a raw user ID.
        #[arg(long)]
        assignee: Option<String>,
        /// Initial status: ACTIVE (default) or ACKNOWLEDGED.
        #[arg(long)]
        status: Option<String>,
    },
    /// Get a single case by ID.
    Get {
        /// Case ID (UUID or readable ID, e.g. CASE-123).
        id: String,

        #[command(flatten)]
        visualize: VisualizeFlags,
    },
    /// Show a case's console deep links: the case page, and per alert indicator
    /// the alert definition and a drilldown into its logs, metric, RUM, SLO or
    /// tracing view.
    DeepLinks {
        /// Case ID (UUID or readable ID, e.g. CASE-123).
        id: String,
    },
    /// Update mutable fields on a case.
    #[command(after_help = "\
--description replaces the whole description; nothing is appended. Pass the
complete new text (at most 10,000 characters). Short follow-ups belong in
`cx cases comment`.

Examples:
  cx cases update CASE-123 --title \"Payments latency (EU only)\"
  cx cases update CASE-123 --description \"p99 up 3x since 10:00 UTC. Root cause: deploy v4.12, rolled back 11:05 UTC.\"")]
    Update {
        /// Case ID (UUID or readable ID, e.g. CASE-123).
        id: String,
        /// New case title.
        #[arg(long)]
        title: Option<String>,
        /// Resolution reason.
        #[arg(long)]
        resolution_reason: Option<String>,
        /// New case description. Replaces the whole description.
        #[arg(long)]
        description: Option<String>,
    },
    /// Add a comment to a case.
    Comment {
        /// Case ID (UUID or readable ID, e.g. CASE-123).
        id: String,
        /// Comment text to add to the case.
        #[arg(long)]
        text: String,
    },
    /// Assign a case to a user.
    Assign {
        /// Case ID (UUID or readable ID, e.g. CASE-123).
        id: String,
        /// User to assign the case to — accepts an email address (resolved via
        /// the team-members directory) or a raw user ID.
        #[arg(long)]
        user: String,
    },
    /// Remove the assignee from a case.
    Unassign {
        /// Case ID (UUID or readable ID, e.g. CASE-123).
        id: String,
    },
    /// Acknowledge a case.
    Acknowledge {
        /// Case ID (UUID or readable ID, e.g. CASE-123).
        id: String,
    },
    /// Remove the acknowledgment from a case.
    Unacknowledge {
        /// Case ID (UUID or readable ID, e.g. CASE-123).
        id: String,
    },
    /// Resolve a case [irreversible — requires confirmation; pass --yes to skip prompts].
    Resolve {
        /// Case ID (UUID or readable ID, e.g. CASE-123).
        id: String,
        /// Resolution reason (required unless --no-reason is passed; prompted if
        /// omitted in an interactive terminal).
        #[arg(long, conflicts_with = "no_reason")]
        reason: Option<String>,
        /// Resolve without a reason. Use only when a reason genuinely does not
        /// apply — an empty resolution loses the audit trail.
        #[arg(long)]
        no_reason: bool,
    },
    /// Close a case.
    Close {
        /// Case ID (UUID or readable ID, e.g. CASE-123).
        id: String,
    },
    /// Override a case's computed priority.
    SetPriority {
        /// Case ID (UUID or readable ID, e.g. CASE-123).
        id: String,
        /// Priority to set (e.g. P1, P2, P3, P4, P5).
        #[arg(long)]
        priority: String,
    },
    /// Clear a previously set priority override.
    ClearPriority {
        /// Case ID (UUID or readable ID, e.g. CASE-123).
        id: String,
    },
    /// Mute a case so it stops sending notifications. Its status does not change.
    Mute {
        /// Case ID (UUID or readable ID, e.g. CASE-123).
        id: String,
    },
    /// Restore notifications for a muted case.
    Unmute {
        /// Case ID (UUID or readable ID, e.g. CASE-123).
        id: String,
    },
    /// Make a case the child of another case.
    #[command(
        group(clap::ArgGroup::new("mute").required(true).args(["mute_child", "no_mute_child"])),
        after_help = "\
Examples:
  cx cases set-parent CASE-390 --parent CASE-383 --mute-child
  cx cases set-parent CASE-390 --parent CASE-383 --no-mute-child

The case given first becomes the CHILD; --parent is the parent. Links are one
level deep: a case has at most one parent and cannot be both a parent and a child."
    )]
    SetParent {
        /// Case that becomes the child (UUID or readable ID, e.g. CASE-390).
        id: String,
        /// Case that becomes the parent (UUID or readable ID, e.g. CASE-383).
        #[arg(long)]
        parent: String,
        /// Mute the child, so the parent is the single notifying case.
        #[arg(long)]
        mute_child: bool,
        /// Leave the child notifying alongside the parent.
        #[arg(long)]
        no_mute_child: bool,
    },
    /// Remove the parent-child link between two cases.
    #[command(after_help = "\
Examples:
  cx cases unlink CASE-390 --linked CASE-383")]
    Unlink {
        /// Case ID (UUID or readable ID, e.g. CASE-390).
        id: String,
        /// The case it is linked to (UUID or readable ID).
        #[arg(long)]
        linked: String,
    },
    /// Show a case's parent or children.
    Linked {
        /// Case ID (UUID or readable ID, e.g. CASE-123).
        id: String,
    },
    /// Inspect the event timeline of a case.
    #[command(after_help = "\
Examples:
  cx cases events list <case-id>
  cx cases events list <parent-case-id> --include-children-events
  cx cases events get <event-id>")]
    Events {
        #[command(subcommand)]
        cmd: CasesEventsCmd,
    },
    /// List notification deliveries for one or more cases.
    #[command(after_help = "\
Examples:
  cx cases notifications <case-id>
  cx cases notifications <case-id-1> <case-id-2>")]
    Notifications {
        /// One or more case IDs (UUIDs).
        #[arg(required = true)]
        case_ids: Vec<String>,
    },
}

#[derive(Subcommand)]
enum CasesEventsCmd {
    /// List all events on a case (status changes, comments, etc.).
    List {
        /// Case ID (UUID or readable ID, e.g. CASE-123).
        case_id: String,
        /// Also include events from the case's child cases (each event carries its caseId).
        #[arg(long)]
        include_children_events: bool,
    },
    /// Get a single case event by its event ID.
    Get {
        /// Event ID (UUID).
        event_id: String,
    },
}

#[derive(Subcommand)]
enum SuppressionRulesCmd {
    /// List all suppression rules.
    List,
    /// Get a single suppression rule by ID.
    Get {
        /// Suppression rule ID: the rule's uniqueIdentifier, not its version id.
        id: String,
    },
    /// Create a suppression rule from a JSON definition file [requires --yes].
    #[command(after_help = "\
Examples:
  cx alerts suppression-rules create --from-file rule.json
  cat rule.json | cx alerts suppression-rules create

The rule must be wrapped in an 'alertSchedulerRule' object.")]
    Create {
        /// Path to JSON file with the rule definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Update a suppression rule from a JSON definition file [requires --yes].
    #[command(after_help = "\
The rule must be wrapped in an 'alertSchedulerRule' object and identify
itself by 'uniqueIdentifier'.")]
    Update {
        /// Path to JSON file with the updated rule definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Delete a suppression rule [requires --yes].
    Delete {
        /// Suppression rule ID: the rule's uniqueIdentifier, not its version id.
        id: String,
    },
}

#[derive(Subcommand)]
enum NotificationsCmd {
    /// Manage notification connectors.
    #[command(after_help = "\
Examples:
  cx notifications connectors list
  cx notifications connectors recipients
  cx notifications connectors get <connector-id>
  cx notifications connectors types")]
    Connectors {
        #[command(subcommand)]
        cmd: ConnectorsCmd,
    },
    /// Manage notification routers.
    #[command(after_help = "\
Examples:
  cx notifications routers list
  cx notifications routers get <router-id>")]
    Routers {
        #[command(subcommand)]
        cmd: RoutersCmd,
    },
    /// Manage notification presets.
    #[command(after_help = "\
Examples:
  cx notifications presets list
  cx notifications presets get <preset-id>")]
    Presets {
        #[command(subcommand)]
        cmd: PresetsCmd,
    },
    /// Test notification configurations.
    Test {
        #[command(subcommand)]
        cmd: NotificationTestCmd,
    },
}

#[derive(Subcommand)]
enum ConnectorsCmd {
    /// List all notification connectors.
    List,
    /// List email, Slack and Microsoft Teams connectors with who they notify.
    ///
    /// One row per connector: `emails` for email, `channel` for Slack,
    /// `team_id` and `channel_id` for Microsoft Teams. Connectors of other
    /// types, and connectors whose target is empty or a template (`{{` or
    /// `{%`), are left out. Use it to find a connector to reuse by recipient.
    Recipients,
    /// Get a single connector by ID.
    Get { id: String },
    /// Create a connector from a JSON definition file [requires --yes].
    Create {
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Replace a connector definition from a JSON file [requires --yes].
    Update {
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Delete a connector [requires --yes].
    Delete { id: String },
    /// List connector type summaries.
    Types,
    /// List entity types.
    EntityTypes,
    /// List entity subtypes for a given type.
    EntitySubtypes {
        /// Entity type name.
        #[arg(long, rename_all = "kebab-case")]
        r#type: String,
    },
}

#[derive(Subcommand)]
enum RoutersCmd {
    /// List all notification routers.
    List,
    /// Get a single router by ID.
    Get { id: String },
    /// Create a router from a JSON definition file [requires --yes].
    Create {
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Replace a router definition from a JSON file [requires --yes].
    Update {
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Delete a router [requires --yes].
    Delete { id: String },
    /// Test entity label matcher.
    ValidateMatcher {
        #[arg(long, default_value = "-")]
        from_file: String,
    },
}

#[derive(Subcommand)]
enum PresetsCmd {
    /// List all notification presets.
    List,
    /// Get a single preset by ID.
    Get { id: String },
    /// Create a custom preset from a JSON definition file [requires --yes].
    Create {
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Replace a custom preset from a JSON file [requires --yes].
    Update {
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Delete a custom preset [requires --yes].
    Delete { id: String },
    /// Set default preset [requires --yes].
    SetDefault { id: String },
}

#[derive(Subcommand)]
enum NotificationTestCmd {
    /// Test connector configuration.
    Connector {
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Test destination.
    Destination {
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Test preset configuration.
    Preset {
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Test routing condition.
    RoutingCondition {
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Test template rendering.
    TemplateRender {
        #[arg(long, default_value = "-")]
        from_file: String,
    },
}

#[derive(Subcommand)]
enum DataUsageCmd {
    /// Show data usage overview.
    Summary {
        /// Start time (ISO 8601 or relative, e.g. now-7d). Defaults to 24h ago.
        #[arg(long)]
        start: Option<String>,

        /// End time (ISO 8601 or relative). Defaults to now.
        #[arg(long)]
        end: Option<String>,
    },
    /// Show daily usage breakdown.
    Daily {
        /// Usage type: processed-gbs, units, or evaluation-tokens.
        #[arg(long, default_value = "processed-gbs")]
        r#type: String,

        /// Start time filter (ISO 8601 or relative).
        #[arg(long)]
        start: Option<String>,

        /// End time filter (ISO 8601 or relative).
        #[arg(long)]
        end: Option<String>,
    },
    /// Show logs count.
    #[command(after_help = "\
Examples:
  cx usage logs-count
  cx usage logs-count --start now-7d --end now --resolution 6h
  cx usage logs-count --application-aggregation

Output:
  JSON output is normalized to one object with rows under result.logsCount.
  Large backend responses may arrive in multiple JSON chunks; cx merges them.")]
    LogsCount {
        /// Start time filter (ISO 8601 or relative, e.g. now-7d). Defaults to 24h ago.
        #[arg(long)]
        start: Option<String>,

        /// End time filter (ISO 8601 or relative, e.g. now). Defaults to now.
        #[arg(long)]
        end: Option<String>,

        /// Query resolution. Defaults to 1h.
        #[arg(long)]
        resolution: Option<String>,

        /// Aggregate by subsystem.
        #[arg(long)]
        subsystem_aggregation: bool,

        /// Aggregate by application.
        #[arg(long)]
        application_aggregation: bool,

        /// Extra raw query parameter in KEY=VALUE form. Repeat for filters.* fields.
        #[arg(long = "param")]
        params: Vec<String>,
    },
    /// Show spans count.
    #[command(after_help = "\
Examples:
  cx usage spans-count
  cx usage spans-count --start now-7d --end now --resolution 6h
  cx usage spans-count --application-aggregation

Output:
  JSON output is normalized to one object with rows under result.spansCount.
  Large backend responses may arrive in multiple JSON chunks; cx merges them.")]
    SpansCount {
        /// Start time filter (ISO 8601 or relative, e.g. now-7d). Defaults to 24h ago.
        #[arg(long)]
        start: Option<String>,

        /// End time filter (ISO 8601 or relative, e.g. now). Defaults to now.
        #[arg(long)]
        end: Option<String>,

        /// Query resolution. Defaults to 1h.
        #[arg(long)]
        resolution: Option<String>,

        /// Aggregate by subsystem.
        #[arg(long)]
        subsystem_aggregation: bool,

        /// Aggregate by application.
        #[arg(long)]
        application_aggregation: bool,

        /// Extra raw query parameter in KEY=VALUE form. Repeat for filters.* fields.
        #[arg(long = "param")]
        params: Vec<String>,
    },
    /// Show the labels, measurements, and limits supported by the Data Usage Query API.
    Capabilities,
    /// Query billable data usage using a capabilities-derived JSON request.
    #[command(
        group(
            ArgGroup::new("query_input")
                .required(true)
                .args(["from_file", "query"])
        ),
        after_help = "\
Workflow:
  1. Run `cx usage capabilities -o json`.
  2. Build a request using only the returned labels, measurements, and limits.

Examples:
  cx usage query --from-file query.json
  cx usage query --query '{\"daily\":{\"relativeRange\":\"DAILY_RELATIVE_RANGE_LAST_7_DAYS\"}}'
  cat query.json | cx usage query --from-file -"
    )]
    Query {
        /// Path to a JSON query request. Use '-' for stdin. Mutually exclusive with --query.
        #[arg(long, conflicts_with = "query")]
        from_file: Option<String>,

        /// Inline JSON query request. Mutually exclusive with --from-file.
        #[arg(long, conflicts_with = "from_file")]
        query: Option<String>,
    },
    /// Show export status.
    ExportStatus,
}

#[derive(Subcommand)]
enum TcoPoliciesCmd {
    /// List all TCO policies.
    List,
    /// Get a single TCO policy by ID.
    Get {
        /// TCO policy ID.
        id: String,
    },
    /// Create a TCO policy from a JSON definition file [requires --yes].
    Create {
        /// Path to JSON file with the policy definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Update a TCO policy from a JSON definition file [requires --yes].
    Update {
        /// Path to JSON file with the updated policy definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Delete a TCO policy [requires --yes].
    Delete {
        /// TCO policy ID.
        id: String,
    },
    /// Reorder TCO policies by priority [requires --yes].
    Reorder {
        /// Path to JSON file with the reorder definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Test TCO policy matching.
    Test {
        /// Path to JSON file with the test definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Show TCO settings.
    Settings,
    /// Replace TCO settings from a JSON file [requires --yes].
    SettingsUpdate {
        /// Path to JSON file with the settings. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
}

#[derive(Subcommand)]
enum RetentionsCmd {
    /// List retention settings.
    List,
    /// Update retention settings from a JSON file [requires --yes].
    Update {
        /// Path to JSON file with retention settings. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Activate retention [requires --yes].
    Activate,
    /// Check retention enabled status.
    Status,
}

#[derive(Subcommand)]
enum E2mCmd {
    /// List all E2M definitions.
    List,
    /// Get a single E2M definition by ID.
    Get {
        /// E2M definition ID.
        id: String,
    },
    /// Create an E2M definition from a JSON file [requires --yes].
    Create {
        /// Path to JSON file with the E2M definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Replace an E2M definition from a JSON file [requires --yes].
    Update {
        /// Path to JSON file with the updated E2M definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Delete an E2M definition [requires --yes].
    Delete {
        /// E2M definition ID.
        id: String,
    },
    /// Get E2M labels cardinality. Hidden: the REST gateway cannot accept the
    /// draft's metric labels, so the forecast is always empty; the command
    /// exits with an error that points to the UI until that changes.
    #[command(hide = true)]
    LabelsCardinality,
    /// Get E2M limits.
    Limits,
}

#[derive(Subcommand)]
enum RecordingRulesCmd {
    /// List all recording rule groups.
    List,
    /// Get a single recording rule group by ID.
    Get {
        /// Recording rule group ID.
        id: String,
    },
    /// Create a recording rule group from a JSON definition file [requires --yes].
    Create {
        /// Path to JSON file with the rule group definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Update a recording rule group from a JSON definition file [requires --yes].
    Update {
        /// Path to JSON file with the updated rule group definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,

        /// Recording rule group ID.
        id: String,
    },
    /// Delete a recording rule group [requires --yes].
    Delete {
        /// Recording rule group ID.
        id: String,
    },
}

#[derive(Subcommand)]
enum ParsingRulesCmd {
    /// List all parsing rule groups.
    List,
    /// Get a single parsing rule group by ID.
    Get {
        /// Parsing rule group ID.
        id: String,
    },
    /// Create a parsing rule group from a JSON definition file [requires --yes].
    Create {
        /// Path to JSON file with the parsing rule group definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Update a parsing rule group from a JSON definition file [requires --yes].
    Update {
        /// Path to JSON file with the updated parsing rule group definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
        /// Parsing rule group ID.
        id: String,
    },
    /// Delete a parsing rule group [requires --yes].
    Delete {
        /// Parsing rule group ID.
        id: String,
    },
    /// Bulk delete parsing rule groups by IDs [requires --yes].
    BulkDelete {
        /// Parsing rule group IDs to delete.
        #[arg(long, num_args = 1..)]
        ids: Vec<String>,
    },
    /// Show parsing rule usage limits.
    UsageLimits,
}

#[derive(Subcommand)]
enum ConfigurationGroupsCmd {
    /// List a page of Fleet Manager configuration groups.
    List {
        /// Include archived groups.
        #[arg(long)]
        include_archived: bool,
        /// Maximum number of groups to return (1–256).
        #[arg(long, value_parser = clap::value_parser!(u16).range(1..=256))]
        page_size: Option<u16>,
        /// Opaque token from the previous list response for one profile.
        #[arg(long)]
        page_token: Option<String>,
    },
    /// Get a configuration group by ID.
    Get {
        /// Configuration group ID.
        id: String,
        /// Include the group if it has been archived.
        #[arg(long)]
        include_archived: bool,
    },
    /// Create a configuration group from a JSON request body [requires --yes].
    Create {
        /// Path to the complete JSON request body. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Update selected configuration group fields from a JSON request body [requires --yes].
    Update {
        /// Configuration group ID.
        id: String,
        /// Comma-separated fields to update (for example: name,description,family.active).
        #[arg(long)]
        update_mask: String,
        /// Path to the complete JSON request body. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Archive a configuration group [requires --yes].
    Archive {
        /// Configuration group ID.
        id: String,
    },
}

#[derive(Subcommand)]
enum ConfigurationOverlaysCmd {
    /// List a page of Fleet Manager configuration overlays.
    List {
        /// Include archived overlays.
        #[arg(long)]
        include_archived: bool,
        /// Maximum number of overlays to return (1–256).
        #[arg(long, value_parser = clap::value_parser!(u16).range(1..=256))]
        page_size: Option<u16>,
        /// Opaque token from the previous list response for one profile.
        #[arg(long)]
        page_token: Option<String>,
    },
    /// Get a configuration overlay by ID.
    Get {
        /// Configuration overlay ID.
        id: String,
        /// Include the overlay if it has been archived.
        #[arg(long)]
        include_archived: bool,
    },
    /// Create a configuration overlay from a JSON request body [requires --yes].
    Create {
        /// Path to the complete JSON request body. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Update selected configuration overlay fields from a JSON request body [requires --yes].
    Update {
        /// Configuration overlay ID.
        id: String,
        /// Comma-separated fields to update (for example: name,description,active,custom.configuration).
        #[arg(long)]
        update_mask: String,
        /// Path to the complete JSON request body. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Archive a configuration overlay [requires --yes].
    Archive {
        /// Configuration overlay ID.
        id: String,
    },
}

#[derive(Subcommand)]
enum EnrichmentsCmd {
    /// List all enrichment rules.
    List,
    /// Add enrichment rules from a JSON file [requires --yes].
    Add {
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Remove enrichment rules from a JSON file [requires --yes].
    Remove {
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Replace ALL enrichment rules from a JSON file; custom enrichment tables the file does not reference are deleted too [requires --yes].
    Overwrite {
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Show enrichment limits.
    Limit,
    /// Show enrichment settings.
    Settings,
    /// Manage custom enrichment tables.
    #[command(after_help = "\
Examples:
  cx enrichments custom list
  cx enrichments custom get <id>
  cx enrichments custom create --from-file table.json
  cx enrichments custom delete <id>")]
    Custom {
        #[command(subcommand)]
        cmd: CustomEnrichmentsCmd,
    },
}

#[derive(Subcommand)]
enum CustomEnrichmentsCmd {
    /// List all custom enrichment tables.
    List,
    /// Get a custom enrichment table by ID.
    Get {
        /// Custom enrichment table ID.
        id: String,
    },
    /// Create a custom enrichment table from a JSON file [requires --yes].
    Create {
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Update a custom enrichment table from a JSON file [requires --yes].
    Update {
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Delete a custom enrichment table [requires --yes].
    Delete {
        /// Custom enrichment table ID.
        id: String,
    },
    /// Search rows in a custom enrichment table (downloads every table's full content, then filters locally).
    Search {
        /// Custom enrichment table ID.
        #[arg(long)]
        id: String,
        /// Search query text.
        #[arg(long)]
        query: String,
    },
}

#[derive(Subcommand)]
enum SetupCmd {
    /// List the team's runs of an integration, newest first, with the graph and instructions.
    List {
        /// Integration type, such as claude-code.
        integration: String,
    },
    /// Show one run: its status, flow, next node and each node's state.
    Get {
        /// Integration type, such as claude-code.
        integration: String,
        /// The run's ID, from `start` or `list`.
        run: String,
    },
    /// Start a new run. Every call creates one.
    Start {
        /// Integration type.
        integration: String,
        /// The flow to follow, when already known.
        #[arg(long)]
        flow: Option<String>,
        /// The run's name, 1 to 80 characters, when already known. See `name`.
        #[arg(long)]
        name: Option<String>,
    },
    /// Name the run, or clear its name with --clear.
    ///
    /// The name tells the team's runs apart in `list` and on the setup page. Name the run as soon
    /// as the choice that identifies it is made, such as the subsystem or the application it sets
    /// up, and rename it if that choice changes.
    Name {
        /// Integration type.
        integration: String,
        /// The run's ID.
        run: String,
        /// The name, 1 to 80 characters after trimming, on one line.
        #[arg(required_unless_present = "clear", conflicts_with = "clear")]
        name: Option<String>,
        /// Remove the run's name.
        #[arg(long)]
        clear: bool,
    },
    /// Choose or change the flow the run follows.
    Flow {
        /// Integration type.
        integration: String,
        /// The run's ID.
        run: String,
        /// Flow ID from the graph, such as A.
        flow: String,
    },
    /// Report a node's status. Nodes move past pending in flow order.
    Update {
        /// Integration type.
        integration: String,
        /// The run's ID.
        run: String,
        /// Node ID from the graph, such as key.create.
        node: String,
        #[arg(long, value_parser = ["pending", "started", "waiting", "done", "failed", "skipped"])]
        status: String,
        /// The role the run waits on. Required with --status waiting, refused otherwise.
        #[arg(long, requires = "reason")]
        waiting_on: Option<String>,
        /// Why the run waits on that role. Goes with --waiting-on.
        #[arg(long, requires = "waiting_on")]
        reason: Option<String>,
        /// One short line about this update: answers later nodes need as name=value, and the
        /// evidence. Never a secret.
        #[arg(long)]
        details: Option<String>,
    },
    /// Delete a run [requires --yes].
    Reset {
        /// Integration type.
        integration: String,
        /// The run's ID.
        run: String,
    },
    /// Open the integration's setup page, which shows the run live.
    Open {
        /// Integration type.
        integration: String,
        /// The run's ID. Without it, the page shows the team's latest run.
        run: Option<String>,
        /// Print the URL without opening a browser.
        #[arg(long)]
        no_browser: bool,
    },
}

#[derive(Subcommand)]
enum IntegrationsCmd {
    /// List all integrations.
    List,
    /// Get integration details by ID.
    Get {
        /// Integration ID.
        id: String,
    },
    /// Get integration definition by ID.
    Definition {
        /// Integration ID.
        id: String,
    },
    /// Get deployed integration by ID.
    Deployed {
        /// Integration ID.
        id: String,
    },
    /// Create an integration from a JSON file [requires --yes].
    Create {
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Update an integration from a JSON file [requires --yes].
    Update {
        /// Integration ID.
        id: String,
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Delete an integration [requires --yes].
    Delete {
        /// Integration ID.
        id: String,
    },
    /// Test an integration configuration.
    Test {
        /// Deployed integration ID. Required unless the JSON contains integrationId and integrationData.
        #[arg(long)]
        id: Option<String>,
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Get the deployment template of a deployed integration.
    Template {
        /// Deployed integration (instance) ID, as listed by `integrations get <key>`.
        #[arg(long)]
        integration_id: String,
    },
    // Hidden old name of `cx setup`: already-deployed agent instructions still call
    // `cx integrations run`. Remove it once no deployed instructions use it.
    #[command(hide = true)]
    Run {
        #[command(subcommand)]
        cmd: SetupCmd,
    },
    /// Manage extensions.
    #[command(after_help = "\
Examples:
  cx integrations extensions list
  cx integrations extensions deployed
  cx integrations extensions get <id>")]
    Extensions {
        #[command(subcommand)]
        cmd: ExtensionsCmd,
    },
    /// Manage contextual data integrations.
    #[command(after_help = "\
Examples:
  cx integrations contextual-data list
  cx integrations contextual-data get <id>")]
    ContextualData {
        #[command(subcommand)]
        cmd: ContextualDataCmd,
    },
}

#[derive(Subcommand)]
enum ExtensionsCmd {
    /// List all available extensions.
    List,
    /// Get extension details by ID.
    Get {
        /// Extension ID.
        id: String,
    },
    /// List deployed extensions.
    Deployed,
    /// Deploy an extension from a JSON file [requires --yes].
    Deploy {
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Update a deployed extension from a JSON file [requires --yes].
    Update {
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Undeploy an extension from a JSON file [requires --yes].
    Undeploy {
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
}

#[derive(Subcommand)]
enum WebhooksCmd {
    /// List all outgoing webhooks.
    List,
    /// Get webhook details by ID.
    Get {
        /// Webhook ID.
        id: String,
    },
    /// Create a webhook from a JSON file [requires --yes].
    Create {
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Update a webhook from a JSON file [requires --yes].
    Update {
        /// Webhook ID.
        id: String,
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Delete a webhook [requires --yes].
    Delete {
        /// Webhook ID.
        id: String,
    },
    /// Test a webhook by ID.
    Test {
        /// Webhook ID.
        id: String,
    },
    /// List available webhook types.
    Types,
    /// Manage actions (automation hooks).
    #[command(after_help = "\
Examples:
  cx webhooks actions list
  cx webhooks actions get <id>
  cx webhooks actions create --from-file action.json
  cx webhooks actions delete <id>")]
    Actions {
        #[command(subcommand)]
        cmd: ActionsCmd,
    },
}

#[derive(Subcommand)]
enum ContextualDataCmd {
    /// List contextual data integrations.
    List,
    /// Get integration details by ID.
    Get {
        /// Integration ID.
        id: String,
    },
    /// Create an integration from a JSON file [requires --yes].
    Create {
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Update an integration from a JSON file [requires --yes].
    Update {
        /// Integration ID.
        id: String,
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Delete an integration [requires --yes].
    Delete {
        /// Integration ID.
        id: String,
    },
    /// Get integration definition by ID.
    Definition {
        /// Integration ID.
        id: String,
    },
    /// Test an integration by ID.
    Test {
        /// Integration ID.
        id: String,
    },
}

#[derive(Subcommand)]
enum ViewsCmd {
    /// List all saved views.
    List,
    /// Get a view by ID.
    Get {
        /// View ID.
        id: String,

        #[command(flatten)]
        range: VisualizeRange,

        #[command(flatten)]
        visualize: VisualizeFlags,
    },
    /// Create a view from a JSON file [requires --yes].
    Create {
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Replace a view from a JSON file [requires --yes].
    Update {
        /// View ID.
        id: String,
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Delete a view [requires --yes].
    Delete {
        /// View ID.
        id: String,
    },
    /// Manage view folders.
    Folders {
        #[command(subcommand)]
        cmd: ViewFoldersCmd,
    },
}

#[derive(Subcommand)]
enum ViewFoldersCmd {
    /// List all view folders.
    List,
    /// Get a folder by ID.
    Get {
        /// Folder ID.
        id: String,
    },
    /// Create a folder from a JSON file [requires --yes].
    Create {
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Replace a folder from a JSON file [requires --yes].
    Update {
        /// Folder ID.
        id: String,
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Delete a folder [requires --yes].
    Delete {
        /// Folder ID.
        id: String,
    },
}

#[derive(Subcommand)]
enum AiCenterCmd {
    /// Manage AI applications (inventory + guarded status).
    #[command(after_help = "\
Examples:
  cx ai-center applications list
  cx ai-center applications get <application-id>")]
    Applications {
        #[command(subcommand)]
        cmd: ApplicationsCmd,
    },
    /// Manage configured evaluations/policies on applications.
    #[command(after_help = "\
Examples:
  cx ai-center evaluations list --application <app> --subsystem <sub>
  cx ai-center evaluations get <evaluation-id>
  cx ai-center evaluations create --from-file eval.json
  cx ai-center evaluations update <evaluation-id> --from-file eval.json
  cx ai-center evaluations delete <evaluation-id>")]
    Evaluations {
        #[command(subcommand)]
        cmd: EvaluationsCmd,
    },
    /// Manage custom evaluation policies and their application links.
    #[command(after_help = "\
Examples:
  cx ai-center custom-evaluations list
  cx ai-center custom-evaluations list-for-application <application-id>
  cx ai-center custom-evaluations create --from-file policy.json
  cx ai-center custom-evaluations add <evaluation-id> <application-id>
  cx ai-center custom-evaluations remove <evaluation-id> <application-id>")]
    CustomEvaluations {
        #[command(subcommand)]
        cmd: CustomEvaluationsCmd,
    },
    /// Show evaluation coverage — AI applications per evaluation type.
    Coverage,
    /// View and set the team's custom model-pricing overrides.
    #[command(after_help = "\
Examples:
  cx ai-center model-pricing get
  cx ai-center model-pricing set --from-file pricing.json")]
    ModelPricing {
        #[command(subcommand)]
        cmd: ModelPricingCmd,
    },
    /// Show the team's insights from the last daily run (read only).
    #[command(after_help = "\
With `-o json` the API's JSON is printed as returned; the default table is a short form.
You get only the insights that the web app shows. `--include-all` also returns `hidden`
insights and `not fired` ones (rules that did not fire at the last run, flagged
`filteredByThreshold: true`). The State column marks them.
Each insight returns at most `--limit` output items, biggest first: 5 in the table, all with
`-o json` or `-o toon` unless you give `--limit`. Lists inside an item are cut too. A cut list has its full count in `<name>Total` (`output.itemsTotal`), and the
table shows `items=5 of 616`. With a filter, `output` has only the matching items.
With `--application`, `--subsystem` or `--server`, insights with no matching item are left out.

Examples:
  cx ai-center insights --area code-agents -o json
  cx ai-center insights --dashboard cursor --tab cost -o json
  cx ai-center insights --dashboard code-agents-overview --include-all
  cx ai-center insights --area ai-app-drilldown --application prod --subsystem advisor --limit 20
  cx ai-center insights --area compliance -o json",
        group(ArgGroup::new("insights_target").required(true).multiple(true).args(["area", "dashboard"]))
    )]
    Insights {
        #[arg(
            long,
            value_enum,
            help = "Which part of AI Center to read: ai-apps, ai-app-drilldown, code-agents, ai-spm or compliance \
(default: the area of --dashboard)"
        )]
        area: Option<commands::ai_center::insights::InsightArea>,
        #[arg(
            long,
            value_enum,
            help = "Only this dashboard (default: every dashboard of --area). Its area is used when --area is not given. \
ai-apps: ai-apps-overview, mcp-overview, mcp-server; \
ai-app-drilldown: ai-apps-application; \
code-agents: code-agents-overview, claude-code, claude-products, copilot-cli, cursor, codex, openai-admin, chatgpt, kiro; \
ai-spm: aispm; \
compliance: openai-compliance, codex-compliance, cursor-compliance, chatgpt-compliance"
        )]
        dashboard: Option<commands::ai_center::insights::InsightDashboard>,
        #[arg(
            long,
            value_enum,
            help = "Only one tab's insights: activity, cost or impact (default: every tab). \
Tabs are set on code-agents-overview, cursor, codex, claude-products and copilot-cli; \
other dashboards have none, so --tab returns nothing there"
        )]
        tab: Option<commands::ai_center::insights::InsightTab>,
        /// Also return hidden insights and rules that did not fire. Not with --tab.
        #[arg(long, conflicts_with = "tab")]
        include_all: bool,
        /// Only output items of this application (--area ai-app-drilldown only).
        #[arg(long)]
        application: Option<String>,
        /// Only output items of this subsystem (--area ai-app-drilldown only).
        #[arg(long)]
        subsystem: Option<String>,
        /// Only output items of this MCP server (--area ai-apps only).
        #[arg(long)]
        server: Option<String>,
        /// The most entries per list in each insight, 1-1000 (default: 5 in the table, all with -o json or toon).
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..=1000))]
        limit: Option<u32>,
    },
}

#[derive(Subcommand)]
enum ApplicationsCmd {
    /// List AI applications (incl. guarded status).
    List {
        /// Maximum number of applications to return.
        #[arg(long)]
        page_size: Option<u32>,
        /// Number of applications to skip for pagination.
        #[arg(long)]
        page_offset: Option<u32>,
        /// Filter to apps using this evaluation type, as the API enum (e.g. PII,
        /// TOXICITY, PROMPT_INJECTION — the keys from `coverage`). Repeatable.
        #[arg(long = "evaluation-type")]
        evaluation_type: Vec<String>,
    },
    /// Get one AI application by UUID.
    Get {
        /// Application UUID.
        id: String,
    },
}

#[derive(Subcommand)]
enum EvaluationsCmd {
    /// List configured evaluations (optionally scoped to one app).
    List {
        /// Scope to one application (pair with --subsystem).
        #[arg(long)]
        application: Option<String>,
        /// Scope to one subsystem (pair with --application).
        #[arg(long)]
        subsystem: Option<String>,
        /// Filter by evaluation type, as the API enum (e.g. PII, TOXICITY,
        /// PROMPT_INJECTION — the keys returned by `coverage`).
        #[arg(long = "evaluation-type")]
        evaluation_type: Option<String>,
        /// Maximum number of evaluations to return.
        #[arg(long)]
        page_size: Option<u32>,
        /// Number of evaluations to skip for pagination.
        #[arg(long)]
        page_offset: Option<u32>,
    },
    /// Get one configured evaluation by UUID.
    Get {
        /// Evaluation UUID.
        id: String,
    },
    /// Create (enable) an evaluation on an application from a JSON file [requires --yes].
    Create {
        /// Path to JSON file with the evaluation body. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Update a configured evaluation by UUID from a JSON file [requires --yes].
    Update {
        /// Path to JSON file with the partial update. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
        /// Evaluation UUID.
        id: String,
    },
    /// Delete a configured evaluation by UUID [requires --yes].
    Delete {
        /// Evaluation UUID.
        id: String,
    },
}

#[derive(Subcommand)]
enum CustomEvaluationsCmd {
    /// List all custom evaluation policies.
    List,
    /// List custom evaluations linked to an application (by UUID).
    ListForApplication {
        /// Application UUID.
        application_id: String,
    },
    /// Create a custom evaluation policy from a JSON file [requires --yes].
    Create {
        /// Path to JSON file with the custom evaluation body. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Update a custom evaluation policy by UUID from a JSON file [requires --yes].
    Update {
        /// Path to JSON file with the partial update. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
        /// Custom evaluation UUID.
        id: String,
    },
    /// Attach a custom evaluation (policy) to an application [requires --yes].
    Add {
        /// Custom evaluation UUID.
        evaluation_id: String,
        /// Application UUID.
        application_id: String,
    },
    /// Detach a custom evaluation (policy) from an application [requires --yes].
    Remove {
        /// Custom evaluation UUID.
        evaluation_id: String,
        /// Application UUID.
        application_id: String,
    },
}

#[derive(Subcommand)]
enum ModelPricingCmd {
    /// Get the team's custom per-model pricing overrides.
    Get,
    /// Set the team's per-model pricing overrides from a JSON file [requires --yes].
    Set {
        /// Path to JSON file with the model→price map. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
}

#[derive(Subcommand)]
enum IamCmd {
    /// Manage API keys.
    #[command(after_help = "\
Examples:
  cx iam api-keys list
  cx iam api-keys get <id>
  cx iam api-keys create --from-file key.json
  cx iam api-keys send-data-keys
  cx iam api-keys ensure --name claude-code --preset SendData --value-file ~/.cx/claude-code.key
  cx iam api-keys admin list")]
    ApiKeys {
        #[command(subcommand)]
        cmd: ApiKeysCmd,
    },
    /// Manage custom and system roles.
    #[command(after_help = "\
Examples:
  cx iam roles list
  cx iam roles get <id>
  cx iam roles create --from-file role.json
  cx iam roles system")]
    Roles {
        #[command(subcommand)]
        cmd: RolesCmd,
    },
    /// Manage team scopes.
    #[command(after_help = "\
Examples:
  cx iam scopes list
  cx iam scopes get <id>
  cx iam scopes create --from-file scope.json")]
    Scopes {
        #[command(subcommand)]
        cmd: ScopesCmd,
    },
    /// Search and manage team users.
    #[command(after_help = "\
Examples:
  cx iam users search --query jane
  cx iam users get <user-account-id>
  cx iam users create --from-file users.json
  cx iam users set-status --user-ids <user-account-id> --status ACTIVE")]
    Users {
        #[command(subcommand)]
        cmd: UsersCmd,
    },
    /// Manage team groups.
    #[command(
        name = "groups",
        after_help = "\
Examples:
  cx iam groups list
  cx iam groups get <id>
  cx iam groups get-by-name <name>
  cx iam groups users <group-id>"
    )]
    TeamGroups {
        #[command(subcommand)]
        cmd: TeamGroupsCmd,
    },
    /// Manage IP access restrictions.
    #[command(after_help = "\
Examples:
  cx iam ip-access get
  cx iam ip-access create --from-file access.json
  cx iam ip-access update --from-file access.json
  cx iam ip-access delete")]
    IpAccess {
        #[command(subcommand)]
        cmd: IpAccessCmd,
    },
}

#[derive(Subcommand)]
enum ApiKeysCmd {
    /// List all API keys.
    List,
    /// Get a single API key by ID.
    Get {
        /// API key ID.
        id: String,
    },
    /// Create an API key from a JSON definition file [requires --yes].
    Create {
        /// Path to JSON file with the API key definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Update an API key from a JSON definition file [requires --yes].
    Update {
        /// Path to JSON file with the updated API key definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
        /// API key ID.
        id: String,
    },
    /// Delete an API key [requires --yes].
    Delete {
        /// API key ID.
        id: String,
    },
    /// List Send-Your-Data (ingest-only) API keys, including RUM keys.
    ///
    /// Merges the legacy send-data keys with every key whose permissions are
    /// all data-ingest (`...:SendData`), such as keys created with the
    /// `SendData` or `SendRUMData` presets. Shows each key's presets.
    SendDataKeys,
    /// Reuse or create an API key by name, with exact presets [requires --yes to create].
    ///
    /// Looks for an active, unhashed key named --name whose presets are exactly
    /// --preset. Reuses it if found (no confirmation, nothing changes), else
    /// creates it, owned by the profile's team. Safe to rerun. The key value is
    /// left off stdout unless --show-value; --value-file writes it to a file
    /// readable only by you. Runs against a single profile.
    #[command(after_help = "\
Examples:
  cx iam api-keys ensure --name claude-code --preset SendData --value-file ~/.cx/claude-code.key --yes
  cx iam api-keys ensure --name my-app-rum --preset SendRUMData --show-value --yes")]
    Ensure {
        /// Key name. A rerun with the same name finds the same key.
        #[arg(long)]
        name: String,
        /// Preset the key must have, such as SendData or SendRUMData. Repeat for more.
        #[arg(long = "preset", required = true)]
        presets: Vec<String>,
        /// Print the key value on stdout.
        #[arg(long)]
        show_value: bool,
        /// Write the key value to this file, readable only by you.
        #[arg(long)]
        value_file: Option<std::path::PathBuf>,
    },
    /// Admin operations on team members' API keys.
    Admin {
        #[command(subcommand)]
        cmd: ApiKeysAdminCmd,
    },
}

#[derive(Subcommand)]
enum ApiKeysAdminCmd {
    /// List all team members' API keys.
    List,
    /// Bulk delete API keys by IDs [requires --yes].
    Delete {
        /// API key IDs to delete.
        #[arg(long, num_args = 1..)]
        ids: Vec<String>,
    },
    /// Set active/inactive status for API keys [requires --yes].
    SetStatus {
        /// API key IDs to update.
        #[arg(long, num_args = 1..)]
        ids: Vec<String>,
        /// Whether to activate or deactivate the keys.
        #[arg(long)]
        active: bool,
    },
}

#[derive(Subcommand)]
enum RolesCmd {
    /// List all custom roles.
    List,
    /// Get a single custom role by ID.
    Get {
        /// Role ID.
        id: String,
    },
    /// Create a custom role from a JSON definition file [requires --yes].
    Create {
        /// Path to JSON file with the role definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Update a custom role from a JSON definition file [requires --yes].
    Update {
        /// Path to JSON file with the updated role definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
        /// Role ID.
        id: String,
    },
    /// Delete a custom role [requires --yes].
    Delete {
        /// Role ID.
        id: String,
    },
    /// List system roles.
    System,
}

#[derive(Subcommand)]
enum ScopesCmd {
    /// List all scopes.
    List,
    /// Get a single scope by ID.
    Get {
        /// Scope ID.
        id: String,
    },
    /// Create a scope from a JSON definition file [requires --yes].
    Create {
        /// Path to JSON file with the scope definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Update a scope from a JSON definition file [requires --yes].
    Update {
        /// Path to JSON file with the updated scope definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Delete a scope [requires --yes].
    Delete {
        /// Scope ID.
        id: String,
    },
}

#[derive(Subcommand)]
enum UsersCmd {
    /// Search users.
    Search {
        /// Show only users whose name or email contains this text
        /// (case-insensitive). Searches all pages.
        #[arg(long, conflicts_with = "page_token")]
        query: Option<String>,
        /// Filter by status.
        #[arg(long)]
        status: Option<String>,
        /// Maximum number of results per page (1-300, default 300).
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..=commands::users::api::MAX_PAGE_SIZE as i64))]
        page_size: Option<u32>,
        /// Page to fetch, as printed in the "More users are available" hint.
        #[arg(long)]
        page_token: Option<String>,
        /// Fetch every page instead of one.
        #[arg(long, conflicts_with = "page_token")]
        all: bool,
    },
    /// Get a single user by user account ID.
    Get {
        /// User account ID: the numeric `user_account_id` from search, not the `user_id` UUID.
        user_id: String,
    },
    /// Create user(s) from a JSON definition file [requires --yes].
    Create {
        /// Path to JSON file with the user definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Update user(s) from a JSON definition file [requires --yes].
    Update {
        /// Path to JSON file with the updated user definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Set status for one or more users [requires --yes].
    SetStatus {
        /// User account IDs to update: the numeric `user_account_id` from search.
        #[arg(long, num_args = 1..)]
        user_ids: Vec<String>,
        /// Status to set (e.g. ACTIVE, INACTIVE).
        #[arg(long)]
        status: String,
    },
}

#[derive(Subcommand)]
enum TeamGroupsCmd {
    /// List all team groups.
    List {
        /// Groups per request. Every page is still fetched (default: server default).
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
        page_size: Option<u32>,
    },
    /// Get a single team group by ID.
    Get {
        /// Team group ID.
        id: String,
    },
    /// Get a team group by name.
    GetByName {
        /// Team group name.
        name: String,
    },
    /// List users in a team group.
    Users {
        /// Team group ID.
        group_id: String,
        /// Users per request. Every page is still fetched (default: server default).
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
        page_size: Option<u32>,
    },
    /// Create a team group from a JSON definition file [requires --yes].
    Create {
        /// Path to JSON file with the group definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Update a team group from a JSON definition file [requires --yes].
    Update {
        /// Path to JSON file with the updated group definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
        /// Team group ID.
        id: String,
    },
    /// Delete a team group [requires --yes].
    Delete {
        /// Team group ID.
        id: String,
    },
}

#[derive(Subcommand)]
enum IpAccessCmd {
    /// Get IP access settings.
    Get,
    /// Create IP access settings from a JSON file [requires --yes].
    Create {
        /// Path to JSON file with IP access settings. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Update IP access settings from a JSON file [requires --yes].
    Update {
        /// Path to JSON file with updated IP access settings. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Delete IP access settings [requires --yes].
    Delete,
}

#[derive(Subcommand)]
enum ActionsCmd {
    /// List all actions.
    List,
    /// Get action details by ID.
    Get {
        /// Action ID.
        id: String,
    },
    /// Create an action from a JSON file [requires --yes].
    Create {
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Replace an action from a JSON file [requires --yes].
    Update {
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Delete an action [requires --yes].
    Delete {
        /// Action ID.
        id: String,
    },
    /// Batch execute actions from a JSON file [requires --yes].
    Batch {
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Reorder actions from a JSON file [requires --yes].
    Reorder {
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
}

#[derive(Subcommand)]
enum DataArchiveCmd {
    /// Manage metrics archive.
    Metrics {
        #[command(subcommand)]
        cmd: DataArchiveMetricsCmd,
    },
    /// Manage logs archive.
    Logs {
        #[command(subcommand)]
        cmd: DataArchiveLogsCmd,
    },
}

#[derive(Subcommand)]
enum DataArchiveMetricsCmd {
    /// Get metrics archive configuration.
    Get,
    /// Create metrics archive from a JSON file [requires --yes].
    Create {
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Update metrics archive from a JSON file [requires --yes].
    Update {
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Enable metrics archiving [requires --yes].
    Enable,
    /// Disable metrics archiving [requires --yes].
    Disable,
    /// Validate metrics archive configuration from a JSON file.
    Validate {
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
}

#[derive(Subcommand)]
enum DataArchiveLogsCmd {
    /// Get logs archive target.
    Get,
    /// Set logs archive target from a JSON file [requires --yes].
    Set {
        /// Path to JSON file. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
}

#[derive(Subcommand)]
enum SlosCmd {
    /// List all SLOs.
    List,
    /// Get a single SLO by ID.
    Get {
        /// SLO ID (UUID).
        id: String,
    },
    /// Show compliance and remaining error budget for one or more SLOs.
    #[command(after_help = "\
Examples:
  cx slos status <slo-id>
  cx slos status <slo-id> <slo-id> --last 4h -o json
  cx slos status <slo-id> --from now-7d --to now-1d
  cx slos status <slo-id> --grouping-key service,api --target 99.9

Without --last or --from the SLO's own window is used. Times are cut to the whole minute.
Compliance and remaining budget are the lowest across the matching permutations.")]
    Status {
        /// SLO IDs (UUID).
        #[arg(required = true)]
        ids: Vec<String>,

        /// Window length back from now, e.g. `4h` or `7d`.
        #[arg(long, conflicts_with_all = ["from", "to"])]
        last: Option<String>,

        /// Start of the window. Accepts `now-4h` or ISO-8601.
        #[arg(long)]
        from: Option<String>,

        /// End of the window (default: latest available minute). Accepts `now-1d` or ISO-8601.
        #[arg(long)]
        to: Option<String>,

        /// Only permutations matching `label,value`. Repeatable.
        #[arg(long = "grouping-key")]
        grouping_keys: Vec<String>,

        /// What-if target percentage (0-100) instead of the SLO's own target.
        #[arg(long, value_parser = parse_target_percentage)]
        target: Option<f64>,
    },
    /// Create an SLO from a JSON definition file [requires --yes].
    #[command(after_help = "\
Examples:
  cx slos create --from-file slo.json
  cat slo.json | cx slos create")]
    Create {
        /// Path to JSON file with the SLO definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Replace an SLO definition from a JSON file [requires --yes].
    #[command(after_help = "\
Examples:
  cx slos update --from-file slo.json")]
    Update {
        /// Path to JSON file with the updated SLO definition. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Delete an SLO [requires --yes].
    Delete {
        /// SLO ID (UUID).
        id: String,
    },
}

#[derive(Subcommand)]
enum ProductAnalyticsCmd {
    #[command(about = "RUM applications with Product Analytics data")]
    Applications {
        #[command(subcommand)]
        cmd: ProductAnalyticsApplicationsCmd,
    },
    #[command(about = "Views (pages) of a RUM application and their session counts")]
    Views {
        #[command(subcommand)]
        cmd: ProductAnalyticsViewsCmd,
    },
    #[command(about = "Clicks and custom actions of a RUM application")]
    Actions {
        #[command(subcommand)]
        cmd: ProductAnalyticsActionsCmd,
    },
    #[command(
        about = "Values of one session field, most common first, to build filters",
        after_help = "\
--field is a session field, in lower case with dashes or upper case with underscores:
  url-domain, url-path, platform, environment, app-version, browser-name, os, device-type,
  country-name, city-name, user-id, user-email, account-name, ...
The full list is under \"Filters\" in the cx-product-analytics skill (references/request-bodies.md).

Examples:
  cx product-analytics filter-values --app web-shop --field browser-name
  cx product-analytics filter-values --app web-shop --field country-name --start now-7d"
    )]
    FilterValues {
        #[arg(long, help = "RUM application name")]
        app: String,
        #[arg(
            long,
            help = "Session field, e.g. browser-name, country-name or url-domain (see below)"
        )]
        field: String,
        #[command(flatten)]
        time: commands::product_analytics::TimeRangeArgs,
        #[arg(long, help = "Rows to skip, for paging past the server's page size")]
        offset: Option<u32>,
        #[arg(
            long,
            help = "JSON request body with extra fields such as filters; flags override its values. '-' for stdin"
        )]
        from_file: Option<String>,
    },
    #[command(about = "Saved funnels, funnel conversion, and who converted or dropped")]
    Funnels {
        #[command(subcommand)]
        cmd: ProductAnalyticsFunnelsCmd,
    },
    #[command(about = "Saved pathways and the most common page paths from or to a view")]
    Pathways {
        #[command(subcommand)]
        cmd: ProductAnalyticsPathwaysCmd,
    },
    #[command(about = "Saved heatmaps, the most clicked elements and scroll depth of a view")]
    Heatmaps {
        #[command(subcommand)]
        cmd: ProductAnalyticsHeatmapsCmd,
    },
    #[command(about = "Whether Product Analytics is enabled for the team")]
    Settings {
        #[command(subcommand)]
        cmd: ProductAnalyticsSettingsCmd,
    },
}

#[derive(Subcommand)]
enum ProductAnalyticsApplicationsCmd {
    #[command(about = "List RUM applications with their session and user counts")]
    List {
        #[command(flatten)]
        time: commands::product_analytics::TimeRangeArgs,
    },
}

#[derive(Subcommand)]
enum ProductAnalyticsViewsCmd {
    #[command(
        about = "List the views of an application, most visited first",
        after_help = "\
Examples:
  cx product-analytics views list --app web-shop
  cx product-analytics views list --app web-shop --start 2026-11-01T00:00:00Z --end 2026-11-08T00:00:00Z
  cx product-analytics views list --app web-shop --from-file filters.json   # {\"filters\": [...]}"
    )]
    List {
        #[arg(long, help = "RUM application name")]
        app: String,
        #[command(flatten)]
        time: commands::product_analytics::TimeRangeArgs,
        #[arg(long, help = "Rows to skip, for paging past the server's page size")]
        offset: Option<u32>,
        #[arg(
            long,
            help = "JSON request body with extra fields such as filters; flags override its values. '-' for stdin"
        )]
        from_file: Option<String>,
    },
}

#[derive(Subcommand)]
enum ProductAnalyticsActionsCmd {
    #[command(
        about = "List the clicks or custom actions of an application, most sessions first",
        after_help = "\
Examples:
  cx product-analytics actions list --app web-shop
  cx product-analytics actions list --app web-shop --type custom --start now-7d
  cx product-analytics actions list --app web-shop --action-name-filter named"
    )]
    List {
        #[arg(long, help = "RUM application name")]
        app: String,
        #[arg(
            long = "type",
            value_enum,
            default_value = "click",
            help = "click: clicks the RUM SDK captured; custom: actions the application sends"
        )]
        action_type: commands::product_analytics::api::ActionType,
        #[arg(long, value_enum, help = "Which clicks to include (default: all)")]
        action_name_filter: Option<commands::product_analytics::api::ActionNameFilter>,
        #[command(flatten)]
        time: commands::product_analytics::TimeRangeArgs,
        #[arg(long, help = "Rows to skip, for paging past the server's page size")]
        offset: Option<u32>,
        #[arg(
            long,
            help = "JSON request body with extra fields such as filters; flags override its values. '-' for stdin"
        )]
        from_file: Option<String>,
    },
}

#[derive(Subcommand)]
enum ProductAnalyticsSavedCmd {
    #[command(about = "List saved definitions")]
    List {
        #[arg(long = "app", help = "Only these applications. Repeatable")]
        apps: Vec<String>,
    },
    #[command(about = "Get a saved definition by ID")]
    Get {
        #[arg(help = "Saved ID, a decimal number")]
        id: String,
    },
    #[command(
        about = "Create a saved definition from a JSON file [requires --yes]",
        after_help = "\
The file is the definition itself (name, timeRange, ...), not wrapped in a key.

Examples:
  cx product-analytics funnels create --from-file funnel.json
  cat heatmap.json | cx product-analytics heatmaps create"
    )]
    Create {
        #[arg(
            long,
            default_value = "-",
            help = "JSON file with the definition. '-' for stdin"
        )]
        from_file: String,
    },
    #[command(
        about = "Replace a saved definition with a JSON file [requires --yes]",
        after_help = "\
The file replaces the whole definition: a field missing from it is cleared. id, appName and
createdAt are dropped from the file, so the output of `get` can be edited and sent back.

Examples:
  cx product-analytics funnels update 42 --from-file funnel.json"
    )]
    Update {
        #[arg(help = "Saved ID, a decimal number")]
        id: String,
        #[arg(
            long,
            default_value = "-",
            help = "JSON file with the full definition. '-' for stdin"
        )]
        from_file: String,
    },
    #[command(about = "Delete a saved definition [requires --yes]")]
    Delete {
        #[arg(help = "Saved ID, a decimal number")]
        id: String,
    },
}

#[derive(Subcommand)]
enum ProductAnalyticsFunnelsCmd {
    #[command(flatten)]
    Saved(ProductAnalyticsSavedCmd),
    #[command(
        about = "Run a saved or inline funnel: count and conversion of each step",
        after_help = "\
Pass a saved funnel ID, or an inline request in --from-file:
  {\"query\": {\"appNames\": [\"web-shop\"], \"steps\": [...], \"filters\": [...]}, \"breakdown\": {\"field\": \"PLATFORM\", \"limit\": 5}}
The time range always comes from --start/--end, or from the saved funnel when running one without them.

Examples:
  cx product-analytics funnels query 42
  cx product-analytics funnels query 42 --start now-30d --group-by users
  cx product-analytics funnels query --from-file funnel-query.json --app web-shop"
    )]
    Query {
        #[arg(help = "Saved funnel ID. Omit to run an inline request from --from-file")]
        id: Option<String>,
        #[arg(
            long,
            required_unless_present = "id",
            conflicts_with = "id",
            help = "JSON request body with a \"query\" object. '-' for stdin"
        )]
        from_file: Option<String>,
        #[arg(long, help = "RUM application name; overrides the request's appNames")]
        app: Option<String>,
        #[command(flatten)]
        time: commands::product_analytics::TimeRangeArgs,
        #[arg(
            long,
            value_enum,
            help = "Count sessions (default), users or accounts at each step"
        )]
        group_by: Option<commands::product_analytics::api::FunnelGroupBy>,
    },
    #[command(
        about = "List the users who converted through or dropped out of a funnel",
        after_help = "\
Takes the same funnel input as `funnels query` and evaluates it from --start-step to the
last step. The result holds user names and emails: treat it as personal data.

Examples:
  cx product-analytics funnels matching-users 42 --outcome dropped
  cx product-analytics funnels matching-users 42 --outcome converted --start-step 2 --limit 100"
    )]
    MatchingUsers {
        #[arg(help = "Saved funnel ID. Omit to run an inline request from --from-file")]
        id: Option<String>,
        #[arg(
            long,
            value_enum,
            help = "converted: reached the last step; dropped: reached --start-step but not the last step"
        )]
        outcome: commands::product_analytics::api::FunnelOutcome,
        #[arg(long, help = "1-based step to evaluate from (default 1)")]
        start_step: Option<u32>,
        #[arg(long, help = "Maximum users to return (server default and cap apply)")]
        limit: Option<u32>,
        #[arg(long, help = "Users to skip, for paging")]
        offset: Option<u32>,
        #[arg(
            long,
            required_unless_present = "id",
            conflicts_with = "id",
            help = "JSON request body with a \"query\" object. '-' for stdin"
        )]
        from_file: Option<String>,
        #[arg(long, help = "RUM application name; overrides the request's appNames")]
        app: Option<String>,
        #[command(flatten)]
        time: commands::product_analytics::TimeRangeArgs,
    },
}

#[derive(Subcommand)]
enum ProductAnalyticsPathwaysCmd {
    #[command(flatten)]
    Saved(ProductAnalyticsSavedCmd),
    #[command(
        about = "Run a saved or inline pathway: the most common page paths from or to a view",
        after_help = "\
Examples:
  cx product-analytics pathways query 44
  cx product-analytics pathways query --app web-shop --view /cart --direction backward --pages-count 3"
    )]
    Query {
        #[arg(help = "Saved pathway ID. Omit and pass --app and --view for an inline pathway")]
        id: Option<String>,
        #[arg(long, required_unless_present = "id", help = "RUM application name")]
        app: Option<String>,
        #[arg(
            long,
            required_unless_present = "id",
            help = "View (page) to trace paths from or to"
        )]
        view: Option<String>,
        #[command(flatten)]
        time: commands::product_analytics::TimeRangeArgs,
        #[arg(
            long,
            value_enum,
            help = "Pages after (forward, default) or before (backward) the view"
        )]
        direction: Option<commands::product_analytics::api::PathwayDirection>,
        #[arg(long, help = "Pages in each path (default 5)")]
        pages_count: Option<u32>,
        #[arg(long, help = "Number of paths, most common first (default 20)")]
        limit: Option<u32>,
        #[arg(
            long,
            conflicts_with = "id",
            help = "JSON request body with extra fields such as filters. '-' for stdin"
        )]
        from_file: Option<String>,
    },
}

#[derive(Subcommand)]
enum ProductAnalyticsHeatmapsCmd {
    #[command(flatten)]
    Saved(ProductAnalyticsSavedCmd),
    #[command(
        about = "Run a saved or inline heatmap: the most clicked elements on a view (web only)",
        after_help = "\
Examples:
  cx product-analytics heatmaps query 43
  cx product-analytics heatmaps query --app web-shop --view /checkout --action-name-filter named --top-n 10"
    )]
    Query {
        #[arg(help = "Saved heatmap ID. Omit and pass --app and --view for an inline heatmap")]
        id: Option<String>,
        #[arg(long, required_unless_present = "id", help = "RUM application name")]
        app: Option<String>,
        #[arg(long, required_unless_present = "id", help = "View (page) to query")]
        view: Option<String>,
        #[command(flatten)]
        time: commands::product_analytics::TimeRangeArgs,
        #[arg(
            long,
            value_enum,
            help = "Which clicks to include (default: all, or the saved value)"
        )]
        action_name_filter: Option<commands::product_analytics::api::ActionNameFilter>,
        #[arg(long, help = "Number of elements, most clicked first (default 10)")]
        top_n: Option<u32>,
        #[arg(
            long,
            conflicts_with = "id",
            help = "JSON request body with extra fields such as filters. '-' for stdin"
        )]
        from_file: Option<String>,
    },
    #[command(
        about = "Run a saved or inline scroll map: how many users scrolled to each depth of a view (web only)",
        after_help = "\
Examples:
  cx product-analytics heatmaps scroll-map 43
  cx product-analytics heatmaps scroll-map --app web-shop --view /pricing --start now-7d"
    )]
    ScrollMap {
        #[arg(help = "Saved heatmap ID. Omit and pass --app and --view for an inline scroll map")]
        id: Option<String>,
        #[arg(long, required_unless_present = "id", help = "RUM application name")]
        app: Option<String>,
        #[arg(long, required_unless_present = "id", help = "View (page) to query")]
        view: Option<String>,
        #[command(flatten)]
        time: commands::product_analytics::TimeRangeArgs,
        #[arg(
            long,
            conflicts_with = "id",
            help = "JSON request body with extra fields such as filters. '-' for stdin"
        )]
        from_file: Option<String>,
    },
}

#[derive(Subcommand)]
enum ProductAnalyticsSettingsCmd {
    #[command(about = "Show whether Product Analytics is enabled for the team")]
    Get,
    #[command(
        about = "Turn Product Analytics on or off for the whole team [requires --yes]",
        after_help = "\
Needs the product-analytics:Enable permission.

Examples:
  cx product-analytics settings update --enabled true"
    )]
    Update {
        #[arg(long, required = true, action = clap::ArgAction::Set, help = "true to enable, false to disable")]
        enabled: bool,
    },
}

#[derive(Subcommand)]
enum RumCmd {
    /// List releases with uploaded source maps.
    SourceMaps {
        #[command(subcommand)]
        cmd: RumSourceMapsCmd,
    },
    /// Map a minified stack trace to original files, lines, and code.
    ///
    /// Reads source maps on every call: run it when fixing an error or finding its source,
    /// not for routine error triage.
    #[command(after_help = "\
Frames come from --frame, or from a JSON array read with --from-file (use '-' for stdin).
The array is RUM's error_context.original_stacktrace as-is: [{fileName, lineNumber, columnNumber}].

Examples:
  cx rum stacktrace --application shop --version 1.2.3 --frame https://shop.com/main.js:153:398981
  cx rum stacktrace --application shop --version 1.2.3 --platform android --from-file stack.json
  cat stack.json | cx rum stacktrace --application shop --version 1.2.3 --from-file -")]
    Stacktrace {
        /// RUM application name (version_metadata.app_name).
        #[arg(long)]
        application: String,
        /// Application version the source maps were uploaded for (version_metadata.app_version).
        #[arg(long)]
        version: String,
        /// Platform the source maps were uploaded for: web, android, or ios.
        #[arg(long, default_value = "web")]
        platform: String,
        /// A minified frame as <file>:<line>[:<column>]. Repeat for each frame, top first.
        #[arg(long = "frame")]
        frames: Vec<String>,
        /// JSON file with the frames. Use '-' for stdin.
        #[arg(long, conflicts_with = "frames", required_unless_present = "frames")]
        from_file: Option<String>,
    },
}

#[derive(Subcommand)]
enum RumSourceMapsCmd {
    /// List source map releases, newest first (the API's order).
    List {
        /// Only releases of this RUM application.
        #[arg(long)]
        application: Option<String>,
    },
}

#[derive(Subcommand)]
enum InfraCmd {
    /// Query infrastructure resources.
    #[command(after_help = "\
Examples:
  cx infra resources types
  cx infra resources filters --category Hosts
  cx infra resources list --category Hosts --type EC2_Instances
  cx infra resources health-history \"1001234:host_id=i-abc123\"
  cx infra resources raw-data \"1001234:host_id=i-abc123\"
  cx infra resources config-changes --resource-id \"1001234:host_id=i-abc123\" --from now-24h")]
    Resources {
        #[command(subcommand)]
        cmd: InfraResourcesCmd,
    },
    /// Query and manage infrastructure health rules.
    #[command(after_help = "\
Examples:
  cx infra health-rules list
  cx infra health-rules list --category Kubernetes --type Deployments --page-size 50
  cx infra health-rules get <rule-id>
  cx infra health-rules policies --category Kubernetes --type Deployments
  cx infra health-rules create --from-file rule.json
  cx infra health-rules update <rule-id> --update-mask name,enabled --from-file rule.json
  cx infra health-rules enable <rule-id>
  cx infra health-rules disable <rule-id>
  cx infra health-rules delete <rule-id>")]
    HealthRules {
        #[command(subcommand)]
        cmd: InfraHealthRulesCmd,
    },
}

#[derive(Subcommand)]
enum InfraHealthRulesCmd {
    /// List a page of the team's health rules, sorted by name.
    #[command(after_help = "\
Examples:
  cx infra health-rules list
  cx infra health-rules list --category Kubernetes --type Deployments
  cx infra health-rules list --category Hosts
  cx infra health-rules list --resource-type host_id
  cx infra health-rules list --page-size 50
  cx infra health-rules list --page-size 50 --page-token <token>

--category and --type take the names `cx infra resources types` lists. A rule
itself holds the API's own name for them (its resourceType), which that
command shows too: pass it as --resource-type to filter by it directly.

A page has at most 1000 rules. When more rules exist, the output has a
next-page token: pass it as --page-token to read the next page.

Rules scoped by service, environment or team, and inherited default rules,
are UI-only and not listed.")]
    List {
        #[command(flatten)]
        resource_type: commands::infra::health_rules::ResourceTypeArgs,
        /// Maximum number of rules to return (1–1000).
        #[arg(long, value_parser = clap::value_parser!(u16).range(1..=1000))]
        page_size: Option<u16>,
        /// Opaque token from the previous list response for one profile.
        #[arg(long)]
        page_token: Option<String>,
    },
    /// Get a health rule by ID.
    Get {
        /// Health rule ID.
        id: String,
    },
    /// Create a health rule from a JSON file [requires --yes].
    #[command(after_help = "\
Examples:
  cx infra health-rules create --from-file rule.json
  cx infra health-rules get <rule-id> -o json > rule.json   # then edit and create a copy

The file holds the rule: name, resourceType, policies (find the IDs and the
resourceType with `cx infra health-rules policies`), and optionally enabled,
ruleScope, labels, caseGroupByKeys, caseAutoResolveDisabled.

The fields that only the server sets are removed from the file before it is
sent, so the output of `get` can be used as a template: id, createdAt,
updatedAt, createdBy, modifiedBy, and policyId inside each policy. The removed
fields are named on stderr.")]
    Create {
        /// Path to the JSON rule. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Update selected fields of a health rule from a JSON file [requires --yes].
    #[command(after_help = "\
Examples:
  cx infra health-rules get <rule-id> -o json > rule.json   # then edit rule.json
  cx infra health-rules update <rule-id> --update-mask name --from-file rule.json
  cx infra health-rules update <rule-id> --update-mask ruleScope.filters,labels --from-file rule.json

Only the fields that --update-mask names change; the other fields keep their
stored values, whatever the file holds. Fields: name, resourceType, ruleScope,
ruleScope.filters, ruleScope.excluded, enabled, policies, labels,
caseGroupByKeys, caseAutoResolveDisabled. With policies in the mask, the list
in the file replaces the stored one. A masked field missing from the file is
refused, since the server would clear it; set it to null to clear it on purpose.

The fields that only the server sets are removed from the file before it is
sent, so the output of `get` can be edited and sent back: id, createdAt,
updatedAt, createdBy, modifiedBy, and policyId inside each policy. The removed
fields are named on stderr.")]
    Update {
        /// Health rule ID.
        id: String,
        /// Comma-separated fields to update (for example: name,enabled,ruleScope.filters).
        #[arg(long)]
        update_mask: String,
        /// Path to the JSON rule. Use '-' for stdin.
        #[arg(long, default_value = "-")]
        from_file: String,
    },
    /// Delete a health rule [requires --yes].
    Delete {
        /// Health rule ID.
        id: String,
    },
    /// Enable a health rule [requires --yes].
    Enable {
        /// Health rule ID.
        id: String,
    },
    /// Disable a health rule [requires --yes].
    Disable {
        /// Health rule ID.
        id: String,
    },
    /// List the built-in health policies a rule can run.
    #[command(after_help = "\
Examples:
  cx infra health-rules policies
  cx infra health-rules policies --category Kubernetes --type Deployments
  cx infra health-rules policies --resource-type host_id

A rule names its policies by the IDs this command returns (builtinPolicyId),
and must have the resource type of its policies (resourceType).

THRESHOLD is set only for the policies whose threshold a rule can override.
UNIT says how to read it and an override value: `ratio` is a fraction from 0
to 1 (0.9 is 90%), `millicores` is thousandths of a CPU core (500 is half a
core), `bytes` is bytes (1073741824 is 1 GiB). No unit means a plain number: a
count, minutes or a multiplier, as the policy description says. To override
it, a rule sends THRESHOLD KEY as the semanticKey of its policyCustomization.")]
    Policies {
        #[command(flatten)]
        resource_type: commands::infra::health_rules::ResourceTypeArgs,
    },
}

#[derive(Subcommand)]
enum InfraResourcesCmd {
    /// List the available resource types (category/type pairs).
    Types,
    /// List the attributes resources can be filtered by.
    #[command(after_help = "\
Examples:
  cx infra resources filters
  cx infra resources filters --category Hosts
  cx infra resources filters --category Hosts --type EC2_Instances")]
    Filters {
        /// Limit to one category (discover with `cx infra resources types`).
        #[arg(long)]
        category: Option<String>,

        /// Limit to one resource type within the category.
        #[arg(long)]
        r#type: Option<String>,
    },
    /// List resources, optionally narrowed by category, type or attribute filters.
    #[command(after_help = "\
Examples:
  cx infra resources list --category Hosts --type EC2_Instances
  cx infra resources list --match-all Health=Critical
  cx infra resources list --match-all Region=eu-west-1 --match-all Health=Critical
  cx infra resources list --match-any Name=coredns --match-any Namespace=kube-system
  cx infra resources list --match-all OS=linux --match-any Health=Critical --match-any Region=eu-west-1
  cx infra resources list --match-any Region=eu-west-1,us-east-2
  cx infra resources list --match-all 'Name=*alert*,*processing*'
  cx infra resources list --category Hosts --type EC2_Instances --start-row 100 --end-row 200

Discover what can be filtered with `cx infra resources filters`.")]
    List {
        /// Resource category (discover with `cx infra resources types`).
        #[arg(long)]
        category: Option<String>,

        /// Resource type within the category (discover with `cx infra resources types`).
        #[arg(long)]
        r#type: Option<String>,

        /// Attribute filter as NAME=VALUE[,VALUE...]; repeatable. Every one must
        /// match, and commas require every listed value. Discover names with
        /// `cx infra resources filters`.
        #[arg(long)]
        match_all: Vec<String>,

        /// Attribute filter as NAME=VALUE[,VALUE...]; repeatable. At least one
        /// must match, and commas accept any listed value. Combined with
        /// --match-all by AND.
        #[arg(long)]
        match_any: Vec<String>,

        /// Filter resources by name. Legacy: needs --category and --type, and
        /// cannot be combined with --match-all or --match-any.
        #[arg(
            long,
            requires_all = ["category", "type"],
            conflicts_with_all = ["match_all", "match_any"]
        )]
        name_filter: Option<String>,

        /// Scope filter as key=value; repeatable across different keys, at most
        /// once per key. Keys: service, environment, team. Multiple keys AND together.
        /// Legacy: needs --category and --type, and cannot be combined with
        /// --match-all or --match-any.
        #[arg(
            long,
            requires_all = ["category", "type"],
            conflicts_with_all = ["match_all", "match_any"]
        )]
        scope: Vec<String>,

        /// First row of the page window (0-based; default 0).
        #[arg(long)]
        start_row: Option<i64>,

        /// Row after the last one of the page window, exclusive (default:
        /// start-row + 100). The API rejects windows reaching past row 10,000.
        #[arg(long)]
        end_row: Option<i64>,
    },
    /// Show the daily health status history for one or more resources.
    #[command(after_help = "\
Examples:
  cx infra resources health-history \"1001234:host_id=i-abc\" \"1001234:host_id=i-def\"

At most 100 resource IDs per call.")]
    HealthHistory {
        /// Resource IDs, exactly as returned by `cx infra resources list`.
        #[arg(num_args = 1.., required = true)]
        resource_ids: Vec<String>,
    },
    /// Show which resources changed configuration over a window.
    #[command(after_help = "\
Examples:
  cx infra resources config-changes --resource-id \"1001234:host_id=i-abc\" --from now-24h
  cx infra resources config-changes --resource-id \"1001234:host_id=i-abc\" \
--resource-id \"1001234:host_id=i-def\" --from now-7d --to now-1d

A resource that did not change is absent from the output. One row per resource and source:
a resource reported by two collectors has two independent histories. At most 100 resource IDs.")]
    ConfigChanges {
        #[arg(long = "resource-id", num_args = 1.., required = true)]
        resource_ids: Vec<String>,

        /// Start of the window. Accepts `now-24h` or ISO-8601.
        #[arg(long)]
        from: String,

        /// End of the window (default: now). Accepts `now-1d` or ISO-8601.
        #[arg(long)]
        to: Option<String>,
    },
    /// Compare resource configurations across a window, field by field.
    #[command(after_help = "\
Examples:
  cx infra resources config-diff --resource-id \"1001234:host_id=i-abc\" --from now-24h
  cx infra resources config-diff --resource-id \"1001234:host_id=i-abc\" --from now-7d --to now-1d

Outcomes: changed, unchanged, created, priorStateUnavailable, comparisonUnavailable.
At most 100 resource IDs.

Narrow the window around a single change and --from/--to resolve to the
versions either side of it.")]
    ConfigDiff {
        #[arg(long = "resource-id", num_args = 1.., required = true)]
        resource_ids: Vec<String>,

        /// Start of the window. Accepts `now-24h` or ISO-8601.
        #[arg(long)]
        from: String,

        /// End of the window (default: now). Accepts `now-1d` or ISO-8601.
        #[arg(long)]
        to: Option<String>,
    },
    /// Fetch the raw resource document as JSON.
    #[command(after_help = "\
Examples:
  cx infra resources raw-data \"1001234:host_id=i-abc123\"
  cx infra resources raw-data \"1001234:host_id=i-abc123\" -o json
  cx infra resources raw-data \"1001234:host_id=i-abc123\" --timestamp now-7d

Output carries the document under `raw_data` and the version it actually is
under `version_timestamp`.")]
    RawData {
        /// Resource ID, exactly as returned by `cx infra resources list`.
        resource_id: String,

        /// Return the newest version at or before this time, rather than the
        /// current one. Accepts `now-7d` or ISO-8601, resolved by the CLI to an
        /// RFC 3339 instant at nanosecond precision.
        #[arg(long)]
        timestamp: Option<String>,
    },
}

#[derive(Subcommand)]
enum ServiceCatalogCmd {
    /// List the entity types this account has service-catalog data for.
    EntityTypes,
    /// Show the columns/labels schema for one entity type.
    #[command(after_help = "\
Examples:
  cx service-catalog schema service
  cx service-catalog schema k8s-pod")]
    Schema {
        /// Entity type: service, database, operation, database-operation, jvm,
        /// jvm-gc, k8s-pod, or transaction (also accepts the full
        /// ENTITY_TYPE_* proto name).
        entity_type: String,
    },
    /// List the known entities (e.g. service names) of one entity type.
    #[command(after_help = "\
Examples:
  cx service-catalog entities service")]
    Entities {
        /// Entity type (see `schema` for accepted values).
        entity_type: String,
    },
    /// Count the services or databases under each value of a facet
    /// (environment, cluster, tenant, owner, ...), to list a dimension's
    /// values before filtering by it.
    ///
    /// Each facet counts the entities that pass every other filter but its
    /// own, as in the UI sidebar. Without `--facet`:
    /// environment, health, language and owner for services; environment,
    /// system and owner for databases. environment-type, namespace, cluster,
    /// tenant and related-service are returned only when named.
    #[command(after_help = "\
Examples:
  cx service-catalog facets service
  cx service-catalog facets service --facet cluster --facet tenant
  cx service-catalog facets service --owner team-a --facet environment
  cx service-catalog facets service database --facet environment --cluster eu-1
  cx service-catalog facets service --facet namespace --search payments --top-values 50
  cx service-catalog facets database --facet system --facet related-service --start now-24h

Each facet lists the values of the filter flag of the same name: `facets` and `data` take
--environment, --environment-type, --namespace, --cluster, --tenant, --owner, --language and
--health; `entity-data` takes the first five; `insights` and `insight-drilldown` take
--environment, --owner, --language and --health.")]
    Facets(FacetsArgs),
    /// Get column data (RED metrics, health, resource saturation, dependencies)
    /// across every entity of one type.
    #[command(after_help = "\
Examples:
  cx service-catalog data service --start now-1h --end now --column p99 --column errorRate
  cx service-catalog data k8s-pod --start now-1h --end now --column cpuUtilizationProm --column oomKilled \\
    --sort-column cpuUtilizationProm --page-size 20
  cx service-catalog data service --start now-1h --end now --column p99 \\
    --environment prod --sort-column p99 --sort-order desc --page-size 10
  cx service-catalog data service --start now-1h --end now --column p99 \\
    --sort-column p99 --page-size 50 --page-index 1
  cx service-catalog data operation --start now-1h --end now --column p99 \\
    --filter service_name=<service> --sort-column p99 --page-size 20 --name-search checkout
  cx service-catalog data service --start now-1h --end now --column totalRequests --cluster eu-1,eu-2
  cx service-catalog data service --start now-1h --end now --column p99 --aggregation timeseries \\
    --filter service_name=checkout,cart
  cx service-catalog data service --start now-1h --end now --column p99 --owner team-a
  cx service-catalog data service --start now-1h --end now --column p99 --language go --health critical
  cx service-catalog data service --start now-1h --end now --column totalRequests --span-kind internal

--owner, --language, --health and a --source without spans need --aggregation table.

A metric column (p99, errorRate, ...) lists only the entities with a value for it in the window, so
entities without traffic are left out; --sort-column with --page-size lists them too, last. With a
dimension filter (--environment-type, --namespace, --cluster, --tenant) neither ranking nor
--column health lists them: count them with `facets`.")]
    Data(ServiceCatalogDataArgs),
    /// Get column data for exactly one named entity (drilldown).
    #[command(after_help = "\
Examples:
  cx service-catalog entity-data service checkout --start now-1h --end now --column p99
  cx service-catalog entity-data service checkout --start now-1h --end now --column totalRequests \\
    --span-kind internal
  cx service-catalog entity-data service checkout --start now-1h --end now --column p99 --namespace payments")]
    EntityData(ServiceCatalogEntityDataArgs),
    /// List insights over every entity of one or more types: setup gaps
    /// (missing spans, SLOs, profiling), catalog limits, and behavior changes
    /// after recent deployments.
    ///
    /// Deployment insights currently compare only
    /// the most recently deployed services (by default up to 50, deployed
    /// within 7 days and at least 1 hour ago, skipping very low-traffic
    /// environments); the "eligible changes compared" line shows how many.
    /// Use `entity-insights` to check one service. Deployment insights are
    /// enabled per account; when they are off, none are returned and there is
    /// no coverage line.
    #[command(after_help = "\
Examples:
  cx service-catalog insights service
  cx service-catalog insights service --environment prod --exclude-category deployment
  cx service-catalog insights service --category deployment
  cx service-catalog insights service database --breakdown environment --top-values 5
  cx service-catalog insights service --owner team-a
  cx service-catalog insights service --language go --health critical
  cx service-catalog insights service --archived include")]
    Insights(InsightsArgs),
    /// List the insights of one entity, with the environments each fired in.
    /// For a service, deployment insights also judge its operations and
    /// dependencies.
    #[command(after_help = "\
Examples:
  cx service-catalog entity-insights service checkout
  cx service-catalog entity-insights service checkout --category deployment --environment prod
  cx service-catalog entity-insights database orders --system postgresql")]
    EntityInsights(EntityInsightsArgs),
    /// List the entities behind one insight from `insights`, each with the
    /// environments it is affected in.
    #[command(after_help = "\
Examples:
  cx service-catalog insight-drilldown no-slo service
  cx service-catalog insight-drilldown latency-regression service --scope request-kind=server
  cx service-catalog insight-drilldown missing-runtime-metrics service --scope language=java \\
    --sort name --sort-order asc --page-size 20
  cx service-catalog insight-drilldown no-slo service --owner team-a
  cx service-catalog insight-drilldown no-logs service --breakdown environment --breakdown owner \\
    --top-values 10")]
    InsightDrilldown(InsightDrilldownArgs),
    /// Show one entity's values of a dimension (environments by default)
    /// under one insight from `entity-insights`.
    #[command(after_help = "\
Examples:
  cx service-catalog entity-insight-drilldown no-spans service checkout
  cx service-catalog entity-insight-drilldown operation-regression service checkout \\
    --scope 'operation=GET /cart'
  cx service-catalog entity-insight-drilldown dependency-regression service checkout \\
    --scope database=postgresql/orders")]
    EntityInsightDrilldown(EntityInsightDrilldownArgs),
    /// Archive or unarchive insight types for the whole company.
    #[command(after_help = "\
Examples:
  cx service-catalog insight-types archive --type no-slo --type no-owner --yes
  cx service-catalog insight-types unarchive --type no-slo --yes")]
    InsightTypes {
        #[command(subcommand)]
        cmd: InsightTypesCmd,
    },
}

#[derive(Subcommand)]
enum InsightTypesCmd {
    /// Archive insight types for the whole company [requires --yes].
    ///
    /// `insights` and `entity-insights` then hide them unless `--archived`
    /// asks for them. Prints the company's archived types after the change.
    /// Needs the service-catalog:Update permission.
    Archive(InsightTypesArgs),
    /// Unarchive insight types, so they are shown by default again [requires --yes].
    ///
    /// Prints the company's archived types after the change. Needs the
    /// service-catalog:Update permission.
    Unarchive(InsightTypesArgs),
}

#[derive(Args)]
struct InsightTypesArgs {
    /// Insight type, e.g. `no-slo` or `latency-regression` (also accepts the
    /// full INSIGHT_TYPE_* proto name). Repeatable; at least one required.
    #[arg(long = "type", required = true)]
    types: Vec<String>,
}

/// `--span-kind` of `data` and `entity-data`.
const SPAN_KIND_HELP: &str = "Span kinds the metrics count: incoming (server, consumer), outgoing \
(client, producer), internal, all, or web (server, client); also accepts the full \
SPAN_KIND_CATEGORY_* name. service, operation and transaction only";

#[derive(Args)]
struct ServiceCatalogDataArgs {
    /// Entity type (see `schema` for accepted values).
    entity_type: String,

    /// Start of the time range, before now: `now-1h`, `now - 3d`, or ISO-8601.
    #[arg(long)]
    start: String,

    /// End of the time range: `now`, `now-1h`, `now - 3d`, or ISO-8601.
    #[arg(long)]
    end: String,

    /// Column id to fetch. Repeatable; at least one required. Discover
    /// valid ids with `cx service-catalog schema <entity-type>`.
    #[arg(long = "column", required = true)]
    columns: Vec<String>,

    /// Label to group rows by, on top of the entity identity. Repeatable.
    /// The dimension labels (deployment_environment_type, service_namespace,
    /// k8s_cluster_name, tenant_name) apply to services, databases,
    /// operations, database operations and transactions only, and all but
    /// the cluster fail when the account's metrics do not carry them, as the
    /// API would drop the grouping.
    #[arg(long = "group-by")]
    group_by: Vec<String>,

    /// Filter as label=value1,value2; repeatable across different labels,
    /// at most once per label. Multiple labels combine with AND.
    #[arg(long = "filter")]
    filters: Vec<String>,

    #[command(flatten)]
    dimensions: commands::service_catalog::DimensionFilterArgs,

    #[command(flatten)]
    population: commands::service_catalog::PopulationFilterArgs,

    /// Where services are discovered: spans (the default) or
    /// messaging-client-metrics (also accepts the full SERVICE_SOURCE_* name).
    /// Repeatable or comma-separated. Services only.
    #[arg(long = "source", value_delimiter = ',')]
    sources: Vec<String>,

    #[arg(long, help = SPAN_KIND_HELP)]
    span_kind: Option<String>,

    /// Response shape: `table` (default) or `timeseries`.
    #[arg(long, default_value = "table")]
    aggregation: String,

    /// Rows per page (1-200), ranked by `--sort-column`. `table` aggregation
    /// only.
    #[arg(
        long,
        alias = "limit",
        requires = "sort_column",
        value_parser = clap::value_parser!(i32).range(1..=200)
    )]
    page_size: Option<i32>,

    /// Zero-based page index. Needs `--page-size`.
    #[arg(long, requires = "page_size", value_parser = clap::value_parser!(i32).range(0..))]
    page_index: Option<i32>,

    /// Column id to sort by (one of the `--column` ids, or `name`). Needs
    /// `--page-size`. `table` aggregation only.
    #[arg(long, requires = "page_size")]
    sort_column: Option<String>,

    /// Sort direction: `asc` or `desc` (`desc` when omitted). Needs `--sort-column`.
    #[arg(long, requires = "sort_column")]
    sort_order: Option<String>,

    /// Case-insensitive substring the entity name must contain (2-256
    /// characters). `operation` and `transaction` only.
    #[arg(long)]
    name_search: Option<String>,
}

#[derive(Args)]
struct ServiceCatalogEntityDataArgs {
    /// Entity type (see `schema` for accepted values).
    entity_type: String,

    /// Entity id, exactly as returned by `cx service-catalog entities`.
    entity_id: String,

    /// Start of the time range, before now: `now-1h`, `now - 3d`, or ISO-8601.
    #[arg(long)]
    start: String,

    /// End of the time range: `now`, `now-1h`, `now - 3d`, or ISO-8601.
    #[arg(long)]
    end: String,

    /// Column id to fetch. Repeatable; at least one required. Discover
    /// valid ids with `cx service-catalog schema <entity-type>`.
    #[arg(long = "column", required = true)]
    columns: Vec<String>,

    /// Label to group rows by, on top of the entity identity. Repeatable.
    /// The dimension labels (deployment_environment_type, service_namespace,
    /// k8s_cluster_name, tenant_name) apply to services, databases,
    /// operations, database operations and transactions only, and all but
    /// the cluster fail when the account's metrics do not carry them, as the
    /// API would drop the grouping.
    #[arg(long = "group-by")]
    group_by: Vec<String>,

    /// Filter as label=value1,value2; repeatable across different labels,
    /// at most once per label. Multiple labels combine with AND.
    #[arg(long = "filter")]
    filters: Vec<String>,

    #[command(flatten)]
    dimensions: commands::service_catalog::DimensionFilterArgs,

    #[arg(long, help = SPAN_KIND_HELP)]
    span_kind: Option<String>,

    /// Response shape: `table` (default) or `timeseries`.
    #[arg(long, default_value = "table")]
    aggregation: String,
}

/// `--filter` of `insights` and `insight-drilldown`, which accept a fixed
/// label set rather than the `schema` labels.
const INSIGHT_FILTER_HELP: &str = "Filter as label=value1,value2; repeatable across different \
labels, at most once per label. Multiple labels combine with AND. Accepted labels: \
deployment_environment_name; service_name and service.name for services alone; db_system, \
db.system, db_name and db_namespace for databases alone. Insights do not narrow by cluster, \
namespace, tenant or environment type";

/// `--filter` of `facets`.
const FACETS_FILTER_HELP: &str = "Filter as label=value1,value2; repeatable across different \
labels, at most once per label. Multiple labels combine with AND. Accepted labels: \
deployment_environment_name, deployment_environment_type, k8s_cluster_name, service_name, \
service.name, service_namespace, tenant_name; for databases also db_system, db.system, \
db_name, db_namespace";

/// `--breakdown` of `insights` and `insight-drilldown`.
const BREAKDOWN_HELP: &str = "Break each insight down by a dimension: environment, owner, \
language, db-system, missing-compact-metric, or missing-runtime-metric. Repeatable";

/// `--breakdown-sort` of `insights`, `entity-insights` and `insight-drilldown`.
const BREAKDOWN_SORT_HELP: &str = "Order of breakdown values: `percentage` (default) or `count`";

#[derive(Args)]
struct InsightsArgs {
    /// Entity type(s) (see `schema` for accepted values).
    #[arg(required = true)]
    entity_types: Vec<String>,

    #[arg(long = "filter", help = INSIGHT_FILTER_HELP)]
    filters: Vec<String>,

    #[command(flatten)]
    environment: commands::service_catalog::EnvironmentFilterArgs,

    #[command(flatten)]
    population: commands::service_catalog::PopulationFilterArgs,

    #[command(flatten)]
    selection: InsightSelectionArgs,

    #[arg(long = "breakdown", help = BREAKDOWN_HELP)]
    breakdowns: Vec<String>,

    /// Values to return per breakdown (1-50).
    #[arg(long, value_parser = clap::value_parser!(i32).range(1..=50))]
    top_values: Option<i32>,

    #[arg(long, help = BREAKDOWN_SORT_HELP)]
    breakdown_sort: Option<String>,
}

#[derive(Args)]
struct FacetsArgs {
    /// Entity type(s): service or database (also accepts the full
    /// ENTITY_TYPE_* proto name).
    #[arg(required = true)]
    entity_types: Vec<String>,

    /// Facet to count: environment, environment-type, namespace, cluster,
    /// tenant, owner, language, health (services), system or
    /// related-service (databases); also accepts the full FACET_ID_* name.
    /// Repeatable; when omitted, those the types offer but environment-type,
    /// namespace, cluster, tenant and related-service. A facet the response
    /// leaves out gets a note on stderr saying why. Each lists at most 100
    /// values, related-service at most 50.
    #[arg(long = "facet")]
    facets: Vec<String>,

    #[arg(long = "filter", help = FACETS_FILTER_HELP)]
    filters: Vec<String>,

    #[command(flatten)]
    dimensions: commands::service_catalog::DimensionFilterArgs,

    #[command(flatten)]
    population: commands::service_catalog::PopulationFilterArgs,

    /// Start of the window read from the metrics, before now: by the
    /// environment-type, namespace, cluster, tenant and related-service
    /// facets, and by filters on those labels or on a database's
    /// service_name. `now-1h`, `now - 3d`, or ISO-8601. The other facets
    /// count the whole catalog.
    #[arg(long, default_value = "now-1h")]
    start: String,

    /// End of that window.
    #[arg(long, default_value = "now")]
    end: String,

    /// Only values containing this text, for each named environment-type,
    /// namespace, cluster or tenant facet.
    #[arg(long)]
    search: Option<String>,

    /// Values to return per environment-type, namespace, cluster or tenant
    /// facet (1-100; 10 when omitted).
    #[arg(long, value_parser = clap::value_parser!(i32).range(1..=100))]
    top_values: Option<i32>,
}

#[derive(Args)]
struct EntityInsightsArgs {
    /// Entity type (see `schema` for accepted values).
    entity_type: String,

    /// Entity id, exactly as returned by `cx service-catalog entities`.
    entity_id: String,

    /// The entity's system, e.g. `postgresql`. Required for databases.
    #[arg(long)]
    system: Option<String>,

    /// Environment to consider. Repeatable; all environments when omitted.
    #[arg(long = "environment")]
    environments: Vec<String>,

    #[command(flatten)]
    selection: InsightSelectionArgs,

    /// Environments to list per insight (1-50).
    #[arg(long, value_parser = clap::value_parser!(i32).range(1..=50))]
    top_values: Option<i32>,

    #[arg(long, help = BREAKDOWN_SORT_HELP)]
    breakdown_sort: Option<String>,
}

#[derive(Args)]
struct InsightDrilldownArgs {
    /// Insight type, e.g. `no-slo` or `latency-regression` (also accepts
    /// the full INSIGHT_TYPE_* proto name).
    insight_type: String,

    /// Entity type (see `schema` for accepted values).
    entity_type: String,

    #[arg(long = "filter", help = INSIGHT_FILTER_HELP)]
    filters: Vec<String>,

    #[command(flatten)]
    environment: commands::service_catalog::EnvironmentFilterArgs,

    #[command(flatten)]
    population: commands::service_catalog::PopulationFilterArgs,

    /// The insight's scope, as `insights` prints it: `language=<name>` or
    /// `request-kind=server|consumer`. Required for insights listed once
    /// per language or request kind.
    #[arg(long)]
    scope: Option<String>,

    /// Which entities count as affected: `at-least-one` environment or
    /// `every` environment.
    #[arg(long)]
    environment_match: Option<String>,

    #[arg(long = "breakdown", help = BREAKDOWN_HELP)]
    breakdowns: Vec<String>,

    /// Values to list per breakdown (1-50; 3 when omitted, as on `insights`).
    #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(i32).range(1..=50))]
    top_values: i32,

    #[arg(long, help = BREAKDOWN_SORT_HELP)]
    breakdown_sort: Option<String>,

    /// Sort: percentage, affected-environments, name, or severity.
    #[arg(long)]
    sort: Option<String>,

    /// Sort direction: `asc` or `desc`.
    #[arg(long)]
    sort_order: Option<String>,

    /// Zero-based page index.
    #[arg(long, value_parser = clap::value_parser!(i32).range(0..))]
    page_index: Option<i32>,

    /// Entities per page (1-200; 100 when omitted).
    #[arg(long, default_value_t = 100, value_parser = clap::value_parser!(i32).range(1..=200))]
    page_size: i32,

    /// Case-insensitive substring the entity name must contain.
    #[arg(long)]
    name_search: Option<String>,
}

#[derive(Args)]
struct EntityInsightDrilldownArgs {
    /// Insight type, e.g. `no-spans` or `operation-regression`.
    insight_type: String,

    /// Entity type (see `schema` for accepted values).
    entity_type: String,

    /// Entity id, exactly as returned by `cx service-catalog entities`.
    entity_id: String,

    /// The entity's system, e.g. `postgresql`. Required for databases.
    #[arg(long)]
    system: Option<String>,

    /// Dimension to list: environment, owner, language, db-system,
    /// missing-compact-metric, or missing-runtime-metric.
    #[arg(long, default_value = "environment")]
    dimension: String,

    /// Environment to consider. Repeatable; all environments when omitted.
    #[arg(long = "environment")]
    environments: Vec<String>,

    /// The insight's scope, as `entity-insights` prints it:
    /// `operation=<span name>`, `request-kind=server|consumer`,
    /// `database=<db-system>/<db-namespace>`, or `external-services`.
    /// Required for deployment insights. `language=` scopes are for
    /// `insight-drilldown` only; omit `--scope` here for those.
    #[arg(long)]
    scope: Option<String>,
}

/// Which insights to compute, shared by `insights` and `entity-insights`.
#[derive(Args)]
struct InsightSelectionArgs {
    /// Only this insight type, e.g. `no-slo` or `latency-regression`. Repeatable.
    /// `traffic-drop`, `mix-shift` and `dependency-regression` are opt-in:
    /// returned only when named here, never for `--category deployment`.
    #[arg(long = "type")]
    types: Vec<String>,

    /// Only this category: instrumentation, enablement, configuration,
    /// limits, or deployment. Repeatable. Deployment insights are slower;
    /// request them separately from the others. On `insights` they cover only
    /// the most recently deployed services, not every service.
    #[arg(long = "category")]
    categories: Vec<String>,

    /// Leave out this insight type. Repeatable.
    #[arg(long = "exclude-type")]
    exclude_types: Vec<String>,

    /// Leave out this category. Repeatable.
    #[arg(long = "exclude-category")]
    exclude_categories: Vec<String>,

    /// Archived (dismissed) insight types: `exclude` (default) hides them,
    /// `only` returns just them, `include` returns them with the rest. The
    /// response lists the company's archived types either way.
    #[arg(long)]
    archived: Option<String>,
}

impl InsightSelectionArgs {
    fn as_input(&self) -> commands::service_catalog::InsightSelectionInput<'_> {
        commands::service_catalog::InsightSelectionInput {
            types: &self.types,
            categories: &self.categories,
            excluded_types: &self.exclude_types,
            excluded_categories: &self.exclude_categories,
            archived: self.archived.as_deref(),
        }
    }
}

#[derive(Subcommand)]
enum ProfilingCmd {
    /// List profiled services, ranked by CPU+wall seconds (cpu) or
    /// allocated+heap bytes (memory), highest first.
    #[command(after_help = "\
Examples:
  cx profiling services --category cpu
  cx profiling services --category memory --environment production --limit 5
  cx profiling services --category cpu --limit 20 --offset 20")]
    Services(ProfilingServicesArgs),
    /// Show a profiled service's language and which profile types have data.
    #[command(after_help = "\
Examples:
  cx profiling metadata checkout
  cx profiling metadata checkout --start now-24h")]
    Metadata(ProfilingMetadataArgs),
    /// List the label keys a service's profiles can be filtered by, with
    /// their values.
    #[command(after_help = "\
Examples:
  cx profiling filters checkout --profile-type cpu
  cx profiling filters checkout --profile-type cpu --filter deployment.environment.name=production")]
    Filters(ProfilingFiltersArgs),
    /// Show one profile type's usage over time, split by service, pod, or any
    /// label, keeping the series with the highest totals.
    #[command(after_help = "\
Examples:
  cx profiling metrics checkout --profile-type cpu
  cx profiling metrics checkout --profile-type cpu --sum-by k8s.pod.name --limit 5
  cx profiling metrics checkout --profile-type memory-heap-bytes --sum-by service.version --start now-24h")]
    Metrics(ProfilingMetricsArgs),
    /// Show a decoded flame graph plus the functions with the highest self
    /// value. Large services can take ~40s; avoid a short --http-timeout.
    #[command(after_help = "\
Examples:
  cx profiling flame-graph checkout --profile-type cpu
  cx profiling flame-graph checkout --profile-type cpu --filter k8s.pod.name=checkout-7d9f --top-functions 10
  cx profiling flame-graph checkout --profile-type memory-allocation-bytes --min-node-ratio 0.05 --max-depth 15")]
    FlameGraph(ProfilingFlameGraphArgs),
}

#[derive(Args)]
struct ProfilingServicesArgs {
    /// Ranking category: `cpu` or `memory`.
    #[arg(long)]
    category: String,

    /// Start of the time range: `now`, `now-1h`, `now - 3d`, or ISO-8601.
    #[arg(long, default_value = "now-1h")]
    start: String,

    /// End of the time range: `now`, `now-1h`, `now - 3d`, or ISO-8601.
    #[arg(long, default_value = "now")]
    end: String,

    /// Only services in this `deployment.environment.name`. Repeatable.
    #[arg(long = "environment")]
    environments: Vec<String>,

    /// Max services to return (1-100).
    #[arg(long, default_value_t = 20)]
    limit: u32,

    /// Number of ranked services to skip, for paging.
    #[arg(long, default_value_t = 0)]
    offset: u32,

    /// Include each service's usage time series.
    #[arg(long)]
    include_time_series: bool,
}

#[derive(Args)]
struct ProfilingMetadataArgs {
    /// Service name, as listed by `cx profiling services`.
    service: String,

    /// Start of the time range: `now`, `now-1h`, `now - 3d`, or ISO-8601.
    #[arg(long, default_value = "now-1h")]
    start: String,

    /// End of the time range: `now`, `now-1h`, `now - 3d`, or ISO-8601.
    #[arg(long, default_value = "now")]
    end: String,
}

#[derive(Args)]
struct ProfilingFiltersArgs {
    /// Service name, as listed by `cx profiling services`.
    service: String,

    /// Profile type: cpu, wall, memory-allocation-bytes,
    /// memory-allocation-objects, memory-heap-bytes, or memory-heap-objects.
    #[arg(long)]
    profile_type: String,

    /// Start of the time range: `now`, `now-1h`, `now - 3d`, or ISO-8601.
    #[arg(long, default_value = "now-1h")]
    start: String,

    /// End of the time range: `now`, `now-1h`, `now - 3d`, or ISO-8601.
    #[arg(long, default_value = "now")]
    end: String,

    /// Narrow the values by a filter: `key=v1,v2`, `key!=v1,v2`,
    /// `key:exists`, or `key:not-exists`. Repeatable; filters AND together.
    #[arg(long = "filter")]
    filters: Vec<String>,

    /// Max values listed per key (sorted); the total count is always shown.
    #[arg(long, default_value_t = 50)]
    max_values_per_key: usize,
}

#[derive(Args)]
struct ProfilingMetricsArgs {
    /// Service name, as listed by `cx profiling services`.
    service: String,

    /// Profile type: cpu, wall, memory-allocation-bytes,
    /// memory-allocation-objects, memory-heap-bytes, or memory-heap-objects.
    #[arg(long)]
    profile_type: String,

    /// Start of the time range: `now`, `now-1h`, `now - 3d`, or ISO-8601.
    #[arg(long, default_value = "now-1h")]
    start: String,

    /// End of the time range: `now`, `now-1h`, `now - 3d`, or ISO-8601.
    #[arg(long, default_value = "now")]
    end: String,

    /// Filter: `key=v1,v2`, `key!=v1,v2`, `key:exists`, or `key:not-exists`.
    /// Repeatable; filters AND together.
    #[arg(long = "filter")]
    filters: Vec<String>,

    /// Split series by `service`, `pod`, or any filter key
    /// (see `cx profiling filters`).
    #[arg(long, default_value = "service")]
    sum_by: String,

    /// Max time buckets per series.
    #[arg(long, default_value_t = 60)]
    max_buckets: u32,

    /// Max series to return, highest total first.
    #[arg(long, default_value_t = 10)]
    limit: usize,
}

#[derive(Args)]
struct ProfilingFlameGraphArgs {
    /// Service name, as listed by `cx profiling services`.
    service: String,

    /// Profile type: cpu, wall, memory-allocation-bytes,
    /// memory-allocation-objects, memory-heap-bytes, or memory-heap-objects.
    #[arg(long)]
    profile_type: String,

    /// Start of the time range: `now`, `now-1h`, `now - 3d`, or ISO-8601.
    #[arg(long, default_value = "now-1h")]
    start: String,

    /// End of the time range: `now`, `now-1h`, `now - 3d`, or ISO-8601.
    #[arg(long, default_value = "now")]
    end: String,

    /// Filter: `key=v1,v2`, `key!=v1,v2`, `key:exists`, or `key:not-exists`.
    /// Repeatable; filters AND together.
    #[arg(long = "filter")]
    filters: Vec<String>,

    /// Include kernel frames.
    #[arg(long)]
    show_kernel: bool,

    /// Drop tree nodes below this fraction of the total (>= 0.001, the
    /// server's own prune ratio, and < 1). Top functions always use the
    /// full tree.
    #[arg(long, default_value_t = 0.01)]
    min_node_ratio: f64,

    /// Drop tree nodes deeper than this many levels below the root.
    #[arg(long)]
    max_depth: Option<u32>,

    /// Number of functions to list by self value.
    #[arg(long, default_value_t = 20)]
    top_functions: usize,
}

fn run_product_analytics(
    targets: &[std::sync::Arc<coralogix_cli::execution::ExecutionTarget>],
    cmd: ProductAnalyticsCmd,
    yes: bool,
    agent_mode: bool,
    output: OutputFormat,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + '_>> {
    Box::pin(async move {
        use commands::product_analytics::api::{QueryInput, QueryKind, SavedObjectKind};
        use commands::product_analytics::{run_list_query, run_query};
        match cmd {
            ProductAnalyticsCmd::Applications {
                cmd: ProductAnalyticsApplicationsCmd::List { time },
            } => {
                let (start, end) = time.resolve(false)?;
                let input = QueryInput {
                    start,
                    end,
                    ..Default::default()
                };
                run_list_query(targets, QueryKind::Applications, None, None, &input, output)
                    .await?;
            }
            ProductAnalyticsCmd::Views {
                cmd:
                    ProductAnalyticsViewsCmd::List {
                        app,
                        time,
                        offset,
                        from_file,
                    },
            } => {
                let (start, end) = time.resolve(false)?;
                let input = QueryInput {
                    app_name: Some(app),
                    offset,
                    start,
                    end,
                    ..Default::default()
                };
                run_list_query(
                    targets,
                    QueryKind::Views,
                    None,
                    from_file.as_deref(),
                    &input,
                    output,
                )
                .await?;
            }
            ProductAnalyticsCmd::Actions {
                cmd:
                    ProductAnalyticsActionsCmd::List {
                        app,
                        action_type,
                        action_name_filter,
                        time,
                        offset,
                        from_file,
                    },
            } => {
                if action_type == commands::product_analytics::api::ActionType::Custom
                    && action_name_filter.is_some()
                {
                    anyhow::bail!("--action-name-filter only applies to --type click");
                }
                let (start, end) = time.resolve(false)?;
                let input = QueryInput {
                    app_name: Some(app),
                    action_type: Some(action_type),
                    action_name_filter,
                    offset,
                    start,
                    end,
                    ..Default::default()
                };
                run_list_query(
                    targets,
                    QueryKind::Actions,
                    None,
                    from_file.as_deref(),
                    &input,
                    output,
                )
                .await?;
            }
            ProductAnalyticsCmd::FilterValues {
                app,
                field,
                time,
                offset,
                from_file,
            } => {
                let (start, end) = time.resolve(false)?;
                let input = QueryInput {
                    app_name: Some(app),
                    offset,
                    filter_field: Some(commands::product_analytics::api::filter_field_wire(&field)),
                    start,
                    end,
                    ..Default::default()
                };
                run_list_query(
                    targets,
                    QueryKind::FilterValues,
                    None,
                    from_file.as_deref(),
                    &input,
                    output,
                )
                .await?;
            }
            ProductAnalyticsCmd::Funnels { cmd } => match cmd {
                ProductAnalyticsFunnelsCmd::Saved(cmd) => {
                    run_product_analytics_saved(
                        targets,
                        SavedObjectKind::Funnel,
                        cmd,
                        yes,
                        agent_mode,
                        output,
                    )
                    .await?;
                }
                ProductAnalyticsFunnelsCmd::Query {
                    id,
                    from_file,
                    app,
                    time,
                    group_by,
                } => {
                    let (start, end) = time.resolve(id.is_some())?;
                    let input = QueryInput {
                        start,
                        end,
                        app_name: app,
                        group_by,
                        ..Default::default()
                    };
                    run_query(
                        targets,
                        QueryKind::Funnel,
                        id.as_deref(),
                        from_file.as_deref(),
                        &input,
                        output,
                    )
                    .await?;
                }
                ProductAnalyticsFunnelsCmd::MatchingUsers {
                    id,
                    outcome,
                    start_step,
                    limit,
                    offset,
                    from_file,
                    app,
                    time,
                } => {
                    let (start, end) = time.resolve(id.is_some())?;
                    let input = QueryInput {
                        start,
                        end,
                        app_name: app,
                        outcome: Some(outcome),
                        start_step,
                        limit,
                        offset,
                        ..Default::default()
                    };
                    run_list_query(
                        targets,
                        QueryKind::MatchingUsers,
                        id.as_deref(),
                        from_file.as_deref(),
                        &input,
                        output,
                    )
                    .await?;
                }
            },
            ProductAnalyticsCmd::Pathways { cmd } => match cmd {
                ProductAnalyticsPathwaysCmd::Saved(cmd) => {
                    run_product_analytics_saved(
                        targets,
                        SavedObjectKind::Pathway,
                        cmd,
                        yes,
                        agent_mode,
                        output,
                    )
                    .await?;
                }
                ProductAnalyticsPathwaysCmd::Query {
                    id,
                    app,
                    view,
                    time,
                    direction,
                    pages_count,
                    limit,
                    from_file,
                } => {
                    let (start, end) = time.resolve(id.is_some())?;
                    let input = QueryInput {
                        start,
                        end,
                        app_name: app,
                        view,
                        direction,
                        pages_count,
                        limit,
                        ..Default::default()
                    };
                    run_list_query(
                        targets,
                        QueryKind::Pathways,
                        id.as_deref(),
                        from_file.as_deref(),
                        &input,
                        output,
                    )
                    .await?;
                }
            },
            ProductAnalyticsCmd::Heatmaps { cmd } => match cmd {
                ProductAnalyticsHeatmapsCmd::Saved(cmd) => {
                    run_product_analytics_saved(
                        targets,
                        SavedObjectKind::Heatmap,
                        cmd,
                        yes,
                        agent_mode,
                        output,
                    )
                    .await?;
                }
                ProductAnalyticsHeatmapsCmd::Query {
                    id,
                    app,
                    view,
                    time,
                    action_name_filter,
                    top_n,
                    from_file,
                } => {
                    let (start, end) = time.resolve(id.is_some())?;
                    let input = QueryInput {
                        start,
                        end,
                        app_name: app,
                        view,
                        action_name_filter,
                        top_n,
                        ..Default::default()
                    };
                    run_list_query(
                        targets,
                        QueryKind::Clicks,
                        id.as_deref(),
                        from_file.as_deref(),
                        &input,
                        output,
                    )
                    .await?;
                }
                ProductAnalyticsHeatmapsCmd::ScrollMap {
                    id,
                    app,
                    view,
                    time,
                    from_file,
                } => {
                    let (start, end) = time.resolve(id.is_some())?;
                    let input = QueryInput {
                        start,
                        end,
                        app_name: app,
                        view,
                        ..Default::default()
                    };
                    run_query(
                        targets,
                        QueryKind::ScrollMap,
                        id.as_deref(),
                        from_file.as_deref(),
                        &input,
                        output,
                    )
                    .await?;
                }
            },
            ProductAnalyticsCmd::Settings { cmd } => match cmd {
                ProductAnalyticsSettingsCmd::Get => {
                    commands::product_analytics::run_settings_get(targets, output).await?;
                }
                ProductAnalyticsSettingsCmd::Update { enabled } => {
                    let action = if enabled { "on" } else { "off" };
                    confirm_destructive(
                        &format!("Turn Product Analytics {action} for the whole team?"),
                        yes,
                        agent_mode,
                    )?;
                    commands::product_analytics::run_settings_update(targets, enabled, output)
                        .await?;
                }
            },
        }
        Ok(())
    })
}

async fn run_product_analytics_saved(
    targets: &[std::sync::Arc<coralogix_cli::execution::ExecutionTarget>],
    kind: commands::product_analytics::api::SavedObjectKind,
    cmd: ProductAnalyticsSavedCmd,
    yes: bool,
    agent_mode: bool,
    output: OutputFormat,
) -> Result<()> {
    let label = kind.label();
    match cmd {
        ProductAnalyticsSavedCmd::List { apps } => {
            commands::product_analytics::run_saved_list(targets, kind, &apps, output).await
        }
        ProductAnalyticsSavedCmd::Get { id } => {
            commands::product_analytics::run_saved_get(targets, kind, &id, output).await
        }
        ProductAnalyticsSavedCmd::Create { from_file } => {
            confirm_destructive(
                &format!("Create a Product Analytics {label}?"),
                yes,
                agent_mode,
            )?;
            commands::product_analytics::run_saved_write(targets, kind, &from_file, None, output)
                .await
        }
        ProductAnalyticsSavedCmd::Update { id, from_file } => {
            commands::product_analytics::require_single_target(targets, &id)?;
            confirm_destructive(
                &format!("Replace Product Analytics {label} '{id}'?"),
                yes,
                agent_mode,
            )?;
            commands::product_analytics::run_saved_write(
                targets,
                kind,
                &from_file,
                Some(&id),
                output,
            )
            .await
        }
        ProductAnalyticsSavedCmd::Delete { id } => {
            commands::product_analytics::require_single_target(targets, &id)?;
            confirm_destructive(
                &format!("Delete Product Analytics {label} '{id}'?"),
                yes,
                agent_mode,
            )?;
            commands::product_analytics::run_saved_delete(targets, kind, &id).await
        }
    }
}

/// True when a `--label` (or `--label=...`) appears before the `profiles`
/// token on the command line, where clap may overwrite it with the
/// subcommand's own `--label`.
/// Run a `cx setup` subcommand. The hidden alias under `integrations` lands here too.
async fn run_setup(
    cmd: SetupCmd,
    targets: &[std::sync::Arc<coralogix_cli::execution::ExecutionTarget>],
    output: OutputFormat,
    yes: bool,
    agent_mode: bool,
) -> Result<()> {
    match cmd {
        SetupCmd::List { integration } => {
            commands::setup::run_list(targets, &integration, output).await?;
        }
        SetupCmd::Get { integration, run } => {
            commands::setup::run_get(targets, &integration, &run, output).await?;
        }
        SetupCmd::Start {
            integration,
            flow,
            name,
        } => {
            commands::setup::run_start(
                targets,
                &integration,
                flow.as_deref(),
                name.as_deref(),
                output,
            )
            .await?;
        }
        SetupCmd::Name {
            integration,
            run,
            name,
            clear: _,
        } => {
            commands::setup::run_set_name(targets, &integration, &run, name.as_deref(), output)
                .await?;
        }
        SetupCmd::Flow {
            integration,
            run,
            flow,
        } => {
            commands::setup::run_set_flow(targets, &integration, &run, &flow, output).await?;
        }
        SetupCmd::Update {
            integration,
            run,
            node,
            status,
            waiting_on,
            reason,
            details,
        } => {
            commands::setup::run_update(
                targets,
                &integration,
                &run,
                &node,
                commands::setup::NodeUpdateArgs {
                    status: &status,
                    waiting_on: waiting_on.as_deref(),
                    reason: reason.as_deref(),
                    details: details.as_deref(),
                },
                output,
            )
            .await?;
        }
        SetupCmd::Reset { integration, run } => {
            confirm_destructive(
                &format!("Delete the {integration} run {run}? Its progress is lost."),
                yes,
                agent_mode,
            )?;
            commands::setup::run_reset(targets, &integration, &run).await?;
        }
        SetupCmd::Open {
            integration,
            run,
            no_browser,
        } => {
            commands::setup::run_open(targets, &integration, run.as_deref(), no_browser).await?;
        }
    }
    Ok(())
}

fn label_flag_precedes_profiles(args: impl IntoIterator<Item = String>) -> bool {
    let args: Vec<String> = args.into_iter().collect();
    let Some(profiles_at) = args
        .iter()
        .position(|arg| arg == "profiles" || arg == "profile")
    else {
        return false;
    };
    args[..profiles_at]
        .iter()
        .any(|arg| arg == "--label" || arg.starts_with("--label="))
}

#[cfg(test)]
mod label_position_tests {
    use super::label_flag_precedes_profiles;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn label_before_profiles_is_detected_in_both_spellings() {
        assert!(label_flag_precedes_profiles(argv(&[
            "--label", "prod", "profiles", "list"
        ])));
        assert!(label_flag_precedes_profiles(argv(&[
            "--label=prod",
            "profiles",
            "add",
            "x"
        ])));
        assert!(label_flag_precedes_profiles(argv(&[
            "-p", "a", "--label", "b", "profile", "list"
        ])));
    }

    #[test]
    fn label_after_profiles_or_absent_is_not_flagged() {
        assert!(!label_flag_precedes_profiles(argv(&[
            "profiles", "list", "--label", "prod"
        ])));
        assert!(!label_flag_precedes_profiles(argv(&[
            "profiles", "labels", "add", "x", "--label", "y"
        ])));
        assert!(!label_flag_precedes_profiles(argv(&[
            "--read-only",
            "profiles",
            "list"
        ])));
        assert!(!label_flag_precedes_profiles(argv(&[
            "alerts", "list", "--label", "prod"
        ])));
    }
}

#[cfg(all(test, target_os = "macos"))]
mod profile_migration_tests {
    use clap::Parser;

    use super::{ProfilesCli, ProfilesCmd, ProfilesTopLevel};

    #[test]
    fn profiles_migrate_is_available_on_macos() {
        let cli = ProfilesCli::try_parse_from(["cx", "profiles", "migrate"])
            .expect("migrate command should parse on macOS");
        let ProfilesTopLevel::Profiles { cmd } = cli.command;
        assert!(matches!(cmd, ProfilesCmd::Migrate));
    }
}

fn should_migrate_profiles_command(command: &ProfilesCmd) -> bool {
    !matches!(command, ProfilesCmd::Delete { .. })
}

/// Rejects `-o visualize` on a command that cannot draw, and its flags without it.
fn check_visualize(command: &Commands, visualize: bool) -> Result<()> {
    let (flags, extra) = match command {
        Commands::Logs { visualize, .. }
        | Commands::Metrics {
            cmd: MetricsCmd::Query { visualize, .. } | MetricsCmd::QueryRange { visualize, .. },
        } => (visualize, None),
        Commands::Spans {
            visualize, trace, ..
        } => (visualize, trace.as_ref().map(|_| "--trace")),
        Commands::Dashboards {
            cmd:
                DashboardsCmd::Get {
                    visualize,
                    range,
                    widget,
                    ..
                },
        } => (
            visualize,
            widget.as_ref().map(|_| "--widget").or(range.used()),
        ),
        Commands::Cases {
            cmd: CasesCmd::Get { visualize, .. },
        } => (visualize, None),
        Commands::Views {
            cmd: ViewsCmd::Get {
                visualize, range, ..
            },
        }
        | Commands::Alerts {
            cmd: AlertsCmd::Get {
                visualize, range, ..
            },
        } => (visualize, range.used()),
        _ if visualize => bail!(entry::UNSUPPORTED),
        _ => return Ok(()),
    };
    match flags.used().or(extra) {
        Some(flag) if !visualize => bail!("{flag} needs -o visualize"),
        _ => Ok(()),
    }
}

/// Runs a command that `check_visualize` accepted, drawing its result.
async fn run_visualize(
    targets: &[std::sync::Arc<coralogix_cli::execution::ExecutionTarget>],
    command: Commands,
    strict_default: bool,
) -> Result<()> {
    match command {
        Commands::Logs {
            query,
            start,
            end,
            tier,
            query_options,
            mut visualize,
            ..
        } => {
            visualize.strict = query_options
                .with_config_default(strict_default)
                .strict_fields_validation;
            entry::logs(targets, &query, tier, &start, &end, &visualize).await
        }
        Commands::Spans {
            query,
            start,
            end,
            tier,
            trace,
            query_options,
            mut visualize,
            ..
        } => {
            visualize.strict = query_options
                .with_config_default(strict_default)
                .strict_fields_validation;
            entry::spans(
                targets,
                query.as_deref(),
                trace.as_deref(),
                tier,
                &start,
                &end,
                &visualize,
            )
            .await
        }
        Commands::Metrics { cmd } => match cmd {
            MetricsCmd::Query {
                expr,
                time,
                visualize,
            } => entry::metrics_instant(targets, &expr, time.as_deref(), &visualize).await,
            MetricsCmd::QueryRange {
                expr,
                start,
                end,
                step,
                visualize,
            } => {
                entry::metrics_range(targets, &expr, &start, &end, step.as_deref(), &visualize)
                    .await
            }
            _ => bail!(entry::UNSUPPORTED),
        },
        Commands::Views {
            cmd:
                ViewsCmd::Get {
                    id,
                    range,
                    visualize,
                },
        } => entry::view(targets, &id, &range, &visualize).await,
        Commands::Dashboards {
            cmd:
                DashboardsCmd::Get {
                    dashboard_id,
                    widget,
                    range,
                    visualize,
                },
        } => {
            entry::dashboard(
                targets,
                &dashboard_id,
                widget.as_deref(),
                &range,
                &visualize,
            )
            .await
        }
        Commands::Cases {
            cmd: CasesCmd::Get { id, visualize },
        } => entry::case(targets, &id, &visualize).await,
        Commands::Alerts {
            cmd:
                AlertsCmd::Get {
                    alert_id,
                    range,
                    visualize,
                },
        } => entry::alert(targets, &alert_id, &range, &visualize).await,
        _ => bail!(entry::UNSUPPORTED),
    }
}

fn should_migrate_command(command: &Commands) -> bool {
    !matches!(
        command,
        Commands::Profiles {
            cmd: ProfilesCmd::Delete { .. }
        }
    )
}

#[cfg(test)]
mod managed_profile_migration_tests {
    use clap::Parser;

    use super::{
        should_migrate_command, should_migrate_profiles_command, Cli, ProfilesCli, ProfilesTopLevel,
    };

    #[test]
    fn profiles_delete_skips_the_startup_migration_with_and_without_global_flags() {
        let plain = Cli::try_parse_from(["cx", "profiles", "delete", "broken"])
            .expect("plain profiles delete parses");
        let with_global_flag =
            Cli::try_parse_from(["cx", "--read-only", "profiles", "delete", "broken"])
                .expect("profiles delete with a global flag parses");

        assert!(!should_migrate_command(&plain.command));
        assert!(!should_migrate_command(&with_global_flag.command));

        let early = ProfilesCli::try_parse_from(["cx", "profiles", "delete", "broken"])
            .expect("early profiles delete parses");
        let ProfilesTopLevel::Profiles { cmd } = early.command;
        assert!(!should_migrate_profiles_command(&cmd));
    }
}

/// Block `cx deployments event` when a selected profile (or the default
/// profile, with none selected) has `read_only = true`, however the ingress
/// URL is chosen. A profile that does not load does not block, as for other
/// writes.
fn enforce_deployments_profile_read_only(cli: &Cli, global_cfg: &config::Config) -> Result<()> {
    let labels = config::parse_given_label_args(&cli.label)?;
    let mut names = config::select_profile_names(&cli.profile, &labels)?;
    if names.is_empty() {
        names.push(global_cfg.default_profile.clone());
    }
    let blocked: Vec<String> = names
        .iter()
        .filter(|name| {
            config::load_profile(name)
                .map(|profile| profile.read_only)
                .unwrap_or(false)
        })
        .map(|name| {
            let path = config::profile_file(name)
                .map(|path| path.display().to_string())
                .unwrap_or_else(|_| format!("~/.cx/profiles/{name}.toml"));
            format!("{name} ({path})")
        })
        .collect();
    if !blocked.is_empty() {
        bail!(
            "Write operation 'event' is blocked in read-only mode: read_only = true in profile TOML for profile{}: {}.",
            if blocked.len() == 1 { "" } else { "s" },
            blocked.join(", "),
        );
    }
    Ok(())
}

/// The ingress base URL for `cx deployments event`: from --region / CX_REGION,
/// else from the one selected profile's region. The profile's key is not read.
fn deployments_ingress_url(
    cli: &Cli,
    matches: &clap::ArgMatches,
    global_cfg: &config::Config,
) -> Result<String> {
    Ok(commands::deployments::api::ingress_endpoint(
        &deployments_api_url(cli, matches, global_cfg)?,
    )?)
}

/// The API base URL of the one team a deployments command talks to: from
/// --region / CX_REGION, else from the one selected profile's region.
fn deployments_api_url(
    cli: &Cli,
    matches: &clap::ArgMatches,
    global_cfg: &config::Config,
) -> Result<String> {
    let profile_from_cli = matches.value_source("profile") == Some(ValueSource::CommandLine);
    let region_from_cli = matches.value_source("region") == Some(ValueSource::CommandLine);
    let region = match cli.region.as_deref() {
        Some(region) if region_from_cli || !profile_from_cli => region.parse::<config::Region>()?,
        _ => {
            if cli.profile.len() > 1 || !cli.label.is_empty() {
                bail!("cx deployments sends to one team: pass a single --profile, or --region");
            }
            let name = cli
                .profile
                .first()
                .cloned()
                .unwrap_or_else(|| global_cfg.default_profile.clone());
            let profile = config::load_profile(&name).map_err(|e| {
                anyhow::anyhow!(
                    "cannot read profile '{name}' for its region ({e}). Pass --region <region> \
                     or --ingress-url <url>"
                )
            })?;
            profile.region
        }
    };
    Ok(region.api_endpoint().to_string())
}

#[tokio::main]
async fn main() -> Result<()> {
    // Handle shell completions before any stdout output.
    // When the COMPLETE env var is set (e.g. `COMPLETE=zsh cx`), this generates
    // completion scripts and exits. Otherwise it is a no-op.
    CompleteEnv::with_factory(completion_command).complete();

    rustls::crypto::ring::default_provider()
        .install_default()
        .expect("Failed to install rustls crypto provider");

    // Kick off the background version check.  The result is written to
    // ~/.cx/state.json and read back on the next command invocation.
    // For fast local commands the task may be cancelled before it finishes
    // writing (intentional race — same model as `gh`); API commands take long
    // enough that the fetch always completes in time.
    let _update_task = tokio::spawn(update_check::fetch_if_stale());

    // Check if this is a profiles command - use separate parser without global API flags.
    // Only works when `profiles` is the first arg (no global flags before it).
    if matches!(
        std::env::args().nth(1).as_deref(),
        Some("profiles" | "profile")
    ) {
        let profile_matches = ProfilesCli::command().get_matches();
        let profiles_cli = ProfilesCli::from_arg_matches(&profile_matches)?;
        let ProfilesTopLevel::Profiles { cmd } = profiles_cli.command;
        // Deleting is how a user removes a profile that cannot be migrated.
        if should_migrate_profiles_command(&cmd) {
            config::migrate_managed_profiles_to_os_store()?;
        }
        let result = match cmd {
            ProfilesCmd::List { label } => commands::profiles::run_list(label),
            ProfilesCmd::Add {
                name,
                name_flag,
                url,
                region,
                api_key,
                oauth,
                signup,
                force,
                set_default,
                disable_olly,
                label,
            } => {
                commands::profiles::run_add(commands::profiles::AddArgs {
                    name: name.or(name_flag),
                    url,
                    region,
                    api_key,
                    oauth,
                    signup,
                    force,
                    set_default,
                    disable_olly,
                    quick: false,
                    labels: (!label.is_empty()).then_some(label),
                })
                .await
            }
            ProfilesCmd::Refresh { name } => commands::profiles::run_refresh(name).await,
            ProfilesCmd::Delete { name, force } => commands::profiles::run_delete(name, force),
            ProfilesCmd::SetDefault { name } => commands::profiles::run_set_default(name),
            #[cfg(target_os = "macos")]
            ProfilesCmd::Migrate => commands::profiles::run_migrate(),
            ProfilesCmd::Labels { cmd } => cmd.run(),
        };
        update_check::maybe_print_notice(OutputFormat::Text);
        return result;
    }
    // When global flags precede `profiles` (e.g. `cx --read-only profiles list`),
    // the early check above misses it. The main Cli parser handles it below.

    let mut cmd = cli_command();
    if banner::should_show() {
        cmd = cmd.before_help(banner::render()).help_template(
            "{before-help}\n{usage-heading} {usage}{after-help}\n\n\x1b[1m\x1b[4mGlobal Options:\x1b[0m\n{options}",
        );
    }

    let matches = cmd.get_matches();
    if let Some(name) = matches.subcommand_name() {
        experimental::check_command(name)?;
    }
    let cli = Cli::from_arg_matches(&matches)?;
    let visualize = cli.output == Some(OutputArg::Visualize);
    check_visualize(&cli.command, visualize)?;
    let explicit_output = cli.output.and_then(OutputArg::format);
    // A managed credential-storage policy applies before every executed CLI
    // command, including local commands that do not otherwise resolve API
    // credentials (such as `cx profiles list`). `cx profiles delete` is
    // exempt: it is how a user removes a profile that cannot be migrated.
    if should_migrate_command(&cli.command) {
        config::migrate_managed_profiles_to_os_store()?;
    }
    let yes = cli.yes;
    // Load global config early for read-only / risky / olly gating.
    let global_cfg_early = config::load_config().unwrap_or_default();

    let managed_read_only = managed_policy::requires_read_only()?;
    let mut read_only_sources = Vec::new();
    if cli.read_only {
        read_only_sources.push("the --read-only flag".to_string());
    }
    if safety::env_is_truthy("CX_READ_ONLY") {
        read_only_sources.push("the CX_READ_ONLY environment variable".to_string());
    }
    if global_cfg_early.read_only {
        let path = config::config_file()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|_| "~/.cx/config.toml".to_string());
        read_only_sources.push(format!("read_only = true in {path}"));
    }
    if managed_read_only {
        read_only_sources.push("a managed administrator policy".to_string());
    }
    let read_only = !read_only_sources.is_empty();
    let no_console_link = cli.no_console_link
        || safety::env_is_truthy("CX_NO_CONSOLE_LINK")
        || global_cfg_early.no_console_link;
    if read_only {
        safety::enforce_read_only_with_reason(
            &safety::get_subcommand_path(&matches),
            &read_only_sources.join("; "),
        )?;
    }

    if matches!(cli.command, Commands::Context { .. }) && cli.profile.len() > 1 {
        bail!(commands::context::MULTI_PROFILE_MESSAGE);
    }

    // Risky command gating (iam, archive write operations).
    if cli.command.is_risky() && !global_cfg_early.allow_risky_commands {
        if let Some(leaf) = safety::get_leaf_subcommand_name(&matches) {
            if safety::is_write_verb(&leaf) {
                bail!(
                    "Risky write operation blocked by global configuration.\n\
                     Set allow_risky_commands = true in ~/.cx/config.toml to enable."
                );
            }
        }
    }

    // Olly gating (every `cx olly` subcommand).
    if cli.command.is_olly() && !global_cfg_early.olly_enabled {
        bail!(
            "The Olly AI assistant is currently disabled in your global configuration.\n\
             To enable it, set olly_enabled = true in ~/.cx/config.toml."
        );
    }

    // Profiles command is usually handled by the early ProfilesCli parser above,
    // but when global flags precede `profiles` (e.g. `cx --read-only profiles list`),
    // it falls through to here.
    if let Commands::Profiles { cmd } = cli.command {
        // `list`, `add` and the `labels` verbs define their own `--label`, with
        // the same id as the global selector. Clap fills the global value from
        // the deepest subcommand, so a `--label` typed before `profiles` is
        // overwritten whenever the subcommand also gets one, and ignored by the
        // subcommands that have no use for it. Refuse both cases with the fix
        // instead of dropping a label silently.
        let label_before_profiles = label_flag_precedes_profiles(std::env::args().skip(1));
        // Only the subcommands that own a `--label` may see `cli.label` set:
        // for them it is their own value, copied up by clap. `labels get` and
        // `labels clear` have none, so a `--label` there is a stray global.
        let owns_label_flag = matches!(
            cmd,
            ProfilesCmd::List { .. }
                | ProfilesCmd::Add { .. }
                | ProfilesCmd::Labels {
                    cmd: ProfileLabelsCmd::Add { .. }
                        | ProfileLabelsCmd::Remove { .. }
                        | ProfileLabelsCmd::Set { .. }
                }
        );
        if label_before_profiles || (!cli.label.is_empty() && !owns_label_flag) {
            bail!(
                "`--label` selects profiles for fan-out and does not apply to `cx profiles` itself.\n\
                 Put it after the subcommand to filter or tag:\n\
                   cx profiles list --label <label>\n\
                   cx profiles add <name> --label <label>\n\
                   cx profiles labels add <name> --label <label>"
            );
        }
        let result = match cmd {
            ProfilesCmd::List { label } => commands::profiles::run_list(label),
            ProfilesCmd::Add {
                name,
                name_flag,
                url,
                region,
                api_key,
                oauth,
                signup,
                force,
                set_default,
                disable_olly,
                label,
            } => {
                commands::profiles::run_add(commands::profiles::AddArgs {
                    name: name.or(name_flag),
                    url,
                    region,
                    api_key,
                    oauth,
                    signup,
                    force,
                    set_default,
                    disable_olly,
                    quick: false,
                    labels: (!label.is_empty()).then_some(label),
                })
                .await
            }
            ProfilesCmd::Refresh { name } => commands::profiles::run_refresh(name).await,
            ProfilesCmd::Delete { name, force } => commands::profiles::run_delete(name, force),
            ProfilesCmd::SetDefault { name } => commands::profiles::run_set_default(name),
            #[cfg(target_os = "macos")]
            ProfilesCmd::Migrate => commands::profiles::run_migrate(),
            ProfilesCmd::Labels { cmd } => cmd.run(),
        };
        update_check::maybe_print_notice(OutputFormat::Text);
        return result;
    }

    // Deployment events authenticate with a send key, not the profile's key:
    // only the profile's region is read.
    if let Commands::Deployments {
        cmd: DeploymentsCmd::Event(ref event_cli),
    } = cli.command
    {
        enforce_deployments_profile_read_only(&cli, &global_cfg_early)?;
        let output = explicit_output.unwrap_or(global_cfg_early.default_output_format);
        let ingress_url = match (&event_cli.ingress_url, event_cli.dry_run) {
            (Some(url), _) => Some(url.clone()),
            (None, true) => None,
            (None, false) => Some(deployments_ingress_url(&cli, &matches, &global_cfg_early)?),
        };
        let result = commands::deployments::run_event(commands::deployments::RunOptions {
            event: &event_cli.event,
            dry_run: event_cli.dry_run,
            ingress_url: ingress_url.as_deref(),
            send_key_file: event_cli.send_key_file.as_deref(),
            output,
            http_timeout: cli.http_timeout.map(std::time::Duration::from_secs),
        })
        .await;
        update_check::maybe_print_notice(output);
        return result;
    }

    // The gate reads with --query-key-file and sends with --send-key-file;
    // the profile is used only for its region.
    if let Commands::Deployments {
        cmd: DeploymentsCmd::Gate(ref gate_cli),
    } = cli.command
    {
        let output = explicit_output.unwrap_or(global_cfg_early.default_output_format);
        let api_url = match (&gate_cli.gate.api_url, &gate_cli.gate.input) {
            (Some(url), _) => Some(url.clone()),
            (None, Some(_)) => None,
            (None, None) => match deployments_api_url(&cli, &matches, &global_cfg_early) {
                Ok(url) => Some(url),
                Err(e) => {
                    eprintln!("warning: {e:#}");
                    None
                }
            },
        };
        // A read-only profile keeps the gate from sending its event, as for
        // `cx deployments event`; the check itself still runs.
        let send_blocked = gate_cli
            .gate
            .send_key_file
            .as_ref()
            .and_then(|_| enforce_deployments_profile_read_only(&cli, &global_cfg_early).err())
            .map(|e| e.to_string());
        let result =
            commands::deployments::gate::run_gate(commands::deployments::gate::GateOptions {
                args: &gate_cli.gate,
                api_url,
                send_blocked,
                output,
                http_timeout: cli.http_timeout.map(std::time::Duration::from_secs),
            })
            .await;
        update_check::maybe_print_notice(output);
        return result;
    }

    // Docs commands fetch public documentation — no API credentials.
    if let Commands::Docs { ref cmd } = cli.command {
        let global_config = config::load_config().unwrap_or_default();
        let output = explicit_output.unwrap_or(global_config.default_output_format);
        let result = match cmd {
            DocsCmd::Search { query, limit } => {
                commands::docs::run_search(query, *limit, output).await
            }
            DocsCmd::Fetch { suffix } => commands::docs::run_fetch(suffix, output).await,
        };
        update_check::maybe_print_notice(output);
        return result;
    }

    // Cleanup command doesn't need API credentials.
    if let Commands::Cleanup = cli.command {
        let result = commands::cleanup::run();
        update_check::maybe_print_notice(OutputFormat::Text);
        return result;
    }

    // Init chains profile setup + skills install locally - no API credentials
    // up front (the profile step acquires them). Handled before credential
    // resolution, like profiles/skills.
    if let Commands::Init {
        url,
        oauth,
        signup,
        no_skills,
        global_skills,
        local_skills,
        agents,
        install_completions,
    } = cli.command
    {
        update_check::suppress_skills_refresh();
        let scope = if global_skills {
            Some(commands::skills::SkillsScope::Global)
        } else if local_skills {
            Some(commands::skills::SkillsScope::Local)
        } else {
            None
        };
        let result = commands::init::run_init(commands::init::InitArgs {
            url,
            region: cli.region,
            api_key: cli.api_key,
            oauth,
            signup,
            install_skills: !no_skills,
            agents,
            scope,
            install_completions,
        })
        .await;
        update_check::maybe_print_notice(OutputFormat::Text);
        return result;
    }

    // Skills install shells out to npx locally - no API credentials.
    if let Commands::Skills { cmd } = cli.command {
        update_check::suppress_skills_refresh();
        let SkillsCmd::Install {
            global,
            local,
            agents,
            interactive,
        } = cmd
        else {
            // No notice: this runs detached, with no terminal.
            return commands::skills::run_auto_refresh();
        };
        let result = if interactive {
            commands::skills::run_advanced_install()
        } else {
            let scope = if global {
                Some(commands::skills::SkillsScope::Global)
            } else if local {
                Some(commands::skills::SkillsScope::Local)
            } else {
                None
            };
            // The explicit command always (re)installs to update, so the
            // outcome is uninteresting here — only init branches on it.
            commands::skills::run_install(commands::skills::InstallOptions {
                scope,
                agents,
                skip_if_installed: false,
            })
            .map(|_| ())
        };
        update_check::maybe_print_notice(OutputFormat::Text);
        return result;
    }

    // Schema command doesn't need API credentials - outputs command tree as JSON.
    // The _meta.update block is already embedded in the JSON output for toon mode;
    // the stderr notice covers TTY human users (or plain text for toon mode).
    if let Commands::Schema = cli.command {
        let result = commands::schema::run(cli_command());
        let output = explicit_output.unwrap_or(OutputFormat::Text);
        update_check::maybe_print_notice(output);
        return result;
    }

    // Completions commands don't need API credentials.
    if let Commands::Completions { cmd } = cli.command {
        let result = match cmd {
            CompletionsCmd::Generate { shell } => {
                commands::completions::run_generate(shell, &mut cli_command())
            }
            CompletionsCmd::Install { shell, path } => {
                commands::completions::run_install(shell, path)
            }
            CompletionsCmd::Refresh => commands::completions::run_refresh(cli_command),
        };
        update_check::maybe_print_notice(OutputFormat::Text);
        return result;
    }

    // Dataprime list/show don't need API credentials - handle them early.
    if let Commands::Dataprime { ref cmd } = cli.command {
        if matches!(cmd, DataprimeCmd::List { .. } | DataprimeCmd::Show { .. }) {
            let global_config = config::load_config().unwrap_or_default();
            let output = explicit_output.unwrap_or(global_config.default_output_format);
            let result = match cmd {
                DataprimeCmd::List { filter, name } => {
                    commands::dataprime::run_list(*filter, name.as_deref(), output)
                }
                DataprimeCmd::Show { name } => commands::dataprime::run_help(name, output),
                // Query needs credentials - handled in the main match below.
                DataprimeCmd::Query { .. } => unreachable!(),
            };
            update_check::maybe_print_notice(output);
            return result;
        }
        // DataprimeCmd::Query needs credentials - fall through.
    }

    // When the user names a profile explicitly via --profile but did NOT pass
    // --api-key / --region on the command line, suppress the corresponding
    // env-var value (CX_API_KEY / CX_REGION) so the profile's own stored
    // credentials and region are used instead.
    let profile_from_cli = matches.value_source("profile") == Some(ValueSource::CommandLine)
        || matches.value_source("label") == Some(ValueSource::CommandLine);
    let api_key_from_cli = matches.value_source("api_key") == Some(ValueSource::CommandLine);
    let region_from_cli = matches.value_source("region") == Some(ValueSource::CommandLine);
    let effective_api_key: Option<&str> = if profile_from_cli && !api_key_from_cli {
        None
    } else {
        cli.api_key.as_deref()
    };
    let effective_region: Option<&str> = if profile_from_cli && !region_from_cli {
        None
    } else {
        cli.region.as_deref()
    };

    // Turn --profile and --label into the list of profile names to run
    // against. Empty means "the default profile". A `--label` on the command
    // line chooses the targets by itself: a CX_PROFILE from the environment
    // must not sneak in as an extra target, the same way it must not override
    // an explicit `-p`.
    let label_from_cli = matches.value_source("label") == Some(ValueSource::CommandLine);
    // `--label ""` (an unset shell variable) must not fall back to the
    // default profile, which may be the wrong team.
    let wanted_labels = config::parse_given_label_args(&cli.label)?;
    let profile_from_env = matches.value_source("profile") == Some(ValueSource::EnvVariable);
    let explicit_profiles: &[String] = if label_from_cli && profile_from_env {
        &[]
    } else {
        &cli.profile
    };
    let selected_profiles = match config::select_profile_names(explicit_profiles, &wanted_labels) {
        Ok(names) => names,
        Err(error) => {
            // The message already names the fix (`cx profiles list`, `cx
            // profiles add --label`); exit here so it is not printed twice.
            eprintln!("{error}");
            std::process::exit(1);
        }
    };

    // Before the read-only filter below can narrow a label's profiles to one.
    if matches!(cli.command, Commands::Context { .. }) && selected_profiles.len() > 1 {
        bail!(commands::context::MULTI_PROFILE_MESSAGE);
    }

    // Per-profile read-only mode rejects writes only for that profile. Keep
    // executing against the writable targets, matching normal fan-out partial
    // failure behavior. A profile that cannot be loaded is left to
    // `resolve_all` below, which reports its configuration error with the
    // usual guidance.
    let command_path = safety::get_subcommand_path(&matches);
    let is_write = safety::is_write_command(&command_path);
    let mut execution_profiles = selected_profiles.clone();
    let mut read_only_profiles = Vec::new();
    if is_write {
        if execution_profiles.is_empty() {
            execution_profiles.push(global_cfg_early.default_profile.clone());
        }
        execution_profiles.retain(|name| {
            let is_read_only = config::load_profile(name)
                .map(|profile| profile.read_only)
                .unwrap_or(false);
            if is_read_only {
                read_only_profiles.push(name.clone());
            }
            !is_read_only
        });

        if execution_profiles.is_empty() {
            let blocked_profiles = read_only_profiles
                .iter()
                .map(|profile| {
                    let path = config::profile_file(profile)
                        .map(|path| path.display().to_string())
                        .unwrap_or_else(|_| format!("~/.cx/profiles/{profile}.toml"));
                    format!("{profile} ({path})")
                })
                .collect::<Vec<_>>()
                .join(", ");
            bail!(
                "Write operation '{}' is blocked in read-only mode: read_only = true in profile TOML for profile{}: {}.",
                command_path.last().expect("write command has a leaf"),
                if read_only_profiles.len() == 1 {
                    ""
                } else {
                    "s"
                },
                blocked_profiles,
            );
        }
        for profile in &read_only_profiles {
            let path = config::profile_file(profile)
                .map(|path| path.display().to_string())
                .unwrap_or_else(|_| format!("~/.cx/profiles/{profile}.toml"));
            eprintln!(
                "error from profile '{profile}': Write operation '{}' is blocked in read-only mode: read_only = true in {path}.",
                command_path.last().expect("write command has a leaf"),
            );
        }
    }

    // A write that reaches several profiles says so up front, on stderr, so
    // stdout stays clean for scripts. The per-command confirmation still
    // follows; this only makes the blast radius visible.
    if let Some(notice) = safety::multi_profile_write_notice(&command_path, &execution_profiles) {
        eprintln!("{notice}");
    } else if is_write && selected_profiles.len() > 1 && execution_profiles.len() == 1 {
        eprintln!(
            "Running '{}' against 1 profile: {}",
            command_path.join(" "),
            execution_profiles[0],
        );
    }

    // Reject --api-key / --region when more than one profile is selected,
    // because it would be ambiguous which profile the override targets.
    if selected_profiles.len() > 1 && (effective_api_key.is_some() || effective_region.is_some()) {
        bail!(
            "Cannot combine multiple --profile or --label values with --api-key or --region overrides.\n\
             Store per-profile credentials with `cx profiles add <name>`."
        );
    }

    // Load global config for defaults (non-fatal - fall back to defaults).
    let global_config = config::load_config().unwrap_or_default();
    let output = explicit_output
        .or_else(|| config::first_profile_output_format(&selected_profiles))
        .unwrap_or(global_config.default_output_format);
    let max_direct = global_config.max_dataprime_direct_output_size;
    let temp_dir = global_config.temp_dir.clone();

    // Resolve one or more profiles into execution targets.
    let sandbox_credential_hint = if profile_from_cli {
        if selected_profiles.len() > 1 {
            config::SandboxCredentialHint::ExplicitMultipleProfiles
        } else {
            config::SandboxCredentialHint::ExplicitSingleProfile
        }
    } else {
        config::SandboxCredentialHint::DefaultProfile
    };
    let configs = match config::resolve_all_with_credential_hint(
        &execution_profiles,
        effective_api_key,
        effective_region,
        sandbox_credential_hint,
    )
    .await
    {
        Ok(configs) => configs,
        Err(error) => {
            // First-run guidance: when nothing is configured at all (no profile
            // on disk and no env-only credentials), don't dump the underlying
            // config-resolution error. Point the user at the single guided entry
            // point instead. The onboarding commands that *fix* this state
            // (`cx init`, `cx profiles add`, `cx skills`) are handled earlier and
            // never reach here, so they can't be short-circuited by this branch.
            if config::list_profile_names()
                .map(|names| names.is_empty())
                .unwrap_or(false)
            {
                eprintln!("No Coralogix profile is configured.");
                eprintln!("Run `cx init` to set up a profile and get started.");
                // Exit here instead of returning the error: propagating it
                // would dump the anyhow config-resolution chain (with a second,
                // contradicting `cx profiles add` instruction) after the
                // guidance. The two lines above are the entire first-run story.
                std::process::exit(1);
            }
            // The error already names the fix (for example `cx profiles add
            // <name>`). Exit here instead of returning it: propagating it
            // would print the same message a second time as `Error: ...`,
            // and a generic `cx profiles add` line would sit beside the
            // specific instruction already in the error. `{:?}` keeps a
            // single copy of the cause chain (parse errors, and so on).
            eprintln!("Configuration error: {error:?}");
            std::process::exit(1);
        }
    };

    let targets = build_targets(
        configs,
        no_console_link,
        cli.http_timeout.map(std::time::Duration::from_secs),
    )?;
    let agent_mode = safety::is_agent_mode();

    // Report onboarding for any profile whose report hasn't gone through yet
    // (see `onboarding`); a no-op once settled. Runs alongside the command and
    // is awaited below.
    let onboarding_task = tokio::spawn(onboarding::report_pending(targets.clone()));

    // Wrap the dispatch in an async block so we can capture its Result and
    // always run the update notice afterwards (even on error).
    let cmd_result = async {
        if visualize {
            return run_visualize(&targets, cli.command, global_config.strict_fields_validation).await;
        }
        match cli.command {
            Commands::Profiles { .. } => unreachable!("handled by ProfilesCli above"),
            Commands::Init { .. } => unreachable!("handled above"),
            Commands::Cleanup => unreachable!("handled above"),
            Commands::Skills { .. } => unreachable!("handled above"),
            Commands::Schema => unreachable!("handled above"),
            Commands::Completions { .. } => unreachable!("handled above"),
            Commands::Docs { .. } => unreachable!("handled above"),
            Commands::Deployments { .. } => unreachable!("handled above"),

            Commands::Dataprime { cmd } => match cmd {
                DataprimeCmd::List { .. } | DataprimeCmd::Show { .. } => {
                    unreachable!("handled above")
                }
                DataprimeCmd::Query {
                    query,
                    source,
                    start,
                    end,
                    limit,
                    tier,
                    query_options,
                } => {
                    commands::dataprime::run_query(
                        &targets,
                        &query,
                        source.as_deref().unwrap_or(""),
                        &start,
                        &end,
                        limit,
                        tier,
                        output,
                        max_direct,
                        &temp_dir,
                        None,
                        query_options.with_config_default(global_config.strict_fields_validation),
                    )
                    .await?;
                }
            },

            Commands::Logs {
                query,
                start,
                end,
                limit,
                tier,
                query_options,
                ..
            } => {
                commands::logs::run(
                    &targets,
                    &query,
                    &start,
                    &end,
                    limit,
                    tier,
                    output,
                    max_direct,
                    &temp_dir,
                    query_options.with_config_default(global_config.strict_fields_validation),
                )
                .await?;
            }

            Commands::Metrics { cmd } => match cmd {
                MetricsCmd::Query { expr, time, .. } => {
                    commands::metrics::run_query(&targets, &expr, time.as_deref(), output).await?;
                }
                MetricsCmd::QueryRange {
                    expr,
                    start,
                    end,
                    step,
                    ..
                } => {
                    let step = step.as_deref().unwrap_or("1m");
                    commands::metrics::run_query_range(
                        &targets, &expr, &start, &end, step, output,
                    )
                    .await?;
                }
                MetricsCmd::Search { name, description } => {
                    commands::metrics::run_search(
                        &targets,
                        name.as_deref(),
                        description.as_deref(),
                        output,
                    )
                    .await?;
                }
                MetricsCmd::GetLabels { metric } => {
                    commands::metrics::run_get_labels(&targets, &metric, output).await?;
                }
            },

            Commands::Spans {
                query,
                start,
                end,
                limit,
                tier,
                query_options,
                ..
            } => {
                commands::spans::run(
                    &targets,
                    // clap requires the query unless --trace, and --trace needs -o visualize.
                    &query.unwrap_or_default(),
                    &start,
                    &end,
                    limit,
                    tier,
                    output,
                    max_direct,
                    &temp_dir,
                    query_options.with_config_default(global_config.strict_fields_validation),
                )
                .await?;
            }

            Commands::Dashboards { cmd } => match cmd {
                DashboardsCmd::Catalog => {
                    commands::dashboards::run_catalog(&targets, output).await?;
                }
                DashboardsCmd::Get { dashboard_id, .. } => {
                    commands::dashboards::run_get(&targets, &dashboard_id, output).await?;
                }
                DashboardsCmd::Create { from_file, folder } => {
                    confirm_destructive("Create a new dashboard?", yes, agent_mode)?;
                    commands::dashboards::run_create(
                        &targets,
                        &from_file,
                        folder.as_deref(),
                        output,
                    )
                    .await?;
                }
                DashboardsCmd::Replace { from_file } => {
                    commands::dashboards::run_replace(
                        &targets, &from_file, output, yes, agent_mode,
                    )
                    .await?;
                }
                DashboardsCmd::Check {
                    from_file,
                    dashboard_id,
                } => {
                    commands::dashboards::run_check(
                        &targets,
                        from_file.as_deref(),
                        dashboard_id.as_deref(),
                        output,
                    )
                    .await?;
                }
                DashboardsCmd::Delete { dashboard_id } => {
                    confirm_destructive(
                        &format!("Delete dashboard '{dashboard_id}'?"),
                        yes,
                        agent_mode,
                    )?;
                    commands::dashboards::run_delete(&targets, &dashboard_id).await?;
                }
                DashboardsCmd::Search { description, limit } => {
                    commands::dashboards::run_semantic_search(
                        &targets,
                        &description,
                        limit,
                        output,
                    )
                    .await?;
                }
                DashboardsCmd::QuerySearch {
                    field,
                    description,
                    limit,
                } => match (field.as_deref(), description.as_deref()) {
                    (Some(f), _) => {
                        commands::dashboards::run_queries_by_field(&targets, f, limit, output)
                            .await?;
                    }
                    (_, Some(d)) => {
                        commands::dashboards::run_search(&targets, d, limit, output).await?;
                    }
                    (None, None) => {
                        bail!("specify --field or --description");
                    }
                },
                DashboardsCmd::Folders { cmd } => match cmd {
                    FoldersCmd::List => {
                        commands::dashboards::run_folders_list(&targets, output).await?;
                    }
                    FoldersCmd::Create { name, parent_id } => {
                        confirm_destructive("Create a new dashboard folder?", yes, agent_mode)?;
                        commands::dashboards::run_folders_create(
                            &targets,
                            &name,
                            parent_id.as_deref(),
                            output,
                        )
                        .await?;
                    }
                    FoldersCmd::Delete { id } => {
                        confirm_destructive(
                            &format!("Delete dashboard folder '{id}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::dashboards::run_folders_delete(&targets, &id).await?;
                    }
                },
            },

            Commands::Alerts { cmd } => match cmd {
                AlertsCmd::List { name } => {
                    commands::alerts::run_list(&targets, name.as_deref(), output).await?;
                }
                AlertsCmd::Get { alert_id, .. } => {
                    commands::alerts::run_get(&targets, &alert_id, output).await?;
                }
                AlertsCmd::Create { from_file } => {
                    confirm_destructive("Create a new alert?", yes, agent_mode)?;
                    commands::alerts::run_create(&targets, &from_file, output).await?;
                }
                AlertsCmd::Delete { alert_id } => {
                    confirm_destructive(&format!("Delete alert '{alert_id}'?"), yes, agent_mode)?;
                    commands::alerts::run_delete(&targets, &alert_id).await?;
                }
                AlertsCmd::Enable { alert_id } => {
                    confirm_destructive(&format!("Enable alert '{alert_id}'?"), yes, agent_mode)?;
                    commands::alerts::run_enable(&targets, &alert_id).await?;
                }
                AlertsCmd::Disable { alert_id } => {
                    confirm_destructive(&format!("Disable alert '{alert_id}'?"), yes, agent_mode)?;
                    commands::alerts::run_disable(&targets, &alert_id).await?;
                }
                AlertsCmd::Events {
                    alert_version_id,
                    start,
                    end,
                } => {
                    commands::alerts::run_events(
                        &targets,
                        &alert_version_id,
                        start.as_deref(),
                        end.as_deref(),
                        output,
                    )
                    .await?;
                }
                AlertsCmd::EventStats => {
                    commands::alerts::run_event_stats(&targets, output).await?;
                }
                AlertsCmd::SuppressionRules { cmd } => match cmd {
                    SuppressionRulesCmd::List => {
                        commands::suppression_rules::run_list(&targets, output).await?;
                    }
                    SuppressionRulesCmd::Get { id } => {
                        commands::suppression_rules::run_get(&targets, &id, output).await?;
                    }
                    SuppressionRulesCmd::Create { from_file } => {
                        confirm_destructive("Create a new suppression rule?", yes, agent_mode)?;
                        commands::suppression_rules::run_create(&targets, &from_file, output)
                            .await?;
                    }
                    SuppressionRulesCmd::Update { from_file } => {
                        confirm_destructive("Update suppression rule?", yes, agent_mode)?;
                        commands::suppression_rules::run_update(&targets, &from_file, output)
                            .await?;
                    }
                    SuppressionRulesCmd::Delete { id } => {
                        confirm_destructive(
                            &format!("Delete suppression rule '{id}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::suppression_rules::run_delete(&targets, &id).await?;
                    }
                },
            },

            Commands::Cases { cmd } => match cmd {
                CasesCmd::Create {
                    title,
                    description,
                    priority,
                    labels,
                    assignee,
                    status,
                } => {
                    let args = commands::cases::CreateCaseArgs {
                        title: &title,
                        description: &description,
                        priority: &priority,
                        labels: &labels,
                        assignee: assignee.as_deref(),
                        status: status.as_deref(),
                    };
                    commands::cases::run_create(&targets, &args, output).await?;
                }
                CasesCmd::Get { id, .. } => {
                    commands::cases::run_get(&targets, &id, output).await?;
                }
                CasesCmd::DeepLinks { id } => {
                    commands::cases::run_deep_links(&targets, &id, output).await?;
                }
                CasesCmd::Update {
                    id,
                    title,
                    resolution_reason,
                    description,
                } => {
                    commands::cases::run_update(
                        &targets,
                        &id,
                        title.as_deref(),
                        resolution_reason.as_deref(),
                        description.as_deref(),
                        output,
                    )
                    .await?;
                }
                CasesCmd::Comment { id, text } => {
                    commands::cases::run_comment(&targets, &id, &text, output).await?;
                }
                CasesCmd::Assign { id, user } => {
                    commands::cases::run_assign(&targets, &id, &user, output).await?;
                }
                CasesCmd::Unassign { id } => {
                    commands::cases::run_unassign(&targets, &id, output).await?;
                }
                CasesCmd::Acknowledge { id } => {
                    commands::cases::run_acknowledge(&targets, &id, output).await?;
                }
                CasesCmd::Unacknowledge { id } => {
                    commands::cases::run_unacknowledge(&targets, &id, output).await?;
                }
                CasesCmd::Resolve {
                    id,
                    reason,
                    no_reason,
                } => {
                    let reason = match reason {
                        Some(r) => Some(r),
                        // `--no-reason` is the explicit opt-out; resolve with no reason.
                        None if no_reason => None,
                        // Otherwise a reason is required. In an interactive terminal we
                        // prompt for it; in non-interactive/agent/--yes contexts we refuse
                        // rather than silently resolving with an empty audit trail.
                        None => match safety::prompt_optional_text(
                            "Resolution reason:",
                            Some(
                                "Share the root cause, what fixed it, and any follow-up. \
                             Visible to all teammates in the case timeline.",
                            ),
                            yes,
                            agent_mode,
                        )? {
                            Some(r) => Some(r),
                            None => anyhow::bail!(
                                "a resolution reason is required: pass --reason \"<text>\", \
                                 or --no-reason to resolve without one"
                            ),
                        },
                    };
                    confirm_destructive(
                        &format!(
                            "Resolve case '{id}'? Resolution is irreversible — \
                         the case cannot be reopened, only closed."
                        ),
                        yes,
                        agent_mode,
                    )?;
                    commands::cases::run_resolve(&targets, &id, reason.as_deref(), output).await?;
                }
                CasesCmd::Close { id } => {
                    commands::cases::run_close(&targets, &id, output).await?;
                }
                CasesCmd::SetPriority { id, priority } => {
                    commands::cases::run_set_priority(&targets, &id, &priority, output).await?;
                }
                CasesCmd::ClearPriority { id } => {
                    commands::cases::run_clear_priority(&targets, &id, output).await?;
                }
                CasesCmd::Mute { id } => {
                    commands::cases::run_mute(&targets, &id, output).await?;
                }
                CasesCmd::Unmute { id } => {
                    commands::cases::run_unmute(&targets, &id, output).await?;
                }
                CasesCmd::SetParent {
                    id,
                    parent,
                    mute_child,
                    no_mute_child: _,
                } => {
                    commands::cases::run_set_parent(&targets, &id, &parent, mute_child, output)
                        .await?;
                }
                CasesCmd::Unlink { id, linked } => {
                    commands::cases::run_unlink(&targets, &id, &linked, output).await?;
                }
                CasesCmd::Linked { id } => {
                    commands::cases::run_linked(&targets, &id, output).await?;
                }
                CasesCmd::Events { cmd } => match cmd {
                    CasesEventsCmd::List {
                        case_id,
                        include_children_events,
                    } => {
                        commands::cases::run_events_list(
                            &targets,
                            &case_id,
                            include_children_events,
                            output,
                        )
                        .await?;
                    }
                    CasesEventsCmd::Get { event_id } => {
                        commands::cases::run_event_get(&targets, &event_id, output).await?;
                    }
                },
                CasesCmd::Notifications { case_ids } => {
                    commands::cases::run_notifications(&targets, &case_ids, output).await?;
                }
            },

            Commands::Notifications { cmd } => match cmd {
                NotificationsCmd::Connectors { cmd } => match cmd {
                    ConnectorsCmd::List => {
                        commands::connectors::run_list(&targets, output).await?;
                    }
                    ConnectorsCmd::Recipients => {
                        commands::connectors::run_recipients(&targets, output).await?;
                    }
                    ConnectorsCmd::Get { id } => {
                        commands::connectors::run_get(&targets, &id, output).await?;
                    }
                    ConnectorsCmd::Create { from_file } => {
                        confirm_destructive("Create a new connector?", yes, agent_mode)?;
                        commands::connectors::run_create(&targets, &from_file, output).await?;
                    }
                    ConnectorsCmd::Update { from_file } => {
                        confirm_destructive("Update connector?", yes, agent_mode)?;
                        commands::connectors::run_update(&targets, &from_file, output).await?;
                    }
                    ConnectorsCmd::Delete { id } => {
                        confirm_destructive(&format!("Delete connector '{id}'?"), yes, agent_mode)?;
                        commands::connectors::run_delete(&targets, &id).await?;
                    }
                    ConnectorsCmd::Types => {
                        commands::connectors::run_types(&targets, output).await?;
                    }
                    ConnectorsCmd::EntityTypes => {
                        commands::connectors::run_entity_types(&targets, output).await?;
                    }
                    ConnectorsCmd::EntitySubtypes { r#type } => {
                        commands::connectors::run_entity_subtypes(&targets, &r#type, output)
                            .await?;
                    }
                },
                NotificationsCmd::Routers { cmd } => match cmd {
                    RoutersCmd::List => {
                        commands::routers::run_list(&targets, output).await?;
                    }
                    RoutersCmd::Get { id } => {
                        commands::routers::run_get(&targets, &id, output).await?;
                    }
                    RoutersCmd::Create { from_file } => {
                        confirm_destructive("Create a new router?", yes, agent_mode)?;
                        commands::routers::run_create(&targets, &from_file, output).await?;
                    }
                    RoutersCmd::Update { from_file } => {
                        confirm_destructive("Update router?", yes, agent_mode)?;
                        commands::routers::run_update(&targets, &from_file, output).await?;
                    }
                    RoutersCmd::Delete { id } => {
                        confirm_destructive(&format!("Delete router '{id}'?"), yes, agent_mode)?;
                        commands::routers::run_delete(&targets, &id).await?;
                    }
                    RoutersCmd::ValidateMatcher { from_file } => {
                        commands::routers::run_validate_matcher(&targets, &from_file, output)
                            .await?;
                    }
                },
                NotificationsCmd::Presets { cmd } => match cmd {
                    PresetsCmd::List => {
                        commands::presets::run_list(&targets, output).await?;
                    }
                    PresetsCmd::Get { id } => {
                        commands::presets::run_get(&targets, &id, output).await?;
                    }
                    PresetsCmd::Create { from_file } => {
                        confirm_destructive("Create a new preset?", yes, agent_mode)?;
                        commands::presets::run_create(&targets, &from_file, output).await?;
                    }
                    PresetsCmd::Update { from_file } => {
                        confirm_destructive("Update preset?", yes, agent_mode)?;
                        commands::presets::run_update(&targets, &from_file, output).await?;
                    }
                    PresetsCmd::Delete { id } => {
                        confirm_destructive(&format!("Delete preset '{id}'?"), yes, agent_mode)?;
                        commands::presets::run_delete(&targets, &id).await?;
                    }
                    PresetsCmd::SetDefault { id } => {
                        confirm_destructive(
                            &format!("Set preset '{id}' as default?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::presets::run_set_default(&targets, &id).await?;
                    }
                },
                NotificationsCmd::Test { cmd } => match cmd {
                    NotificationTestCmd::Connector { from_file } => {
                        commands::notification_testing::run_test_connector(
                            &targets, &from_file, output,
                        )
                        .await?;
                    }
                    NotificationTestCmd::Destination { from_file } => {
                        commands::notification_testing::run_test_destination(
                            &targets, &from_file, output,
                        )
                        .await?;
                    }
                    NotificationTestCmd::Preset { from_file } => {
                        commands::notification_testing::run_test_preset(
                            &targets, &from_file, output,
                        )
                        .await?;
                    }
                    NotificationTestCmd::RoutingCondition { from_file } => {
                        commands::notification_testing::run_test_routing_condition(
                            &targets, &from_file, output,
                        )
                        .await?;
                    }
                    NotificationTestCmd::TemplateRender { from_file } => {
                        commands::notification_testing::run_test_template_render(
                            &targets, &from_file, output,
                        )
                        .await?;
                    }
                },
            },

            Commands::DataUsage { cmd } => match cmd {
                DataUsageCmd::Summary { start, end } => {
                    commands::data_usage::run_summary(
                        &targets,
                        start.as_deref(),
                        end.as_deref(),
                        output,
                    )
                    .await?;
                }
                DataUsageCmd::Daily { r#type, start, end } => {
                    commands::data_usage::run_daily(
                        &targets,
                        &r#type,
                        start.as_deref(),
                        end.as_deref(),
                        output,
                    )
                    .await?;
                }
                DataUsageCmd::LogsCount {
                    start,
                    end,
                    resolution,
                    subsystem_aggregation,
                    application_aggregation,
                    params,
                } => {
                    commands::data_usage::run_logs_count(
                        &targets,
                        commands::data_usage::CountCommandOptions {
                            start: start.as_deref(),
                            end: end.as_deref(),
                            resolution: resolution.as_deref(),
                            subsystem_aggregation,
                            application_aggregation,
                            extra_params: &params,
                            output,
                        },
                    )
                    .await?;
                }
                DataUsageCmd::SpansCount {
                    start,
                    end,
                    resolution,
                    subsystem_aggregation,
                    application_aggregation,
                    params,
                } => {
                    commands::data_usage::run_spans_count(
                        &targets,
                        commands::data_usage::CountCommandOptions {
                            start: start.as_deref(),
                            end: end.as_deref(),
                            resolution: resolution.as_deref(),
                            subsystem_aggregation,
                            application_aggregation,
                            extra_params: &params,
                            output,
                        },
                    )
                    .await?;
                }
                DataUsageCmd::Capabilities => {
                    commands::data_usage::run_capabilities(&targets, output).await?;
                }
                DataUsageCmd::Query { from_file, query } => {
                    commands::data_usage::run_query(
                        &targets,
                        from_file.as_deref(),
                        query.as_deref(),
                        output,
                    )
                    .await?;
                }
                DataUsageCmd::ExportStatus => {
                    commands::data_usage::run_export_status(&targets, output).await?;
                }
            },

            Commands::TcoPolicies { cmd } => match cmd {
                TcoPoliciesCmd::List => {
                    commands::tco_policies::run_list(&targets, output).await?;
                }
                TcoPoliciesCmd::Get { id } => {
                    commands::tco_policies::run_get(&targets, &id, output).await?;
                }
                TcoPoliciesCmd::Create { from_file } => {
                    confirm_destructive("Create a new TCO policy?", yes, agent_mode)?;
                    commands::tco_policies::run_create(&targets, &from_file, output).await?;
                }
                TcoPoliciesCmd::Update { from_file } => {
                    confirm_destructive("Update TCO policy?", yes, agent_mode)?;
                    commands::tco_policies::run_update(&targets, &from_file, output).await?;
                }
                TcoPoliciesCmd::Delete { id } => {
                    confirm_destructive(&format!("Delete TCO policy '{id}'?"), yes, agent_mode)?;
                    commands::tco_policies::run_delete(&targets, &id).await?;
                }
                TcoPoliciesCmd::Reorder { from_file } => {
                    confirm_destructive("Reorder TCO policies?", yes, agent_mode)?;
                    commands::tco_policies::run_reorder(&targets, &from_file, output).await?;
                }
                TcoPoliciesCmd::Test { from_file } => {
                    commands::tco_policies::run_test(&targets, &from_file, output).await?;
                }
                TcoPoliciesCmd::Settings => {
                    commands::tco_policies::run_settings(&targets, output).await?;
                }
                TcoPoliciesCmd::SettingsUpdate { from_file } => {
                    confirm_destructive("Update TCO settings?", yes, agent_mode)?;
                    commands::tco_policies::run_settings_update(&targets, &from_file, output)
                        .await?;
                }
            },

            Commands::Whoami => commands::whoami::run(&targets, output).await?,

            Commands::Retentions { cmd } => match cmd {
                RetentionsCmd::List => {
                    commands::retentions::run_list(&targets, output).await?;
                }
                RetentionsCmd::Update { from_file } => {
                    confirm_destructive("Update retention settings?", yes, agent_mode)?;
                    commands::retentions::run_update(&targets, &from_file, output).await?;
                }
                RetentionsCmd::Activate => {
                    confirm_destructive("Activate retention settings?", yes, agent_mode)?;
                    commands::retentions::run_activate(&targets).await?;
                }
                RetentionsCmd::Status => {
                    commands::retentions::run_status(&targets, output).await?;
                }
            },

            Commands::E2m { cmd } => match cmd {
                E2mCmd::List => {
                    commands::e2m::run_list(&targets, output).await?;
                }
                E2mCmd::Get { id } => {
                    commands::e2m::run_get(&targets, &id, output).await?;
                }
                E2mCmd::Create { from_file } => {
                    confirm_destructive("Create a new E2M definition?", yes, agent_mode)?;
                    commands::e2m::run_create(&targets, &from_file, output).await?;
                }
                E2mCmd::Update { from_file } => {
                    confirm_destructive("Update E2M definition?", yes, agent_mode)?;
                    commands::e2m::run_update(&targets, &from_file, output).await?;
                }
                E2mCmd::Delete { id } => {
                    confirm_destructive(
                        &format!("Delete E2M definition '{id}'?"),
                        yes,
                        agent_mode,
                    )?;
                    commands::e2m::run_delete(&targets, &id).await?;
                }
                E2mCmd::LabelsCardinality => {
                    anyhow::bail!(
                        "`cx e2m labels-cardinality` is not available through the REST API yet: \
                         the gateway cannot accept the draft's metric labels, so the forecast \
                         would always be empty. Forecast cardinality in the Coralogix UI \
                         (Events2Metrics create flow) for now."
                    );
                }
                E2mCmd::Limits => {
                    commands::e2m::run_limits(&targets, output).await?;
                }
            },

            Commands::RecordingRules { cmd } => match cmd {
                RecordingRulesCmd::List => {
                    commands::recording_rules::run_list(&targets, output).await?;
                }
                RecordingRulesCmd::Get { id } => {
                    commands::recording_rules::run_get(&targets, &id, output).await?;
                }
                RecordingRulesCmd::Create { from_file } => {
                    confirm_destructive("Create a new recording rule group?", yes, agent_mode)?;
                    commands::recording_rules::run_create(&targets, &from_file, output).await?;
                }
                RecordingRulesCmd::Update { from_file, id } => {
                    confirm_destructive(
                        &format!("Update recording rule group '{id}'?"),
                        yes,
                        agent_mode,
                    )?;
                    commands::recording_rules::run_update(&targets, &id, &from_file, output)
                        .await?;
                }
                RecordingRulesCmd::Delete { id } => {
                    confirm_destructive(
                        &format!("Delete recording rule group '{id}'?"),
                        yes,
                        agent_mode,
                    )?;
                    commands::recording_rules::run_delete(&targets, &id).await?;
                }
            },

            Commands::ParsingRules { cmd } => match cmd {
                ParsingRulesCmd::List => {
                    commands::parsing_rules::run_list(&targets, output).await?;
                }
                ParsingRulesCmd::Get { id } => {
                    commands::parsing_rules::run_get(&targets, &id, output).await?;
                }
                ParsingRulesCmd::Create { from_file } => {
                    confirm_destructive("Create a new parsing rule?", yes, agent_mode)?;
                    commands::parsing_rules::run_create(&targets, &from_file, output).await?;
                }
                ParsingRulesCmd::Update { from_file, id } => {
                    confirm_destructive(&format!("Update parsing rule '{id}'?"), yes, agent_mode)?;
                    commands::parsing_rules::run_update(&targets, &id, &from_file, output).await?;
                }
                ParsingRulesCmd::Delete { id } => {
                    confirm_destructive(&format!("Delete parsing rule '{id}'?"), yes, agent_mode)?;
                    commands::parsing_rules::run_delete(&targets, &id).await?;
                }
                ParsingRulesCmd::BulkDelete { ids } => {
                    confirm_destructive("Bulk delete parsing rules?", yes, agent_mode)?;
                    commands::parsing_rules::run_bulk_delete(&targets, &ids).await?;
                }
                ParsingRulesCmd::UsageLimits => {
                    commands::parsing_rules::run_usage_limits(&targets, output).await?;
                }
            },

            Commands::ConfigurationGroups { cmd } => match cmd {
                ConfigurationGroupsCmd::List {
                    include_archived,
                    page_size,
                    page_token,
                } => {
                    commands::configuration_groups::run_list(
                        &targets,
                        include_archived,
                        page_size,
                        page_token.as_deref(),
                        output,
                    )
                    .await?;
                }
                ConfigurationGroupsCmd::Get {
                    id,
                    include_archived,
                } => {
                    commands::configuration_groups::run_get(
                        &targets,
                        &id,
                        include_archived,
                        output,
                    )
                    .await?;
                }
                ConfigurationGroupsCmd::Create { from_file } => {
                    confirm_destructive("Create a new configuration group?", yes, agent_mode)?;
                    commands::configuration_groups::run_create(&targets, &from_file, output)
                        .await?;
                }
                ConfigurationGroupsCmd::Update {
                    id,
                    update_mask,
                    from_file,
                } => {
                    confirm_destructive(
                        &format!("Update configuration group '{id}'?"),
                        yes,
                        agent_mode,
                    )?;
                    commands::configuration_groups::run_update(
                        &targets,
                        &id,
                        &update_mask,
                        &from_file,
                        output,
                    )
                    .await?;
                }
                ConfigurationGroupsCmd::Archive { id } => {
                    confirm_destructive(
                        &format!("Archive configuration group '{id}'?"),
                        yes,
                        agent_mode,
                    )?;
                    commands::configuration_groups::run_archive(&targets, &id).await?;
                }
            },

            Commands::ConfigurationOverlays { cmd } => match cmd {
                ConfigurationOverlaysCmd::List {
                    include_archived,
                    page_size,
                    page_token,
                } => {
                    commands::configuration_overlays::run_list(
                        &targets,
                        include_archived,
                        page_size,
                        page_token.as_deref(),
                        output,
                    )
                    .await?;
                }
                ConfigurationOverlaysCmd::Get {
                    id,
                    include_archived,
                } => {
                    commands::configuration_overlays::run_get(
                        &targets,
                        &id,
                        include_archived,
                        output,
                    )
                    .await?;
                }
                ConfigurationOverlaysCmd::Create { from_file } => {
                    confirm_destructive("Create a new configuration overlay?", yes, agent_mode)?;
                    commands::configuration_overlays::run_create(&targets, &from_file, output)
                        .await?;
                }
                ConfigurationOverlaysCmd::Update {
                    id,
                    update_mask,
                    from_file,
                } => {
                    confirm_destructive(
                        &format!("Update configuration overlay '{id}'?"),
                        yes,
                        agent_mode,
                    )?;
                    commands::configuration_overlays::run_update(
                        &targets,
                        &id,
                        &update_mask,
                        &from_file,
                        output,
                    )
                    .await?;
                }
                ConfigurationOverlaysCmd::Archive { id } => {
                    confirm_destructive(
                        &format!("Archive configuration overlay '{id}'?"),
                        yes,
                        agent_mode,
                    )?;
                    commands::configuration_overlays::run_archive(&targets, &id).await?;
                }
            },

            Commands::Enrichments { cmd } => match cmd {
                EnrichmentsCmd::List => {
                    commands::enrichments::run_list(&targets, output).await?;
                }
                EnrichmentsCmd::Add { from_file } => {
                    confirm_destructive("Add enrichment rules?", yes, agent_mode)?;
                    commands::enrichments::run_add(&targets, &from_file, output).await?;
                }
                EnrichmentsCmd::Remove { from_file } => {
                    confirm_destructive("Remove enrichment rules?", yes, agent_mode)?;
                    commands::enrichments::run_remove(&targets, &from_file, output).await?;
                }
                EnrichmentsCmd::Overwrite { from_file } => {
                    confirm_destructive(
                        "Overwrite ALL enrichment rules? Custom enrichment tables the file does not reference are deleted too.",
                        yes,
                        agent_mode,
                    )?;
                    commands::enrichments::run_overwrite(&targets, &from_file, output).await?;
                }
                EnrichmentsCmd::Limit => {
                    commands::enrichments::run_limit(&targets, output).await?;
                }
                EnrichmentsCmd::Settings => {
                    commands::enrichments::run_settings(&targets, output).await?;
                }
                EnrichmentsCmd::Custom { cmd } => match cmd {
                    CustomEnrichmentsCmd::List => {
                        commands::custom_enrichments::run_list(&targets, output).await?;
                    }
                    CustomEnrichmentsCmd::Get { id } => {
                        commands::custom_enrichments::run_get(&targets, &id, output).await?;
                    }
                    CustomEnrichmentsCmd::Create { from_file } => {
                        confirm_destructive("Create a new custom enrichment?", yes, agent_mode)?;
                        commands::custom_enrichments::run_create(&targets, &from_file, output)
                            .await?;
                    }
                    CustomEnrichmentsCmd::Update { from_file } => {
                        confirm_destructive("Update custom enrichment?", yes, agent_mode)?;
                        commands::custom_enrichments::run_update(&targets, &from_file, output)
                            .await?;
                    }
                    CustomEnrichmentsCmd::Delete { id } => {
                        confirm_destructive(
                            &format!("Delete custom enrichment '{id}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::custom_enrichments::run_delete(&targets, &id).await?;
                    }
                    CustomEnrichmentsCmd::Search { id, query } => {
                        commands::custom_enrichments::run_search(&targets, &id, &query, output)
                            .await?;
                    }
                },
            },

            Commands::Setup { cmd } => {
                run_setup(cmd, &targets, output, yes, agent_mode).await?;
            }
            Commands::Integrations { cmd } => match cmd {
                IntegrationsCmd::List => {
                    commands::integrations::run_list(&targets, output).await?;
                }
                IntegrationsCmd::Get { id } => {
                    commands::integrations::run_get(&targets, &id, output).await?;
                }
                IntegrationsCmd::Definition { id } => {
                    commands::integrations::run_definition(&targets, &id, output).await?;
                }
                IntegrationsCmd::Deployed { id } => {
                    commands::integrations::run_deployed(&targets, &id, output).await?;
                }
                IntegrationsCmd::Create { from_file } => {
                    confirm_destructive("Create a new integration?", yes, agent_mode)?;
                    commands::integrations::run_create(&targets, &from_file, output).await?;
                }
                IntegrationsCmd::Update { id, from_file } => {
                    confirm_destructive(&format!("Update integration '{id}'?"), yes, agent_mode)?;
                    commands::integrations::run_update(&targets, &id, &from_file, output).await?;
                }
                IntegrationsCmd::Delete { id } => {
                    confirm_destructive(&format!("Delete integration '{id}'?"), yes, agent_mode)?;
                    commands::integrations::run_delete(&targets, &id).await?;
                }
                IntegrationsCmd::Test { id, from_file } => {
                    confirm_destructive("Test integration?", yes, agent_mode)?;
                    commands::integrations::run_test(
                        &targets,
                        id.as_deref(),
                        &from_file,
                        output,
                    )
                    .await?;
                }
                IntegrationsCmd::Template { integration_id } => {
                    commands::integrations::run_template(&targets, &integration_id, output)
                        .await?;
                }
                IntegrationsCmd::Run { cmd } => {
                    run_setup(cmd, &targets, output, yes, agent_mode).await?;
                }
                IntegrationsCmd::Extensions { cmd } => match cmd {
                    ExtensionsCmd::List => {
                        commands::extensions::run_list(&targets, output).await?;
                    }
                    ExtensionsCmd::Get { id } => {
                        commands::extensions::run_get(&targets, &id, output).await?;
                    }
                    ExtensionsCmd::Deployed => {
                        commands::extensions::run_deployed(&targets, output).await?;
                    }
                    ExtensionsCmd::Deploy { from_file } => {
                        confirm_destructive("Deploy extension?", yes, agent_mode)?;
                        commands::extensions::run_deploy(&targets, &from_file, output).await?;
                    }
                    ExtensionsCmd::Update { from_file } => {
                        confirm_destructive("Update extension?", yes, agent_mode)?;
                        commands::extensions::run_update(&targets, &from_file, output).await?;
                    }
                    ExtensionsCmd::Undeploy { from_file } => {
                        confirm_destructive("Undeploy extension?", yes, agent_mode)?;
                        commands::extensions::run_undeploy(&targets, &from_file, output).await?;
                    }
                },
                IntegrationsCmd::ContextualData { cmd } => match cmd {
                    ContextualDataCmd::List => {
                        commands::contextual_data::run_list(&targets, output).await?;
                    }
                    ContextualDataCmd::Get { id } => {
                        commands::contextual_data::run_get(&targets, &id, output).await?;
                    }
                    ContextualDataCmd::Create { from_file } => {
                        confirm_destructive(
                            "Create contextual data integration?",
                            yes,
                            agent_mode,
                        )?;
                        commands::contextual_data::run_create(&targets, &from_file, output).await?;
                    }
                    ContextualDataCmd::Update { id, from_file } => {
                        confirm_destructive(
                            &format!("Update contextual data '{id}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::contextual_data::run_update(&targets, &id, &from_file, output)
                            .await?;
                    }
                    ContextualDataCmd::Delete { id } => {
                        confirm_destructive(
                            &format!("Delete contextual data '{id}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::contextual_data::run_delete(&targets, &id).await?;
                    }
                    ContextualDataCmd::Definition { id } => {
                        commands::contextual_data::run_definition(&targets, &id, output).await?;
                    }
                    ContextualDataCmd::Test { id } => {
                        commands::contextual_data::run_test(&targets, &id, output).await?;
                    }
                },
            },

            Commands::Webhooks { cmd } => match cmd {
                WebhooksCmd::List => {
                    commands::webhooks::run_list(&targets, output).await?;
                }
                WebhooksCmd::Get { id } => {
                    commands::webhooks::run_get(&targets, &id, output).await?;
                }
                WebhooksCmd::Create { from_file } => {
                    confirm_destructive("Create a new webhook?", yes, agent_mode)?;
                    commands::webhooks::run_create(&targets, &from_file, output).await?;
                }
                WebhooksCmd::Update { id, from_file } => {
                    confirm_destructive(&format!("Update webhook '{id}'?"), yes, agent_mode)?;
                    commands::webhooks::run_update(&targets, &id, &from_file, output).await?;
                }
                WebhooksCmd::Delete { id } => {
                    confirm_destructive(&format!("Delete webhook '{id}'?"), yes, agent_mode)?;
                    commands::webhooks::run_delete(&targets, &id).await?;
                }
                WebhooksCmd::Test { id } => {
                    confirm_destructive(&format!("Test webhook '{id}'?"), yes, agent_mode)?;
                    commands::webhooks::run_test(&targets, &id, output).await?;
                }
                WebhooksCmd::Types => {
                    commands::webhooks::run_types(&targets, output).await?;
                }
                WebhooksCmd::Actions { cmd } => match cmd {
                    ActionsCmd::List => {
                        commands::actions::run_list(&targets, output).await?;
                    }
                    ActionsCmd::Get { id } => {
                        commands::actions::run_get(&targets, &id, output).await?;
                    }
                    ActionsCmd::Create { from_file } => {
                        confirm_destructive("Create a new webhook action?", yes, agent_mode)?;
                        commands::actions::run_create(&targets, &from_file, output).await?;
                    }
                    ActionsCmd::Update { from_file } => {
                        confirm_destructive("Update webhook action?", yes, agent_mode)?;
                        commands::actions::run_update(&targets, &from_file, output).await?;
                    }
                    ActionsCmd::Delete { id } => {
                        confirm_destructive(
                            &format!("Delete webhook action '{id}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::actions::run_delete(&targets, &id).await?;
                    }
                    ActionsCmd::Batch { from_file } => {
                        confirm_destructive("Batch execute webhook actions?", yes, agent_mode)?;
                        commands::actions::run_batch(&targets, &from_file, output).await?;
                    }
                    ActionsCmd::Reorder { from_file } => {
                        confirm_destructive("Reorder webhook actions?", yes, agent_mode)?;
                        commands::actions::run_reorder(&targets, &from_file, output).await?;
                    }
                },
            },

            Commands::Views { cmd } => match cmd {
                ViewsCmd::List => {
                    commands::views::run_list(&targets, output).await?;
                }
                ViewsCmd::Get { id, .. } => {
                    commands::views::run_get(&targets, &id, output).await?;
                }
                ViewsCmd::Create { from_file } => {
                    confirm_destructive("Create a new view?", yes, agent_mode)?;
                    commands::views::run_create(&targets, &from_file, output).await?;
                }
                ViewsCmd::Update { id, from_file } => {
                    confirm_destructive(&format!("Update view '{id}'?"), yes, agent_mode)?;
                    commands::views::run_update(&targets, &id, &from_file, output).await?;
                }
                ViewsCmd::Delete { id } => {
                    confirm_destructive(&format!("Delete view '{id}'?"), yes, agent_mode)?;
                    commands::views::run_delete(&targets, &id).await?;
                }
                ViewsCmd::Folders { cmd } => match cmd {
                    ViewFoldersCmd::List => {
                        commands::views::run_folders_list(&targets, output).await?;
                    }
                    ViewFoldersCmd::Get { id } => {
                        commands::views::run_folders_get(&targets, &id, output).await?;
                    }
                    ViewFoldersCmd::Create { from_file } => {
                        confirm_destructive("Create a new view folder?", yes, agent_mode)?;
                        commands::views::run_folders_create(&targets, &from_file, output).await?;
                    }
                    ViewFoldersCmd::Update { id, from_file } => {
                        confirm_destructive(
                            &format!("Update view folder '{id}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::views::run_folders_update(&targets, &id, &from_file, output)
                            .await?;
                    }
                    ViewFoldersCmd::Delete { id } => {
                        confirm_destructive(
                            &format!("Delete view folder '{id}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::views::run_folders_delete(&targets, &id).await?;
                    }
                },
            },

            Commands::AiCenter { cmd } => match cmd {
                AiCenterCmd::Applications { cmd } => match cmd {
                    ApplicationsCmd::List {
                        page_size,
                        page_offset,
                        evaluation_type,
                    } => {
                        commands::ai_center::run_applications_list(
                            &targets,
                            page_size,
                            page_offset,
                            &evaluation_type,
                            output,
                        )
                        .await?;
                    }
                    ApplicationsCmd::Get { id } => {
                        commands::ai_center::run_applications_get(&targets, &id, output).await?;
                    }
                },
                AiCenterCmd::Evaluations { cmd } => match cmd {
                    EvaluationsCmd::List {
                        application,
                        subsystem,
                        evaluation_type,
                        page_size,
                        page_offset,
                    } => {
                        commands::ai_center::run_evaluations_list(
                            &targets,
                            application.as_deref(),
                            subsystem.as_deref(),
                            evaluation_type.as_deref(),
                            page_size,
                            page_offset,
                            output,
                        )
                        .await?;
                    }
                    EvaluationsCmd::Get { id } => {
                        commands::ai_center::run_evaluations_get(&targets, &id, output).await?;
                    }
                    EvaluationsCmd::Create { from_file } => {
                        confirm_destructive("Create a new AI evaluation?", yes, agent_mode)?;
                        commands::ai_center::run_evaluations_create(&targets, &from_file, output)
                            .await?;
                    }
                    EvaluationsCmd::Update { from_file, id } => {
                        confirm_destructive(
                            &format!("Update AI evaluation '{id}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::ai_center::run_evaluations_update(
                            &targets, &id, &from_file, output,
                        )
                        .await?;
                    }
                    EvaluationsCmd::Delete { id } => {
                        confirm_destructive(
                            &format!("Delete AI evaluation '{id}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::ai_center::run_evaluations_delete(&targets, &id, output).await?;
                    }
                },
                AiCenterCmd::CustomEvaluations { cmd } => match cmd {
                    CustomEvaluationsCmd::List => {
                        commands::ai_center::run_custom_evaluations_list(&targets, output).await?;
                    }
                    CustomEvaluationsCmd::ListForApplication { application_id } => {
                        commands::ai_center::run_custom_evaluations_for_application(
                            &targets,
                            &application_id,
                            output,
                        )
                        .await?;
                    }
                    CustomEvaluationsCmd::Create { from_file } => {
                        confirm_destructive("Create a new custom evaluation?", yes, agent_mode)?;
                        commands::ai_center::run_custom_evaluations_create(
                            &targets, &from_file, output,
                        )
                        .await?;
                    }
                    CustomEvaluationsCmd::Update { from_file, id } => {
                        confirm_destructive(
                            &format!("Update custom evaluation '{id}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::ai_center::run_custom_evaluations_update(
                            &targets, &id, &from_file, output,
                        )
                        .await?;
                    }
                    CustomEvaluationsCmd::Add {
                        evaluation_id,
                        application_id,
                    } => {
                        confirm_destructive(
                            &format!(
                                "Attach policy '{evaluation_id}' to application '{application_id}'?"
                            ),
                            yes,
                            agent_mode,
                        )?;
                        commands::ai_center::run_add_policy(
                            &targets,
                            &evaluation_id,
                            &application_id,
                            output,
                        )
                        .await?;
                    }
                    CustomEvaluationsCmd::Remove {
                        evaluation_id,
                        application_id,
                    } => {
                        confirm_destructive(
                            &format!(
                                "Detach policy '{evaluation_id}' from application '{application_id}'?"
                            ),
                            yes,
                            agent_mode,
                        )?;
                        commands::ai_center::run_remove_policy(
                            &targets,
                            &evaluation_id,
                            &application_id,
                            output,
                        )
                        .await?;
                    }
                },
                AiCenterCmd::Coverage => {
                    commands::ai_center::run_coverage(&targets, output).await?;
                }
                AiCenterCmd::ModelPricing { cmd } => match cmd {
                    ModelPricingCmd::Get => {
                        commands::ai_center::run_model_pricing_get(&targets, output).await?;
                    }
                    ModelPricingCmd::Set { from_file } => {
                        confirm_destructive("Set team model pricing?", yes, agent_mode)?;
                        commands::ai_center::run_model_pricing_set(&targets, &from_file, output)
                            .await?;
                    }
                },
                AiCenterCmd::Insights {
                    area,
                    dashboard,
                    tab,
                    include_all,
                    application,
                    subsystem,
                    server,
                    limit,
                } => {
                    let filters = commands::ai_center::insights::InsightFilters {
                        include_all,
                        application,
                        subsystem,
                        server,
                        // Scripts read -o json, so it gets full lists unless --limit is given.
                        limit: limit.or((output == OutputFormat::Text).then_some(5)),
                    };
                    commands::ai_center::run_insights(
                        &targets, area, dashboard, tab, &filters, output,
                    )
                    .await?;
                }
            },
            Commands::Iam { cmd } => match cmd {
                IamCmd::ApiKeys { cmd } => match cmd {
                    ApiKeysCmd::List => {
                        commands::api_keys::run_list(&targets, output).await?;
                    }
                    ApiKeysCmd::Get { id } => {
                        commands::api_keys::run_get(&targets, &id, output).await?;
                    }
                    ApiKeysCmd::Create { from_file } => {
                        confirm_destructive("Create a new API key?", yes, agent_mode)?;
                        commands::api_keys::run_create(&targets, &from_file, output).await?;
                    }
                    ApiKeysCmd::Update { from_file, id } => {
                        confirm_destructive(&format!("Update API key '{id}'?"), yes, agent_mode)?;
                        commands::api_keys::run_update(&targets, &id, &from_file, output).await?;
                    }
                    ApiKeysCmd::Delete { id } => {
                        confirm_destructive(&format!("Delete API key '{id}'?"), yes, agent_mode)?;
                        commands::api_keys::run_delete(&targets, &id).await?;
                    }
                    ApiKeysCmd::SendDataKeys => {
                        commands::api_keys::run_send_data_keys(&targets, output).await?;
                    }
                    ApiKeysCmd::Ensure {
                        name,
                        presets,
                        show_value,
                        value_file,
                    } => {
                        commands::api_keys::run_ensure(
                            &targets,
                            commands::api_keys::EnsureOptions {
                                name: &name,
                                presets: &presets,
                                show_value,
                                value_file: value_file.as_deref(),
                                yes,
                                agent_mode,
                            },
                            output,
                        )
                        .await?;
                    }
                    ApiKeysCmd::Admin { cmd } => match cmd {
                        ApiKeysAdminCmd::List => {
                            commands::api_keys::run_admin_list(&targets, output).await?;
                        }
                        ApiKeysAdminCmd::Delete { ids } => {
                            confirm_destructive("Bulk delete API keys?", yes, agent_mode)?;
                            commands::api_keys::run_admin_delete(&targets, &ids).await?;
                        }
                        ApiKeysAdminCmd::SetStatus { ids, active } => {
                            confirm_destructive(
                                &format!("Set API key status to active={active}?"),
                                yes,
                                agent_mode,
                            )?;
                            commands::api_keys::run_admin_set_status(&targets, &ids, active)
                                .await?;
                        }
                    },
                },
                IamCmd::Roles { cmd } => match cmd {
                    RolesCmd::List => {
                        commands::roles::run_list(&targets, output).await?;
                    }
                    RolesCmd::Get { id } => {
                        commands::roles::run_get(&targets, &id, output).await?;
                    }
                    RolesCmd::Create { from_file } => {
                        confirm_destructive("Create a new custom role?", yes, agent_mode)?;
                        commands::roles::run_create(&targets, &from_file, output).await?;
                    }
                    RolesCmd::Update { from_file, id } => {
                        confirm_destructive(&format!("Update role '{id}'?"), yes, agent_mode)?;
                        commands::roles::run_update(&targets, &id, &from_file, output).await?;
                    }
                    RolesCmd::Delete { id } => {
                        confirm_destructive(&format!("Delete role '{id}'?"), yes, agent_mode)?;
                        commands::roles::run_delete(&targets, &id).await?;
                    }
                    RolesCmd::System => {
                        commands::roles::run_system(&targets, output).await?;
                    }
                },
                IamCmd::Scopes { cmd } => match cmd {
                    ScopesCmd::List => {
                        commands::scopes::run_list(&targets, output).await?;
                    }
                    ScopesCmd::Get { id } => {
                        commands::scopes::run_get(&targets, &id, output).await?;
                    }
                    ScopesCmd::Create { from_file } => {
                        confirm_destructive("Create a new scope?", yes, agent_mode)?;
                        commands::scopes::run_create(&targets, &from_file, output).await?;
                    }
                    ScopesCmd::Update { from_file } => {
                        confirm_destructive("Update scope?", yes, agent_mode)?;
                        commands::scopes::run_update(&targets, &from_file, output).await?;
                    }
                    ScopesCmd::Delete { id } => {
                        confirm_destructive(&format!("Delete scope '{id}'?"), yes, agent_mode)?;
                        commands::scopes::run_delete(&targets, &id).await?;
                    }
                },
                IamCmd::Users { cmd } => match cmd {
                    UsersCmd::Search {
                        query,
                        status,
                        page_size,
                        page_token,
                        all,
                    } => {
                        commands::users::run_search(
                            &targets,
                            query.as_deref(),
                            status.as_deref(),
                            page_size,
                            page_token.as_deref(),
                            all,
                            output,
                        )
                        .await?;
                    }
                    UsersCmd::Get { user_id } => {
                        commands::users::run_get(&targets, &user_id, output).await?;
                    }
                    UsersCmd::Create { from_file } => {
                        confirm_destructive("Create user(s)?", yes, agent_mode)?;
                        commands::users::run_create(&targets, &from_file, output).await?;
                    }
                    UsersCmd::Update { from_file } => {
                        confirm_destructive("Update user(s)?", yes, agent_mode)?;
                        commands::users::run_update(&targets, &from_file, output).await?;
                    }
                    UsersCmd::SetStatus { user_ids, status } => {
                        confirm_destructive(
                            &format!("Set user status to '{status}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::users::run_set_status(&targets, &user_ids, &status).await?;
                    }
                },
                IamCmd::TeamGroups { cmd } => match cmd {
                    TeamGroupsCmd::List { page_size } => {
                        commands::team_groups::run_list(&targets, page_size, output).await?;
                    }
                    TeamGroupsCmd::Get { id } => {
                        commands::team_groups::run_get(&targets, &id, output).await?;
                    }
                    TeamGroupsCmd::GetByName { name } => {
                        commands::team_groups::run_get_by_name(&targets, &name, output).await?;
                    }
                    TeamGroupsCmd::Users {
                        group_id,
                        page_size,
                    } => {
                        commands::team_groups::run_users(&targets, &group_id, page_size, output)
                            .await?;
                    }
                    TeamGroupsCmd::Create { from_file } => {
                        confirm_destructive("Create a new team group?", yes, agent_mode)?;
                        commands::team_groups::run_create(&targets, &from_file, output).await?;
                    }
                    TeamGroupsCmd::Update { from_file, id } => {
                        confirm_destructive(
                            &format!("Update team group '{id}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::team_groups::run_update(&targets, &id, &from_file, output)
                            .await?;
                    }
                    TeamGroupsCmd::Delete { id } => {
                        confirm_destructive(
                            &format!("Delete team group '{id}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::team_groups::run_delete(&targets, &id).await?;
                    }
                },
                IamCmd::IpAccess { cmd } => match cmd {
                    IpAccessCmd::Get => {
                        commands::ip_access::run_get(&targets, output).await?;
                    }
                    IpAccessCmd::Create { from_file } => {
                        confirm_destructive("Create IP access rules?", yes, agent_mode)?;
                        commands::ip_access::run_create(&targets, &from_file, output).await?;
                    }
                    IpAccessCmd::Update { from_file } => {
                        confirm_destructive("Update IP access rules?", yes, agent_mode)?;
                        commands::ip_access::run_update(&targets, &from_file, output).await?;
                    }
                    IpAccessCmd::Delete => {
                        confirm_destructive(
                            "Delete all IP access rules? This removes all IP restrictions.",
                            yes,
                            agent_mode,
                        )?;
                        commands::ip_access::run_delete(&targets).await?;
                    }
                },
            },

            Commands::DataArchive { cmd } => match cmd {
                DataArchiveCmd::Metrics { cmd } => match cmd {
                    DataArchiveMetricsCmd::Get => {
                        commands::data_archive::run_metrics_get(&targets, output).await?;
                    }
                    DataArchiveMetricsCmd::Create { from_file } => {
                        confirm_destructive(
                            "Create metrics archive configuration?",
                            yes,
                            agent_mode,
                        )?;
                        commands::data_archive::run_metrics_create(&targets, &from_file, output)
                            .await?;
                    }
                    DataArchiveMetricsCmd::Update { from_file } => {
                        confirm_destructive(
                            "Update metrics archive configuration?",
                            yes,
                            agent_mode,
                        )?;
                        commands::data_archive::run_metrics_update(&targets, &from_file, output)
                            .await?;
                    }
                    DataArchiveMetricsCmd::Enable => {
                        confirm_destructive("Enable metrics archiving?", yes, agent_mode)?;
                        commands::data_archive::run_metrics_enable(&targets).await?;
                    }
                    DataArchiveMetricsCmd::Disable => {
                        confirm_destructive("Disable metrics archiving?", yes, agent_mode)?;
                        commands::data_archive::run_metrics_disable(&targets).await?;
                    }
                    DataArchiveMetricsCmd::Validate { from_file } => {
                        commands::data_archive::run_metrics_validate(&targets, &from_file, output)
                            .await?;
                    }
                },
                DataArchiveCmd::Logs { cmd } => match cmd {
                    DataArchiveLogsCmd::Get => {
                        commands::data_archive::run_logs_get(&targets, output).await?;
                    }
                    DataArchiveLogsCmd::Set { from_file } => {
                        confirm_destructive("Set logs archive target?", yes, agent_mode)?;
                        commands::data_archive::run_logs_set(&targets, &from_file, output).await?;
                    }
                },
            },

            Commands::Slos { cmd } => match cmd {
                SlosCmd::List => {
                    commands::slos::run_list(&targets, output).await?;
                }
                SlosCmd::Get { id } => {
                    commands::slos::run_get(&targets, &id, output).await?;
                }
                SlosCmd::Status {
                    ids,
                    last,
                    from,
                    to,
                    grouping_keys,
                    target,
                } => {
                    let query = commands::slos::api::SloStatusQuery::from_flags(
                        last.as_deref(),
                        from.as_deref(),
                        to.as_deref(),
                        grouping_keys,
                        target,
                    )?;
                    commands::slos::run_status(&targets, &ids, &query, output).await?;
                }
                SlosCmd::Create { from_file } => {
                    confirm_destructive("Create a new SLO?", yes, agent_mode)?;
                    commands::slos::run_create(&targets, &from_file, output).await?;
                }
                SlosCmd::Update { from_file } => {
                    confirm_destructive("Update SLO?", yes, agent_mode)?;
                    commands::slos::run_update(&targets, &from_file, output).await?;
                }
                SlosCmd::Delete { id } => {
                    confirm_destructive(&format!("Delete SLO '{id}'?"), yes, agent_mode)?;
                    commands::slos::run_delete(&targets, &id).await?;
                }
            },

            Commands::ProductAnalytics { cmd } => {
                run_product_analytics(&targets, cmd, yes, agent_mode, output).await?;
            }

            Commands::Infra { cmd } => match cmd {
                InfraCmd::Resources { cmd } => match cmd {
                    InfraResourcesCmd::Types => {
                        commands::infra::run_types(&targets, output).await?;
                    }
                    InfraResourcesCmd::Filters { category, r#type } => {
                        commands::infra::run_filters(
                            &targets,
                            category.as_deref(),
                            r#type.as_deref(),
                            output,
                        )
                        .await?;
                    }
                    InfraResourcesCmd::List {
                        category,
                        r#type,
                        match_all,
                        match_any,
                        name_filter,
                        scope,
                        start_row,
                        end_row,
                    } => {
                        if name_filter.is_some() || !scope.is_empty() {
                            commands::infra::run_list_legacy(
                                &targets,
                                category.as_deref(),
                                r#type.as_deref(),
                                name_filter.as_deref(),
                                &scope,
                                commands::infra::PageWindow { start_row, end_row },
                                output,
                            )
                            .await?;
                        } else {
                            commands::infra::run_list(
                                &targets,
                                category.as_deref(),
                                r#type.as_deref(),
                                &match_all,
                                &match_any,
                                commands::infra::PageWindow { start_row, end_row },
                                output,
                            )
                            .await?;
                        }
                    }
                    InfraResourcesCmd::HealthHistory { resource_ids } => {
                        commands::infra::run_health_history(&targets, &resource_ids, output)
                            .await?;
                    }
                    InfraResourcesCmd::ConfigChanges {
                        resource_ids,
                        from,
                        to,
                    } => {
                        commands::infra::run_config_changes(
                            &targets,
                            &resource_ids,
                            &from,
                            to.as_deref(),
                            output,
                        )
                        .await?;
                    }
                    InfraResourcesCmd::ConfigDiff {
                        resource_ids,
                        from,
                        to,
                    } => {
                        commands::infra::run_config_diff(
                            &targets,
                            &resource_ids,
                            &from,
                            to.as_deref(),
                            output,
                        )
                        .await?;
                    }
                    InfraResourcesCmd::RawData {
                        resource_id,
                        timestamp,
                    } => {
                        commands::infra::run_raw_data(
                            &targets,
                            &resource_id,
                            timestamp.as_deref(),
                            output,
                        )
                        .await?;
                    }
                },
                InfraCmd::HealthRules { cmd } => match cmd {
                    InfraHealthRulesCmd::List {
                        resource_type,
                        page_size,
                        page_token,
                    } => {
                        commands::infra::health_rules::run_list(
                            &targets,
                            &resource_type.selector(),
                            page_size,
                            page_token.as_deref(),
                            output,
                        )
                        .await?;
                    }
                    InfraHealthRulesCmd::Get { id } => {
                        commands::infra::health_rules::run_get(&targets, &id, output).await?;
                    }
                    InfraHealthRulesCmd::Create { from_file } => {
                        confirm_destructive("Create a new health rule?", yes, agent_mode)?;
                        commands::infra::health_rules::run_create(&targets, &from_file, output)
                            .await?;
                    }
                    InfraHealthRulesCmd::Update {
                        id,
                        update_mask,
                        from_file,
                    } => {
                        confirm_destructive(
                            &format!("Update health rule '{id}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::infra::health_rules::run_update(
                            &targets,
                            &id,
                            &update_mask,
                            &from_file,
                            output,
                        )
                        .await?;
                    }
                    InfraHealthRulesCmd::Delete { id } => {
                        confirm_destructive(
                            &format!("Delete health rule '{id}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::infra::health_rules::run_delete(&targets, &id).await?;
                    }
                    InfraHealthRulesCmd::Enable { id } => {
                        confirm_destructive(
                            &format!("Enable health rule '{id}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::infra::health_rules::run_set_enabled(
                            &targets, &id, true, output,
                        )
                        .await?;
                    }
                    InfraHealthRulesCmd::Disable { id } => {
                        confirm_destructive(
                            &format!("Disable health rule '{id}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::infra::health_rules::run_set_enabled(
                            &targets, &id, false, output,
                        )
                        .await?;
                    }
                    InfraHealthRulesCmd::Policies { resource_type } => {
                        commands::infra::health_rules::run_policies(
                            &targets,
                            &resource_type.selector(),
                            output,
                        )
                        .await?;
                    }
                },
            },

            Commands::ServiceCatalog { cmd } => match cmd {
                ServiceCatalogCmd::EntityTypes => {
                    commands::service_catalog::run_entity_types(&targets, output).await?;
                }
                ServiceCatalogCmd::Schema { entity_type } => {
                    commands::service_catalog::run_schema(&targets, &entity_type, output).await?;
                }
                ServiceCatalogCmd::Entities { entity_type } => {
                    commands::service_catalog::run_entities(&targets, &entity_type, output)
                        .await?;
                }
                ServiceCatalogCmd::Facets(FacetsArgs {
                        entity_types,
                        facets,
                        filters,
                        dimensions,
                        population,
                        start,
                        end,
                        search,
                        top_values,
                }) => {
                    commands::service_catalog::run_facets(
                        &targets,
                        &entity_types,
                        &facets,
                        &dimensions.with_filters(&filters, &entity_types)?,
                        &population,
                        &start,
                        &end,
                        search.as_deref(),
                        top_values,
                        output,
                    )
                    .await?;
                }
                ServiceCatalogCmd::Data(ServiceCatalogDataArgs {
                        entity_type,
                        start,
                        end,
                        columns,
                        group_by,
                        filters,
                        dimensions,
                        population,
                        sources,
                        span_kind,
                        aggregation,
                        page_size,
                        page_index,
                        sort_column,
                        sort_order,
                        name_search,
                }) => {
                    commands::service_catalog::run_data(
                        &targets,
                        &entity_type,
                        &start,
                        &end,
                        &columns,
                        &group_by,
                        &dimensions.with_filters(&filters, std::slice::from_ref(&entity_type))?,
                        &population,
                        &sources,
                        span_kind.as_deref(),
                        &aggregation,
                        &commands::service_catalog::DataControls {
                            page_size,
                            page_index,
                            sort_column: sort_column.as_deref(),
                            sort_order: sort_order.as_deref(),
                            name_search: name_search.as_deref(),
                        },
                        output,
                    )
                    .await?;
                }
                ServiceCatalogCmd::EntityData(ServiceCatalogEntityDataArgs {
                        entity_type,
                        entity_id,
                        start,
                        end,
                        columns,
                        group_by,
                        filters,
                        dimensions,
                        span_kind,
                        aggregation,
                }) => {
                    commands::service_catalog::run_entity_data(
                        &targets,
                        &entity_type,
                        &entity_id,
                        &start,
                        &end,
                        &columns,
                        &group_by,
                        &dimensions.with_filters(&filters, std::slice::from_ref(&entity_type))?,
                        span_kind.as_deref(),
                        &aggregation,
                        output,
                    )
                    .await?;
                }
                ServiceCatalogCmd::Insights(InsightsArgs {
                        entity_types,
                        filters,
                        environment,
                        population,
                        selection,
                        breakdowns,
                        top_values,
                        breakdown_sort,
                }) => {
                    commands::service_catalog::run_insights(
                        &targets,
                        &entity_types,
                        &environment.with_filters(&filters)?,
                        &population,
                        &selection.as_input(),
                        &breakdowns,
                        top_values,
                        breakdown_sort.as_deref(),
                        output,
                    )
                    .await?;
                }
                ServiceCatalogCmd::EntityInsights(EntityInsightsArgs {
                        entity_type,
                        entity_id,
                        system,
                        environments,
                        selection,
                        top_values,
                        breakdown_sort,
                }) => {
                    commands::service_catalog::run_entity_insights(
                        &targets,
                        &entity_type,
                        &entity_id,
                        system.as_deref(),
                        &environments,
                        &selection.as_input(),
                        top_values,
                        breakdown_sort.as_deref(),
                        output,
                    )
                    .await?;
                }
                ServiceCatalogCmd::InsightDrilldown(InsightDrilldownArgs {
                        insight_type,
                        entity_type,
                        filters,
                        environment,
                        population,
                        scope,
                        environment_match,
                        breakdowns,
                        top_values,
                        breakdown_sort,
                        sort,
                        sort_order,
                        page_index,
                        page_size,
                        name_search,
                }) => {
                    commands::service_catalog::run_insight_drilldown(
                        &targets,
                        &insight_type,
                        &entity_type,
                        &environment.with_filters(&filters)?,
                        &population,
                        scope.as_deref(),
                        environment_match.as_deref(),
                        &breakdowns,
                        top_values,
                        breakdown_sort.as_deref(),
                        sort.as_deref(),
                        sort_order.as_deref(),
                        page_index,
                        page_size,
                        name_search.as_deref(),
                        output,
                    )
                    .await?;
                }
                ServiceCatalogCmd::EntityInsightDrilldown(EntityInsightDrilldownArgs {
                        insight_type,
                        entity_type,
                        entity_id,
                        system,
                        dimension,
                        environments,
                        scope,
                }) => {
                    commands::service_catalog::run_entity_insight_drilldown(
                        &targets,
                        &insight_type,
                        &entity_type,
                        &entity_id,
                        system.as_deref(),
                        &dimension,
                        &environments,
                        scope.as_deref(),
                        output,
                    )
                    .await?;
                }
                ServiceCatalogCmd::InsightTypes { cmd } => {
                    let (archive, InsightTypesArgs { types }) = match cmd {
                        InsightTypesCmd::Archive(args) => (true, args),
                        InsightTypesCmd::Unarchive(args) => (false, args),
                    };
                    let insight_types =
                        commands::service_catalog::normalize_insight_types(&types)?;
                    let verb = if archive { "Archive" } else { "Unarchive" };
                    confirm_destructive(
                        &format!("{verb} insight types {} for the whole company?", types.join(", ")),
                        yes,
                        agent_mode,
                    )?;
                    commands::service_catalog::run_archive_insight_types(
                        &targets,
                        &insight_types,
                        archive,
                        output,
                    )
                    .await?;
                }
            },

            Commands::Rum { cmd } => match cmd {
                RumCmd::SourceMaps {
                    cmd: RumSourceMapsCmd::List { application },
                } => {
                    commands::rum::run_source_maps_list(&targets, application.as_deref(), output)
                        .await?;
                }
                RumCmd::Stacktrace {
                    application,
                    version,
                    platform,
                    frames,
                    from_file,
                } => {
                    let frames = commands::rum::collect_frames(&frames, from_file.as_deref())?;
                    commands::rum::run_stacktrace(
                        &targets,
                        &application,
                        &version,
                        &platform,
                        frames,
                        output,
                    )
                    .await?;
                }
            },

            Commands::Profiling { cmd } => match cmd {
                ProfilingCmd::Services(ProfilingServicesArgs {
                    category,
                    start,
                    end,
                    environments,
                    limit,
                    offset,
                    include_time_series,
                }) => {
                    commands::profiling::run_services(
                        &targets,
                        &category,
                        &start,
                        &end,
                        &environments,
                        limit,
                        offset,
                        include_time_series,
                        output,
                    )
                    .await?;
                }
                ProfilingCmd::Metadata(ProfilingMetadataArgs {
                    service,
                    start,
                    end,
                }) => {
                    commands::profiling::run_metadata(&targets, &service, &start, &end, output)
                        .await?;
                }
                ProfilingCmd::Filters(ProfilingFiltersArgs {
                    service,
                    profile_type,
                    start,
                    end,
                    filters,
                    max_values_per_key,
                }) => {
                    commands::profiling::run_filters(
                        &targets,
                        &service,
                        &profile_type,
                        &start,
                        &end,
                        &filters,
                        max_values_per_key,
                        output,
                    )
                    .await?;
                }
                ProfilingCmd::Metrics(ProfilingMetricsArgs {
                    service,
                    profile_type,
                    start,
                    end,
                    filters,
                    sum_by,
                    max_buckets,
                    limit,
                }) => {
                    commands::profiling::run_metrics(
                        &targets,
                        &service,
                        &profile_type,
                        &start,
                        &end,
                        &filters,
                        &sum_by,
                        max_buckets,
                        limit,
                        output,
                    )
                    .await?;
                }
                ProfilingCmd::FlameGraph(ProfilingFlameGraphArgs {
                    service,
                    profile_type,
                    start,
                    end,
                    filters,
                    show_kernel,
                    min_node_ratio,
                    max_depth,
                    top_functions,
                }) => {
                    commands::profiling::run_flame_graph(
                        &targets,
                        &service,
                        &profile_type,
                        &start,
                        &end,
                        &filters,
                        commands::profiling::FlameGraphOptions {
                            show_kernel,
                            min_node_ratio,
                            max_depth,
                            top_functions,
                        },
                        output,
                    )
                    .await?;
                }
            },

            Commands::SearchFields {
                text,
                search_type,
                dataset,
                limit,
                offset,
            } => match search_type {
                SearchType::Semantic => {
                    let dataset_str = match dataset {
                        SearchByValueDataset::Logs => "logs",
                        SearchByValueDataset::Spans => "spans",
                        SearchByValueDataset::All => {
                            bail!("--dataset all is only valid with -s value");
                        }
                    };
                    commands::search_fields::run(&targets, &text, dataset_str, limit, output)
                        .await?;
                }
                SearchType::Value => {
                    let dataset_str = match dataset {
                        SearchByValueDataset::Logs => "logs",
                        SearchByValueDataset::Spans => "spans",
                        SearchByValueDataset::All => "all",
                    };
                    commands::search_by_value::run(
                        &targets,
                        &text,
                        dataset_str,
                        limit,
                        offset,
                        output,
                    )
                    .await?;
                }
            },

            Commands::Datasets { cmd } => match cmd {
                DatasetsCmd::List { filter } => {
                    commands::datasets::run_list(&targets, filter.as_deref(), output).await?;
                }
                DatasetsCmd::Fields(FieldsSearchArgs {
                    datasets,
                    exact,
                    prefix,
                    contains,
                    labels,
                    start,
                    end,
                    limit,
                }) => {
                    let request = commands::datasets::fields_api::SearchKeypathsRequest {
                        datasets: commands::datasets::fields::parse_datasets(&datasets)?,
                        time_range: commands::datasets::fields::time_range(&start, &end)?,
                        keypath_filter: commands::datasets::fields::text_filter(exact, prefix, contains),
                        dimension_filter: commands::datasets::fields::parse_labels(&labels)?,
                        limit,
                    };
                    commands::datasets::fields::run_search(&targets, &request, output).await?;
                }
                DatasetsCmd::FieldValues(FieldValuesArgs {
                    keypath,
                    datasets,
                    exact,
                    prefix,
                    contains,
                    labels,
                    start,
                    end,
                    limit,
                }) => {
                    let request = commands::datasets::fields_api::GetKeypathSamplesRequest {
                        datasets: commands::datasets::fields::parse_datasets(&datasets)?,
                        keypath,
                        time_range: commands::datasets::fields::time_range(&start, &end)?,
                        dimension_filter: commands::datasets::fields::parse_labels(&labels)?,
                        limit,
                        value_filter: commands::datasets::fields::text_filter(exact, prefix, contains),
                    };
                    commands::datasets::fields::run_samples(&targets, &request, output).await?;
                }
            },

            Commands::Olly { cmd } => match cmd {
                OllyCmd::Ask {
                    message,
                    chat_id,
                    model,
                    reasoning_effort,
                    timeout,
                    files,
                    no_wait,
                    agent_to_agent_mode,
                } => {
                    commands::olly::run_ask(
                        &targets,
                        &message,
                        &files,
                        chat_id.as_deref(),
                        model.as_deref(),
                        reasoning_effort.as_deref(),
                        (!no_wait).then_some(timeout),
                        agent_to_agent_mode,
                        // Read-only profiles were dropped: name the one that ran.
                        selected_profiles
                            .first()
                            .and(execution_profiles.first())
                            .map(String::as_str),
                        output,
                    )
                    .await?;
                }
                OllyCmd::Automations { cmd } => match cmd {
                    OllyAutomationsCmd::List {
                        kind,
                        shared,
                        dashboard,
                    } => {
                        commands::olly::run_tasks_list(
                            &targets,
                            kind.as_deref(),
                            shared,
                            dashboard.as_deref(),
                            output,
                        )
                        .await?;
                    }
                    OllyAutomationsCmd::Get { task_id } => {
                        commands::olly::run_tasks_get(
                            &targets,
                            &task_id,
                            output,
                            max_direct,
                            &temp_dir,
                        )
                        .await?;
                    }
                    OllyAutomationsCmd::Create {
                        from_file,
                        title,
                        prompt,
                        model,
                        reasoning_effort,
                        start_at,
                        every,
                        monthly,
                    } => {
                        commands::olly::run_tasks_create(
                            &targets,
                            from_file.as_deref(),
                            commands::olly::TaskContentFlags {
                                title,
                                prompt,
                                model,
                                reasoning_effort,
                            },
                            start_at.map(|start_at| commands::olly::ScheduleFlags {
                                start_at,
                                every,
                                monthly,
                            }),
                            |action| confirm_destructive(action, yes, agent_mode),
                            output,
                        )
                        .await?;
                    }
                    OllyAutomationsCmd::Update {
                        task_id,
                        from_file,
                        title,
                        prompt,
                        model,
                        reasoning_effort,
                    } => {
                        commands::olly::run_tasks_update(
                            &targets,
                            &task_id,
                            from_file.as_deref(),
                            commands::olly::TaskContentFlags {
                                title,
                                prompt,
                                model,
                                reasoning_effort,
                            },
                            |action| confirm_destructive(action, yes, agent_mode),
                            output,
                        )
                        .await?;
                    }
                    OllyAutomationsCmd::SetSchedule {
                        task_id,
                        start_at,
                        every,
                        monthly,
                    } => {
                        confirm_destructive(
                            &format!("Replace the schedule of automation '{task_id}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::olly::run_tasks_set_schedule(
                            &targets,
                            &task_id,
                            commands::olly::ScheduleFlags {
                                start_at,
                                every,
                                monthly,
                            },
                            output,
                        )
                        .await?;
                    }
                    OllyAutomationsCmd::Enable { task_id } => {
                        confirm_destructive(
                            &format!("Enable automation '{task_id}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::olly::run_tasks_set_enabled(&targets, &task_id, true, output)
                            .await?;
                    }
                    OllyAutomationsCmd::Disable { task_id } => {
                        confirm_destructive(
                            &format!("Disable automation '{task_id}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::olly::run_tasks_set_enabled(&targets, &task_id, false, output)
                            .await?;
                    }
                    OllyAutomationsCmd::Share {
                        task_id,
                        with,
                        entity_id,
                    } => {
                        if with != "entities" && !entity_id.is_empty() {
                            bail!("--entity-id is only allowed with `--with entities`.");
                        }
                        confirm_destructive(
                            &format!("Share automation '{task_id}' with: {with}?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::olly::run_tasks_share(
                            &targets, &task_id, &with, &entity_id, output,
                        )
                        .await?;
                    }
                    OllyAutomationsCmd::Delete { task_id } => {
                        confirm_destructive(
                            &format!("Delete automation '{task_id}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::olly::run_tasks_delete(&targets, &task_id).await?;
                    }
                    OllyAutomationsCmd::Run { task_id } => {
                        confirm_destructive(
                            &format!(
                                "Run automation '{task_id}' now? It sends the task's \
                                 notifications like a scheduled run."
                            ),
                            yes,
                            agent_mode,
                        )?;
                        commands::olly::run_tasks_run(
                            &targets,
                            &task_id,
                            selected_profiles.first().map(String::as_str),
                            output,
                        )
                        .await?;
                    }
                    OllyAutomationsCmd::Runs { task_id } => {
                        commands::olly::run_tasks_runs(&targets, &task_id, output).await?;
                    }
                },
                OllyCmd::Interactions { cmd } => match cmd {
                    OllyInteractionsCmd::Get {
                        chat_id,
                        interaction_id,
                    } => {
                        commands::olly::run_interactions_get(
                            &targets,
                            &chat_id,
                            &interaction_id,
                            output,
                        )
                        .await?;
                    }
                },
                OllyCmd::Artifacts { cmd } => match cmd {
                    OllyArtifactsCmd::List {
                        chat_id,
                        artifact_type,
                        start,
                        end,
                        limit,
                        offset,
                    } => {
                        let filters = commands::olly::api::ArtifactListFilters {
                            chat_id,
                            artifact_type,
                            start,
                            end,
                            limit,
                            offset,
                        };
                        commands::olly::run_artifacts_list(&targets, filters, output).await?;
                    }
                    OllyArtifactsCmd::Get { artifact_id } => {
                        commands::olly::run_artifacts_get(
                            &targets,
                            &artifact_id,
                            output,
                            max_direct,
                            &temp_dir,
                        )
                        .await?;
                    }
                },
                OllyCmd::Chats { cmd } => match cmd {
                    OllyChatsCmd::List {
                        chat_type,
                        metadata,
                        limit,
                        offset,
                    } => {
                        commands::olly::run_chats_list(
                            &targets,
                            chat_type.as_deref(),
                            metadata.as_deref(),
                            limit,
                            offset,
                            output,
                        )
                        .await?;
                    }
                    OllyChatsCmd::Get { chat_id } => {
                        commands::olly::run_chats_get(
                            &targets,
                            &chat_id,
                            output,
                            max_direct,
                            &temp_dir,
                        )
                        .await?;
                    }
                    OllyChatsCmd::Rename { chat_id, title } => {
                        confirm_destructive(
                            &format!("Rename chat '{chat_id}' to '{title}'?"),
                            yes,
                            agent_mode,
                        )?;
                        commands::olly::run_chats_rename(&targets, &chat_id, &title).await?;
                    }
                    OllyChatsCmd::Delete { chat_id } => {
                        confirm_destructive(
                            &format!(
                                "Delete chat '{chat_id}'? Its interactions, artifacts and \
                                 uploaded files are deleted too."
                            ),
                            yes,
                            agent_mode,
                        )?;
                        commands::olly::run_chats_delete(&targets, &chat_id).await?;
                    }
                    OllyChatsCmd::Share {
                        chat_id,
                        with,
                        entity_id,
                    } => {
                        if with != "entities" && !entity_id.is_empty() {
                            bail!("--entity-id is only allowed with `--with entities`.");
                        }
                        confirm_destructive(
                            &format!(
                                "Share chat '{chat_id}' with: {}?",
                                commands::olly::share_audience(&with, &entity_id)
                            ),
                            yes,
                            agent_mode,
                        )?;
                        commands::olly::run_chats_share(&targets, &chat_id, &with, &entity_id)
                            .await?;
                    }
                    // Stopping is urgent and only ends a running answer, so it
                    // does not prompt. `--read-only` still blocks it.
                    OllyChatsCmd::Stop {
                        chat_id,
                        interaction_id,
                    } => {
                        commands::olly::run_chats_stop(&targets, &chat_id, &interaction_id)
                            .await?;
                    }
                },
                OllyCmd::Models => {
                    commands::olly::run_models(&targets, output).await?;
                }
                OllyCmd::Rules { team, cmd } => {
                    use commands::olly::api::Scope;
                    let scope = Scope::from_team_flag(team);
                    let kind = scope.label();
                    match cmd {
                        OllyRulesCmd::List => {
                            commands::olly::run_rules_list(&targets, scope, output).await?;
                        }
                        OllyRulesCmd::Get { rule_id } => {
                            commands::olly::run_rules_get(&targets, scope, &rule_id, output)
                                .await?;
                        }
                        OllyRulesCmd::Create { rule } => {
                            let text = commands::olly::read_rule_text(&rule)?;
                            confirm_destructive(
                                &format!("Create a {kind} rule?"),
                                yes,
                                agent_mode,
                            )?;
                            commands::olly::run_rules_create(&targets, scope, &text, output)
                                .await?;
                        }
                        OllyRulesCmd::Update { rule_id, rule } => {
                            let text = commands::olly::read_rule_text(&rule)?;
                            confirm_destructive(
                                &format!("Replace the text of {kind} rule '{rule_id}'?"),
                                yes,
                                agent_mode,
                            )?;
                            commands::olly::run_rules_update(
                                &targets,
                                scope,
                                &rule_id,
                                Some(&text),
                                None,
                                output,
                            )
                            .await?;
                        }
                        OllyRulesCmd::Enable { rule_id } => {
                            confirm_destructive(
                                &format!("Enable {kind} rule '{rule_id}'?"),
                                yes,
                                agent_mode,
                            )?;
                            commands::olly::run_rules_update(
                                &targets,
                                scope,
                                &rule_id,
                                None,
                                Some(true),
                                output,
                            )
                            .await?;
                        }
                        OllyRulesCmd::Disable { rule_id } => {
                            confirm_destructive(
                                &format!("Disable {kind} rule '{rule_id}'?"),
                                yes,
                                agent_mode,
                            )?;
                            commands::olly::run_rules_update(
                                &targets,
                                scope,
                                &rule_id,
                                None,
                                Some(false),
                                output,
                            )
                            .await?;
                        }
                        OllyRulesCmd::Delete { rule_id } => {
                            confirm_destructive(
                                &format!("Delete {kind} rule '{rule_id}'?"),
                                yes,
                                agent_mode,
                            )?;
                            commands::olly::run_rules_delete(&targets, scope, &rule_id).await?;
                        }
                    }
                }
                OllyCmd::Skills { team, cmd } => {
                    use commands::olly::api::{Scope, SkillFields};
                    let scope = Scope::from_team_flag(team);
                    let kind = scope.label();
                    match cmd {
                        OllySkillsCmd::List { include_content } => {
                            commands::olly::run_skills_list(
                                &targets,
                                scope,
                                include_content,
                                output,
                                max_direct,
                                &temp_dir,
                            )
                            .await?;
                        }
                        OllySkillsCmd::Get { skill_id } => {
                            commands::olly::run_skills_get(&targets, scope, &skill_id, output)
                                .await?;
                        }
                        OllySkillsCmd::Create {
                            name,
                            description,
                            content_file,
                            skill_file,
                            manual,
                        } => {
                            let input = commands::olly::skill_input(
                                name,
                                description,
                                content_file.as_deref(),
                                skill_file.as_deref(),
                            )?;
                            // Without --skill-file clap requires both flags.
                            let name = input.name.context(
                                "The frontmatter of --skill-file has no `name`. Pass --name.",
                            )?;
                            let description = input.description.context(
                                "The frontmatter of --skill-file has no `description`. Pass --description.",
                            )?;
                            confirm_destructive(
                                &format!("Create {kind} Olly skill '{name}'?"),
                                yes,
                                agent_mode,
                            )?;
                            let fields = SkillFields {
                                name: Some(&name),
                                description: Some(&description),
                                content: input.content.as_deref(),
                                manual: manual.then_some(true),
                                ..Default::default()
                            };
                            commands::olly::run_skills_create(&targets, scope, &fields, output)
                                .await?;
                        }
                        OllySkillsCmd::Update {
                            skill_id,
                            name,
                            description,
                            content_file,
                            skill_file,
                            manual,
                        } => {
                            let input = commands::olly::skill_input(
                                name,
                                description,
                                content_file.as_deref(),
                                skill_file.as_deref(),
                            )?;
                            confirm_destructive(
                                &format!("Update {kind} Olly skill '{skill_id}'?"),
                                yes,
                                agent_mode,
                            )?;
                            let fields = SkillFields {
                                name: input.name.as_deref(),
                                description: input.description.as_deref(),
                                content: input.content.as_deref(),
                                manual,
                                ..Default::default()
                            };
                            commands::olly::run_skills_update(
                                &targets, scope, &skill_id, &fields, output,
                            )
                            .await?;
                        }
                        OllySkillsCmd::Enable { skill_id } => {
                            confirm_destructive(
                                &format!("Enable {kind} Olly skill '{skill_id}'?"),
                                yes,
                                agent_mode,
                            )?;
                            let fields = SkillFields {
                                enabled: Some(true),
                                ..Default::default()
                            };
                            commands::olly::run_skills_update(
                                &targets, scope, &skill_id, &fields, output,
                            )
                            .await?;
                        }
                        OllySkillsCmd::Disable { skill_id } => {
                            confirm_destructive(
                                &format!("Disable {kind} Olly skill '{skill_id}'?"),
                                yes,
                                agent_mode,
                            )?;
                            let fields = SkillFields {
                                enabled: Some(false),
                                ..Default::default()
                            };
                            commands::olly::run_skills_update(
                                &targets, scope, &skill_id, &fields, output,
                            )
                            .await?;
                        }
                        OllySkillsCmd::Delete { skill_id } => {
                            confirm_destructive(
                                &format!("Delete {kind} Olly skill '{skill_id}'?"),
                                yes,
                                agent_mode,
                            )?;
                            commands::olly::run_skills_delete(&targets, scope, &skill_id).await?;
                        }
                    }
                }
            },
            Commands::Context { cmd } => {
                let confirmation = commands::context::Confirmation { yes, agent_mode };
                match cmd {
                    ContextCmd::Get { subjects, paging } => {
                        commands::context::run_get(
                            &targets,
                            &subjects,
                            paging.limit,
                            paging.offset,
                            output,
                        )
                        .await?;
                    }
                    ContextCmd::Memories { cmd } => {
                        let kind = commands::context::api::Kind::Memory;
                        run_context_entry_cmd(&targets, kind, cmd, confirmation, output).await?;
                    }
                    ContextCmd::Instructions { cmd } => {
                        let kind = commands::context::api::Kind::Instruction;
                        run_context_entry_cmd(&targets, kind, cmd, confirmation, output).await?;
                    }
                    ContextCmd::History { filter } => {
                        commands::context::run_team_history(&targets, &filter, output).await?;
                    }
                    ContextCmd::Subjects => {
                        commands::context::run_subjects(&targets, output).await?;
                    }
                    ContextCmd::Settings { cmd } => match cmd {
                        ContextSettingsCmd::Get => {
                            commands::context::run_settings_get(&targets, output).await?;
                        }
                        ContextSettingsCmd::Update { enabled } => {
                            commands::context::run_settings_update(
                                &targets,
                                enabled,
                                confirmation,
                                output,
                            )
                            .await?;
                        }
                    },
                }
            }
        } // end match cli.command
        Ok::<(), anyhow::Error>(())
    }
    .await;

    // Bounded by the report's own timeout; errors are already swallowed.
    let _ = onboarding_task.await;

    // Print update notice after command output so it doesn't scroll off.
    // Using a separate result variable (rather than ?) ensures the notice
    // fires even when the command returns an error — same behaviour as `gh`.
    if output == OutputFormat::Toon {
        update_check::maybe_print_toon_meta();
    } else {
        update_check::maybe_print_notice(output);
    }

    cmd_result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_experimental_command_is_a_top_level_command() {
        let all: Vec<&str> = experimental::FEATURES
            .iter()
            .flat_map(|f| f.commands.iter().copied())
            .collect();
        let cmd = command_with_hidden(&all);
        for name in all {
            let sub = cmd.find_subcommand(name).expect(name);
            assert!(sub.is_hide_set(), "{name} not hidden");
        }
    }

    #[test]
    fn hidden_commands_leave_the_rest_visible() {
        let cmd = command_with_hidden(&["cleanup"]);
        assert!(cmd.find_subcommand("cleanup").unwrap().is_hide_set());
        assert!(!cmd.find_subcommand("logs").unwrap().is_hide_set());
    }

    #[test]
    fn parse_target_percentage_keeps_decimals_and_rejects_out_of_range() {
        assert_eq!(parse_target_percentage("99.9").unwrap(), 99.9);
        assert_eq!(parse_target_percentage("100").unwrap(), 100.0);
        assert!(parse_target_percentage("100.1").is_err());
        assert!(parse_target_percentage("-1").is_err());
        assert!(parse_target_percentage("NaN").is_err());
    }

    #[test]
    fn parse_completions_shell_accepts_supported_shells() {
        assert_eq!(parse_completions_shell("zsh").unwrap(), Shell::Zsh);
        assert_eq!(parse_completions_shell("bash").unwrap(), Shell::Bash);
        assert_eq!(parse_completions_shell("fish").unwrap(), Shell::Fish);
    }

    #[test]
    fn parse_completions_shell_rejects_elvish() {
        // Elvish is a valid clap_complete Shell variant but cx has no adapter
        // for it, so the `cx init --install-completions` flag must reject it
        // up front rather than fail later at registration time.
        let err = parse_completions_shell("elvish").unwrap_err();
        assert!(err.contains("elvish"), "error should name the bad shell");
        assert!(
            err.contains("zsh") && err.contains("bash") && err.contains("fish"),
            "error should list the supported shells"
        );
    }

    #[test]
    fn parse_completions_shell_rejects_powershell_without_path() {
        // PowerShell has no default install path, so it isn't offered by the
        // flag (the interactive picker's "Other" + explicit path covers it).
        assert!(parse_completions_shell("powershell").is_err());
    }

    #[test]
    fn parse_completions_shell_rejects_garbage() {
        assert!(parse_completions_shell("not-a-shell").is_err());
    }

    #[test]
    fn users_search_caps_page_size_and_keeps_page_token_apart() {
        let parse = |args: &[&str]| {
            Cli::try_parse_from(["cx", "iam", "users", "search"].iter().chain(args)).map(|_| ())
        };
        assert!(parse(&["--page-size", "300"]).is_ok());
        assert!(parse(&["--page-size", "301"]).is_err());
        assert!(parse(&["--query", "a", "--page-token", "300"]).is_err());
        assert!(parse(&["--all", "--page-token", "300"]).is_err());
    }

    #[test]
    fn ai_center_insights_needs_area_or_dashboard() {
        let parse = |args: &[&str]| {
            Cli::try_parse_from(["cx", "ai-center", "insights"].iter().chain(args)).map(|_| ())
        };
        let missing = parse(&[]).unwrap_err().to_string();
        assert!(
            missing.contains("--area") && missing.contains("--dashboard"),
            "{missing}"
        );
        assert!(parse(&["--area", "code-agents"]).is_ok());
        assert!(parse(&["--dashboard", "cursor"]).is_ok());
        assert!(parse(&["--area", "code-agents", "--dashboard", "cursor"]).is_ok());
    }

    fn datasets_command(args: &[&str]) -> Result<DatasetsCmd, clap::Error> {
        let cli = Cli::try_parse_from(["cx", "datasets"].iter().chain(args))?;
        match cli.command {
            Commands::Datasets { cmd } => Ok(cmd),
            _ => panic!("not a datasets command"),
        }
    }

    #[test]
    fn datasets_fields_takes_the_search_flags() {
        match datasets_command(&["fields", "--contains", "pod"]).unwrap() {
            DatasetsCmd::Fields(search) => assert_eq!(search.contains, ["pod"]),
            _ => panic!("not a search"),
        }
    }

    #[test]
    fn datasets_field_values_takes_the_field() {
        match datasets_command(&["field-values", "$m.severity"]).unwrap() {
            DatasetsCmd::FieldValues(values) => assert_eq!(values.keypath, "$m.severity"),
            _ => panic!("not field values"),
        }
    }

    fn service_catalog_data(args: &[&str]) -> Result<ServiceCatalogDataArgs, clap::Error> {
        let base = [
            "cx",
            "service-catalog",
            "data",
            "service",
            "--start",
            "now-1h",
            "--end",
            "now",
            "--column",
            "p99",
        ];
        let cli = Cli::try_parse_from(base.iter().chain(args))?;
        match cli.command {
            Commands::ServiceCatalog {
                cmd: ServiceCatalogCmd::Data(data),
            } => Ok(data),
            _ => panic!("not service-catalog data"),
        }
    }

    #[test]
    fn service_catalog_data_limit_is_the_page_size() {
        let Ok(data) = service_catalog_data(&["--limit", "10", "--sort-column", "p99"]) else {
            panic!("--limit with --sort-column should parse");
        };
        assert_eq!(data.page_size, Some(10));
        assert_eq!(data.sort_column.as_deref(), Some("p99"));
    }

    #[test]
    fn service_catalog_data_rejects_paging_flags_without_what_they_need() {
        for (args, missing) in [
            (&["--limit", "10"][..], "--sort-column"),
            (&["--page-index", "1"], "--page-size"),
            (&["--sort-order", "asc"], "--sort-column"),
        ] {
            let Err(err) = service_catalog_data(args) else {
                panic!("{args:?} parsed");
            };
            assert_eq!(
                err.kind(),
                clap::error::ErrorKind::MissingRequiredArgument,
                "{args:?}"
            );
            assert!(err.to_string().contains(missing), "{args:?}: {err}");
        }
    }

    #[test]
    fn global_options_work_before_a_datasets_subcommand() {
        for args in [
            &["-o", "json", "field-values", "$m.severity"][..],
            &["--read-only", "fields", "--contains", "pod"],
        ] {
            assert!(datasets_command(args).is_ok(), "{args:?}");
        }
    }
}

#[cfg(test)]
mod cli_definition_tests {
    use clap::{CommandFactory, Parser};

    use super::{CasesCmd, Cli, Commands};

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn cases_create_case_label_does_not_select_profiles() {
        let cli = Cli::try_parse_from([
            "cx",
            "cases",
            "create",
            "--title",
            "t",
            "--priority",
            "P5",
            "--description",
            "d",
            "--case-label",
            "routing.team=payments",
        ])
        .expect("cases create parses");
        assert!(cli.label.is_empty());
        let Commands::Cases {
            cmd: CasesCmd::Create { labels, .. },
        } = cli.command
        else {
            panic!("expected cases create");
        };
        assert_eq!(labels, ["routing.team=payments"]);
    }
}

#[cfg(test)]
mod ai_center_insights_flag_tests {
    use clap::Parser;

    use super::{AiCenterCmd, Cli, Commands};

    #[test]
    fn insights_limit_has_no_parse_default_and_include_all_conflicts_with_tab() {
        let cli = Cli::try_parse_from(["cx", "ai-center", "insights", "--area", "code-agents"])
            .expect("insights parses");
        let Commands::AiCenter {
            cmd: AiCenterCmd::Insights { limit, .. },
        } = cli.command
        else {
            panic!("expected ai-center insights");
        };
        assert_eq!(limit, None);
        let both = [
            "cx",
            "ai-center",
            "insights",
            "--area",
            "code-agents",
            "--tab",
            "cost",
            "--include-all",
        ];
        assert!(Cli::try_parse_from(both).is_err());
    }
}
