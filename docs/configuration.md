# Advanced configuration

`cx` stores all configuration under `~/.cx/`.

## Directory structure

```
~/.cx/
  config.toml              # Global settings
  profiles/
    default.toml           # Default profile
    prod.toml              # Named profile
    staging.toml           # Named profile
  cache/
    docs/                  # Docs search index (about 14 MB), safe to delete
```

`cx init` writes the settings and a profile for you. `config.toml` holds the settings that apply to
every profile, including [`allow_risky_commands`](#global-config-cxconfigtoml)
and [`olly_enabled`](#global-config-cxconfigtoml), which are on by default. You
can edit them there at any time. Each file under `profiles/` is one connection to
Coralogix: its region or endpoint, its credentials, and its default output
format. Add as many as you have teams (see
[Multi-profile fan-out](multi-profile.md)).

### Custom configuration directory

To create the `.cx/` directory under a different parent directory, set
`CX_HOME`. For example:

```bash
export CX_HOME="$HOME/.config"
```

With this setting, `cx` stores its configuration in `~/.config/.cx/`,
including `config.toml` and `profiles/`. When `CX_HOME` is not set, the default
remains `~/.cx/`.

## Profiles

`cx init` creates your first profile as part of setup — see the
[Quick start](quickstart.md) for that walkthrough. This page covers what it wrote.

`cx init` asks where to store the secret. The default on each platform, and
what happens when that write fails, is in
[Credentials on macOS](#credentials-on-macos). It defaults these rather than
prompting: profile name `default`, no label, and `json` as the profile's
default output format.

Set `default_output_format` in the profile TOML (or pass `-o text`) if you would
rather read the output by eye than hand it to an agent.

It is idempotent — a bare re-run skips the profile step if a profile exists and
skips the skills step if the skills are installed. Any command that needs
credentials on a machine with no profile points you back at it:

```
No Coralogix profile is configured.
Run `cx init` to set up a profile and get started.
```

### Managing profiles

| Command | Purpose |
|---|---|
| `cx profiles list` | List every configured profile, including its read-only status and which one is the default. `--label <name>` (repeatable, or comma-separated) shows only profiles that have any of those labels, which is the set the global `--label` flag would run against. |
| `cx profiles add [NAME]` | Create or reconfigure a profile (see below). |
| `cx profiles refresh <NAME>` | Sign an OAuth profile in again. Keeps its region and settings; only the tokens change. |
| `cx profiles set-default <NAME>` | Make an existing profile the default, so commands without `-p` use it. |
| `cx profiles migrate` | macOS only. Recreate every `os_store` profile's Keychain secrets using the currently running `cx` installation's Keychain backend. Use it after switching between a signed release and Homebrew, Cargo, or another unsigned build. File-backed profiles are skipped. |
| `cx profiles labels <VERB> <NAME>` | Show or change a profile's labels without reconfiguring it. Verbs: `get`, `add`, `remove`, `set`, `clear`. Labels go behind `--label` (repeatable or comma-separated), for example `cx profiles labels add prod-eu --label prod,eu`. Credentials and region are untouched. |
| `cx profiles delete <NAME>` | Delete a profile and its stored credentials. Asks for confirmation; `-f`/`--force` skips it. |

Naming a profile that doesn't exist is an error, not a fall back to the default:

```
Profile 'prod-us' not found. Run `cx profiles add` to set it up.
```

### Adding and reconfiguring profiles

`cx profiles add <name>` is the full-control path — use it for every profile after
the first, and for anything `init` doesn't ask about:

```sh
cx profiles add <name>
```

At the prompts, in order:

1. **Profile name** — asked only when you don't pass one. The first profile on the machine is pre-filled as `default`.
2. **Reconfigure?** — if a profile of that name already exists, `cx` asks `Reconfigure profile '<name>'?` before touching it. `--force` skips the confirmation.
3. **Authentication method** — `OAuth (browser login)` (recommended) opens your browser and stores tokens securely. Select `API key (paste manually)` to use a static key instead.
4. **Region / Coralogix URL** — your Coralogix region (e.g. `eu2`, `us1`), or paste your Coralogix URL. See [Regions](#regions) for the full list.
5. **Credential storage** — on the OAuth path this reads `Where should OAuth tokens be stored?`. On macOS and Windows, `os-store` is preselected and saves the secret in the Keychain or Windows Credential Manager. On glibc Linux, `file` is preselected and saves credentials in the profile TOML with `0600` permissions; `os-store` is the other choice (D-Bus Secret Service). On Linux musl builds, `file` is the only storage option. If you choose `os-store` and that store is unavailable (for example Linux without a Secret Service, or a Keychain or Credential Manager write that fails), setup saves the secret in the profile file instead. A prompt-free run uses the same default and the same fallback.
6. **Labels** — optional tags to group or identify profiles (e.g. `prod, eu`). Leave the prompt empty to keep the labels already on the profile. `--label` sets them without asking; repeat it or separate values with commas. To change labels on an existing profile later, use `cx profiles labels add <name> --label <label>` instead of reconfiguring.
7. **Default output format** — `text`, `json`, or `toon`.
8. **Set as default?** — asked for every profile *after* the first (`Set '<name>' as the default profile?`). The first profile you create always becomes the default. `--set-default` answers this up front.

Creating the first profile on a machine also writes the two global settings,
`allow_risky_commands` and `olly_enabled`. Both are on from the start, so Olly
and the full command set are available with no extra setup. Pass `--disable-olly`
to create the first profile with Olly switched off, and change either later in
[`config.toml`](#global-config-cxconfigtoml).

When an OAuth session expires, the next command on a terminal opens the sign-in
page for the same team, then continues. To sign in again yourself, run
`cx profiles refresh <name>`. It keeps the profile's settings.

If using an API key, it must be a [Team Key](https://coralogix.com/docs/user-guides/account-management/api-keys/api-keys/#team-keys) or [Personal Key](https://coralogix.com/docs/user-guides/account-management/api-keys/api-keys/#personal-keys). [Send-Your-Data](https://coralogix.com/docs/user-guides/account-management/api-keys/send-your-data-api-key/) / ingress keys will not work.

### Non-interactive setup (CI, containers, coding agents)

The prompt-free `cx init` one-liner lives in the
[Quick start](quickstart.md#2-run-the-setup). Two behaviours are worth knowing
when you script it:

- Env-sourced values (`CX_API_KEY`, `CX_REGION`, `CX_PROFILE`) do not count as
  "flags typed on the command line", so they never break a bare re-run.
- Passing profile flags when a profile already exists fails rather than reporting
  a misleading success — add `--force` to reconfigure it.

`cx profiles add` takes the same treatment for additional profiles. Any value
supplied by flag or environment variable is never prompted for, and a run that
supplies both credentials and a region/URL prompts for nothing at all:

```sh
cx profiles add prod --region eu2                      # region answered, rest prompted
cx profiles add --oauth --region eu2                   # straight to browser login
cx profiles add --url https://myteam.app.eu2.coralogix.com --api-key $KEY
cx profiles add prod --region eu2 --label prod --label eu
CX_API_KEY=$KEY cx profiles add --region us1 --force   # non-interactive overwrite
```

The positional `[NAME]` is prompted for when you omit it — but **only on a
terminal**. Non-interactively an omitted name becomes `default`; it is the one
value `cx` fills in for you without asking, so name the profile explicitly in
scripts unless you mean to write the default one.

| Flag | Purpose |
|---|---|
| `--name <NAME>` | Profile name, as an alternative to the positional argument. Called `--name` rather than `--profile` to stay clear of the global `--profile` selector. |
| `--url <URL>` | Derive the region from a Coralogix URL (your browser URL works). A URL `cx` doesn't recognise is used as a custom API endpoint — see [Custom or non-standard environments](#custom-or-non-standard-environments-byoc-private-link). Alternative to `--region`. |
| `--region <REGION>` | Region short-name (`us1`, `us2`, `us3`, `eu1`, `eu2`, `ap1`, `ap2`, `ap3`). |
| `--api-key <KEY>` | Team Key or Personal Key. Also read from `CX_API_KEY`. |
| `--oauth` | Use browser login and skip the auth-method prompt. Takes precedence over `--api-key`. Prints the sign-in URL, so it works without a terminal too (which then requires `--url` or `--region`). |
| `--force` | Overwrite an existing profile without prompting. |
| `--set-default` | Make this the default profile without prompting. |
| `--label <LABEL>` | Labels for this profile. Repeat the flag or pass a comma-separated list (`--label prod,eu`). Whitespace is trimmed; empty values and duplicates are dropped. Omit it when reconfiguring to keep the profile's existing labels. |
| `--disable-olly` | Create the first profile with the Olly AI assistant switched off. Only meaningful for the first profile, since that is when `olly_enabled` is written. No prompt either way. |
| `-h` / `--help` | `--help` prints the full reference above; `-h` prints a short summary. |

Without a terminal, a missing required value is an error rather than a prompt, and
an existing profile is only overwritten with `--force`.

For environments with no profile file at all, see
[env-only mode](#environment-variables).

## Authentication methods

### OAuth (default)

OAuth uses the standard browser-based Authorization Code + PKCE flow.

- Tokens (`access_token`, `refresh_token`, `id_token`) are persisted using the chosen `credential_storage` backend. `file` writes them inline in the profile TOML. The default backend is `os-store` on macOS and Windows and `file` on Linux; an OS-store write failure falls back to `file`.
- The access token is silently refreshed on each `cx` invocation when it is within 30 seconds of expiry. The refreshed token set is written back to the same backend.
- If the session needs re-authentication, running a command opens the sign-in page showing only the profile's team, then continues. If the sign-in still comes back for a different team (for example, the first re-login of a profile that has not recorded its team yet), `cx` discards it, leaves the profile unchanged, and offers to reopen the sign-in page.
- This happens only on an interactive terminal. When output is piped or `cx` runs under a coding agent, it exits with an actionable message instead:

  ```
  Run cx profiles refresh <name> to sign in again.
  ```

#### Custom or non-standard environments (BYOC / private-link)

If your environment is not in the standard region list, choose `Custom endpoint (BYOC / private link)` at the region prompt and type the endpoint:

```
Region / Coralogix URL: Custom endpoint (BYOC / private link)
Base URL (e.g. https://api.myenv.coralogix.com): https://api.myenv.example.com
OAuth client ID: abc123-my-client
```

You usually get here without choosing it deliberately: paste any URL `cx` can't
map to a known region and the picker filters down to this option, keeping the URL
you already typed rather than asking again.

```
Region / Coralogix URL: Custom endpoint (BYOC / private link)
Couldn't map that URL to a known region - using it as a custom endpoint: https://api.myenv.example.com
OAuth client ID: abc123-my-client
```

The base URL is used both as the API endpoint and for OpenID Connect discovery (`{base_url}/oauth/.well-known/openid-configuration`). The client ID is stored in the profile TOML (`oauth_client_id`) since there is no built-in mapping for it.

Two things to watch when you paste rather than type:

- **Paste the API base URL, not a page you were looking at.** `cx` only trims a
  trailing slash and adds `https://` when the scheme is missing — it does **not**
  strip a path, query, or fragment. Pasting a console deep link such as
  `http://myenv.example.com:4200/#/olly` stores exactly that as the endpoint, and
  every later request is built on top of it. Trim it back to scheme, host, and
  port.
- **`http://` is accepted**, which is what makes a local or private-link
  deployment on a plain-HTTP address work. Nothing warns you, so double-check the
  scheme is the one you meant.

For a `Custom` region where `/identity/whoami` can't resolve a console link, set
`console_url` in the profile TOML by hand — see [Console links](#console-links).

#### Don't know your region? Paste your URL

The region prompt is a single searchable list — `Region / Coralogix URL:` — with
one row per region, labelled with its app domain (`(eu2) app.eu2.coralogix.com`),
plus a `Custom endpoint (BYOC / private link)` row at the bottom. `eu2` is
highlighted when the prompt opens.

You do not have to know your region. Paste the URL you use in the browser
(e.g. `https://myteam.app.eu2.coralogix.com`) into the prompt and the list filters
down to the one region it belongs to — press Enter to take it. `cx` recognises the
Coralogix app and API domains:

| URL you paste | Derived region |
|---|---|
| `https://<team>.app.coralogix.us` | `us1` |
| `https://<team>.app.cx498.coralogix.com` | `us2` |
| `https://<team>.app.us3.coralogix.com` | `us3` |
| `https://<team>.coralogix.com` | `eu1` |
| `https://<team>.app.eu2.coralogix.com` | `eu2` |
| `https://<team>.app.coralogix.in` | `ap1` |
| `https://<team>.app.coralogixsg.com` | `ap2` |
| `https://<team>.app.ap3.coralogix.com` | `ap3` |

The scheme is optional and a trailing path or query string is ignored, so
`myteam.app.eu2.coralogix.com` and
`https://myteam.app.eu2.coralogix.com/logs?query=foo` both work. API hosts
(`https://api.eu2.coralogix.com`) are recognised too.

If you would rather confirm it yourself before running anything, the
[Coralogix domain](https://coralogix.com/docs/user-guides/account-management/account-settings/coralogix-domain/) page lists every domain against its region and team
hostname.

A URL that doesn't match a known Coralogix domain — a bring-your-own-cloud
deployment, private link, or custom domain — filters down to
`Custom endpoint (BYOC / private link)` instead. Choosing it reuses the URL you
already typed rather than asking for it again, and `cx` reports what it did:

```
Couldn't map that URL to a known region - using it as a custom endpoint: https://api.myenv.example.com
```

Only a URL with no parseable host falls back to typing the endpoint manually.

The same applies outside the prompt: `cx init --url <URL>` and
`cx profiles add <name> --url <URL>` take a browser URL, and `--region`/`CX_REGION`
accept either a region short-name or a full endpoint URL.

### API key

A static Coralogix API key. The key **must be one of the following types** - `cx` uses it as a Bearer token when calling the query APIs, so ingress ("Send-Your-Data") keys will not work:

- **[Team Key](https://coralogix.com/docs/user-guides/account-management/api-keys/api-keys/#team-keys)** - generated in the Coralogix UI under *Data Flow → API Keys → Team Keys*. Scoped to a team; typical choice for shared/CI usage.
- **[Personal Key](https://coralogix.com/docs/user-guides/account-management/api-keys/api-keys/#personal-keys)** - generated in the Coralogix UI under the user menu (top-right) → *Personal Keys*. Scoped to your user account.

The key can be stored either in the profile TOML file (permissions set to `0600` on Unix) or in the OS keyring.

## OS keyring backends

Credentials stored in the OS keyring use the following backends:

| Platform | Backend |
|---|---|
| macOS | Keychain (see [Credentials on macOS](#credentials-on-macos)). |
| Windows | Credential Manager |
| Linux (glibc) | D-Bus Secret Service (GNOME Keyring, KWallet) |
| Linux (musl) | No keyring backend - `file` is the only storage option |

The default install script and release binaries are built for musl on Linux, so
`file` is their only credential-storage option. Keyring support is available
only when building from source against glibc. macOS and Windows default to the
OS store and fall back to file storage if its write fails.

## Managed credential-storage policy

IT can require platform credential-store storage on managed macOS and Windows
devices with their native policy mechanisms. The policy is named
`RequireCredentialStorage`; a true/non-zero value requires OS credential
storage.

| Platform | Policy location | Deployment |
|---|---|---|
| macOS | Managed Preferences domain `com.coralogix.cx` | Deploy a configuration profile through Jamf or another MDM tool with the Boolean key `RequireCredentialStorage = true`. |
| Windows | `HKLM\SOFTWARE\Policies\Coralogix\cx` | Deploy `RequireCredentialStorage` as a non-zero `REG_DWORD` through Group Policy or Intune. |

### Jamf Pro deployment

In Jamf Pro, create a computer configuration profile and add an **Application &
Custom Settings** payload. Set the preference domain to `com.coralogix.cx`,
then paste this preference plist into the custom-settings editor:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
  <key>RequireCredentialStorage</key>
  <true/>
</dict>
</plist>
```

Jamf installs this as a forced Managed Preference. Scope the profile to the
managed Macs where Keychain-only credential storage is required.

`cx` reads the managed preference through the macOS preferences API and the
Windows value through the Registry API. It does not read a policy file, so
users cannot redirect, replace, or bypass the policy through filesystem
permissions. The former `policy.toml` location is not supported. A missing
policy means the device is unmanaged.

When enabled, `cx` stores credentials only in macOS Keychain or Windows
Credential Manager. The interactive setup flow skips the credential-storage
prompt and saves directly to the OS store; `CX_CREDENTIAL_STORAGE=file` is
rejected. Before running any command other than `cx profiles delete`, `cx`
copies the API keys and OAuth tokens it finds in profile files to the OS store,
and removes the plaintext fields only after every write succeeds.

A profile that cannot be read or copied keeps its file unchanged and is skipped
with a warning, so other profiles and the `cx profiles` commands keep working.
A command that uses that profile stops instead of reading its plaintext
credentials. Replace the profile with `cx profiles add <name> --force`, or
remove it with `cx profiles delete <name>`.

An unreadable or malformed credential-storage policy is an error: `cx` stops
instead of falling back to file storage.

### Managed read-only policy

`RequireReadOnly` enables [client-side read-only mode](#read-only-mode) in `cx`
on managed macOS and Windows devices. A user's `read_only = false` setting does
not override it. The policy does not change the credential's permissions or
restrict requests from other clients.

| Platform | Policy location | Value |
|---|---|---|
| macOS | Managed Preferences domain `com.coralogix.cx` | Boolean `RequireReadOnly = true` in a Jamf or other MDM configuration profile |
| Windows | `HKLM\SOFTWARE\Policies\Coralogix\cx` | Non-zero `REG_DWORD` named `RequireReadOnly`, deployed through Group Policy or Intune |

For Jamf, add `<key>RequireReadOnly</key><true/>` to the same
`com.coralogix.cx` custom-settings payload.

`cx` reads the managed preference through the macOS preferences API and the
Windows value through the Registry API. It does not read a policy file, so
users cannot redirect, replace, or bypass the policy through filesystem
permissions. The former `policy.toml` location is not supported. A missing
policy means the device is unmanaged. An invalid `RequireReadOnly` policy
prints a warning and is treated as disabled; it never accidentally enables
read-only mode.

Linux ignores this policy and retains its existing read/write behavior.

## Credentials on macOS

> Note: If you installed cx with Homebrew, Cargo, or Nix, any process running as your user can read your cx credentials without a prompt. To limit access to the Coralogix-signed cx, see [Stronger isolation](#stronger-isolation-optional).

On macOS, `cx` saves new credentials in the Keychain. You can still choose `file`.

`os-store` is preselected, including on a prompt-free run. Windows uses the
same default with Windows Credential Manager; Linux defaults to `file`. Linux
musl builds have no OS store, so `file` is the only option. A profile that
already says `credential_storage = "file"`, or that omits the key, stays
file-based. Upgrading `cx` does not move it. If an OS-store write fails, setup
saves the secret in the profile file instead and prints a warning.

For CI, coding agents, or any setup that must not open the Keychain, set
`CX_CREDENTIAL_STORAGE=file`. It skips the credential-storage prompt and makes
new profiles file-backed on every platform. `file` is the only accepted value;
an unrecognised value prints a warning and is ignored.

Which Keychain path `cx` uses depends on the signature of the binary you are
running, not on a separate setting.

**Homebrew, Cargo, and Nix builds** are compiled without the Coralogix
certificate. Those builds read and write the Keychain through Apple's
`/usr/bin/security` tool. The Keychain trusts that Apple-signed tool, which
does not change when you upgrade `cx`, so you are not asked again after an
upgrade. Any process running as your user can also read those credentials by
invoking the same tool. Very long secrets are saved in the profile file
instead. In a non-interactive session, `cx` waits at most five seconds for
`/usr/bin/security`. When setup is saving credentials, a blocked Keychain
prompt then falls back to the profile file; when reading an existing Keychain
credential, it returns an error instead. For CI and coding agents, prefer
`CX_API_KEY` and `CX_REGION`, or set `CX_CREDENTIAL_STORAGE=file` when a
profile must be created. See [Environment variables](#environment-variables).

### Keychain-blocked macOS sandboxes

Some macOS Seatbelt sandboxes used by coding agents block Keychain. Before
opening Keychain, cx asks Seatbelt whether it may use the
`com.apple.SecurityServer` Keychain service and read and write the login
Keychain database, so it does not display a dialog that an agent cannot answer.
Most coding-agent sandboxes allow reads everywhere but writes only in the
project and temporary folders, which makes Keychain read-only.

- New profiles created in either kind of sandbox use file storage and do not
  offer `os-store`.
- When Keychain is read-only, an existing `os_store` profile can still be
  queried with its stored credentials. An expired OAuth session in it is not
  refreshed, because the new tokens would be written to Keychain; run
  `cx profiles refresh <name>` outside the sandbox.
- When Keychain is denied, an existing `os_store` profile cannot be queried.
- In both, an `os_store` profile cannot be refreshed, reconfigured, deleted,
  or migrated. Run those commands outside the sandbox, or reconfigure the
  profile outside the sandbox with file storage. An API-key override can
  bypass Keychain for query commands, but not for `cx profiles refresh`.
- When an IT policy requires the OS credential store, cx does not move file
  credentials into Keychain in either kind of sandbox, and does not use them.
- For the default profile, set `CX_API_KEY` or pass `--api-key`. When a single
  profile is explicitly selected with `--profile`, pass `--api-key` because
  explicit profile selection deliberately ignores `CX_API_KEY`.
- A single API-key override cannot be used with multiple `--profile` or
  `--label` targets. Each selected profile must be file-backed.

### Move a file profile to the Keychain

`cx init` does not change a profile that already exists. Editing
`credential_storage` in the TOML does not copy the secret into the Keychain.
The next command would look only in the Keychain and fail.

Re-run setup for that profile. On macOS, `os-store` is preselected:

```sh
cx profiles add <name>
```

Confirm reconfigure, then sign in again or paste the API key. `cx` writes the
new secret to the Keychain and leaves it out of the profile file. `--force`
skips the confirmation.

### If macOS keeps asking for your password

An older Homebrew `cx` saved Keychain items with a rule tied to that build, so
each `brew upgrade` asked again.

Upgrade with `brew upgrade cx`.

- If the profile stores the secret in the file (`credential_storage = "file"`, or the key is missing), you are done. `cx` does not open the Keychain for that profile.
- If the profile uses the Keychain (`credential_storage = "os_store"`), upgrading does not rewrite the existing item. The next command may ask once for `/usr/bin/security`. Allow it, and later upgrades do not ask, because the Keychain then trusts that Apple tool rather than a particular `cx` build. When switching between a signed release and Homebrew, Cargo, or another unsigned build, run `cx profiles migrate` to recreate every OS-store profile's secrets through the current installation's Keychain backend. If it reports a failure, run `cx profiles add <name>`, confirm reconfigure, and leave `os-store` selected. `cx init` will not do this.

### Stronger isolation (optional)

Signed builds talk to the Keychain directly. The Keychain entry is tied to the
Coralogix Developer ID signature, so only a `cx` signed with that certificate
can read the secret without a prompt. That is what the install script and the
GitHub release archives install:

```bash
curl -fsSL https://get.coralogix.dev/cli | sh
```

Release archives are listed under [Installation reference](#installation-reference).
The five-second non-interactive timeout applies only to the unsigned
`/usr/bin/security` path. Signed builds use the native Keychain API and may
show the normal first-use approval prompt.

> Note: `brew install coralogix/tap/cx` installs the same Homebrew build as `brew install cx`, so it uses `/usr/bin/security`. For the signed build, use the install script above.

## Global config (`~/.cx/config.toml`)

| Key | Default | Description |
|---|---|---|
| `default_profile` | `"default"` | Profile used when `-p` is not provided |
| `default_output_format` | `"text"` | Output format when `-o` is not provided (`text`, `json`, `toon`; `agents` accepted as a deprecated alias) |
| `max_dataprime_direct_output_size` | `102400` (100 KiB) | Max byte size for non-aggregated DataPrime results in `toon` mode before spilling to a temp file. Set to `-1` to disable |
| `temp_dir` | `"/tmp/"` (OS temp dir on Windows) | Directory for spilled result files |
| `read_only` | `false` | Enable client-side read-only mode for all `cx` invocations (equivalent to always passing `--read-only`) |
| `strict_fields_validation` | `false` | Reject `cx logs`, `cx spans`, and `cx dataprime query` queries that reference fields missing from the schema (equivalent to always passing `--strict-fields-validation`; `--no-strict-fields-validation` overrides it). Off, such queries run and print a `compileWarning` on stderr |
| `no_console_link` | `false` | Suppress "View in Coralogix" console links globally (equivalent to always passing `--no-console-link`) |
| `auto_update_skills` | `true` | After a cx upgrade, refresh the global cx agent skills in the background, pinned to the new version. Only for global cx skills that are older than the new version (installed with `cx skills install --global`, an older cx, or `npx` directly), and only when `npx` is on `PATH`. While an experimental feature is on, also retries its skills when their global install did not finish. `CX_NO_SKILLS_AUTO_UPDATE=1` also turns it off. |
| `experimental` | `[]` | Names of experimental features to turn on. These features may change or be removed. While a feature is off, its commands are hidden and do not run, and `cx` does not install its agent skills. Unknown names are ignored. `CX_EXPERIMENTAL` adds names to this list (comma-separated). |
| `allow_risky_commands` | `true` | Allow write operations under risky commands (`iam`, `archive`). Written when you create your first profile; never prompted. |
| `olly_enabled` | `true` | Enable the Olly AI assistant (every `cx olly` command). Written when you create your first profile; never prompted. Use `cx profiles add --disable-olly` to create it switched off. |

Example:

```toml
default_profile = "default"
default_output_format = "text"
max_dataprime_direct_output_size = 102400
temp_dir = "/tmp/"
read_only = false
strict_fields_validation = false
no_console_link = false
allow_risky_commands = true
olly_enabled = true
```

## Output formats

Choose an output format with `-o` or by setting the profile default.

- `text`-human-readable tables with color. The global default.
- `json`-raw, pretty-printed API responses for scripting. Profiles created by `cx init` default to this.
- `toon`—token-efficient format for AI agents. Large responses automatically spill to a temporary file and the path is returned.

See [TOON output format](toon-output.md) for the `toon` format specification.

## Profile files (`~/.cx/profiles/<name>.toml`)

Each profile stores credentials and endpoint configuration. `credential_storage` selects where secrets live for both auth modes: with `"file"` the API key or OAuth token set is written inline in the TOML (`0600` perms on Unix); with `"os_store"` the secrets live in the OS keyring and the inline fields are absent. A profile that omits the key is read as `"file"`. Where new profiles store the secret is in [Credentials on macOS](#credentials-on-macos).

### Common fields

| Key | Required | Description |
|---|---|---|
| `auth` | No | `"oauth"` or `"api_key"` (default `"api_key"` for backward compatibility) |
| `region` | Yes | Coralogix region identifier or a custom URL (see below) |
| `credential_storage` | No | `"file"` or `"os_store"`. Omitted means `"file"`. See [Credentials on macOS](#credentials-on-macos). |
| `labels` | No | Free-form labels, for example `["production", "eu"]`. The global `--label` flag runs a command against every profile that has one of the given labels (see [Multi-profile fan-out](multi-profile.md)). A legacy `label = "production"` string still loads as a one-item list. New writes use `labels` only. |
| `read_only` | No | `true` blocks writes targeting this profile. Omitted means `false`. A syntactically valid non-Boolean value prints a warning and is treated as `false`. When multiple profiles are selected, read-only profiles are reported as failed while the write continues for the remaining profiles. |
| `console_url` | No | Overrides the web console base URL used to build "View in Coralogix" links. If unset, `cx` resolves it automatically via `GET /identity/whoami` - see [Console links](#console-links). |

### OAuth-specific fields

| Key | When present | Description |
|---|---|---|
| `oauth_client_id` | Custom environments | OAuth client ID. Omitted for known regions (hard-coded in the binary). |
| `oauth_base_url` | Rarely | Overrides the base URL for OpenID discovery. Defaults to `region.api_endpoint()`. |
| `oauth_tokens` | `credential_storage = "file"` | Cached access/refresh/id tokens and expiry. Absent when tokens live in the OS keyring. |

### Example: OAuth profile (known region, file storage)

```toml
auth = "oauth"
credential_storage = "file"
region = "eu2"
labels = ["production", "eu"]

[oauth_tokens]
access_token = "..."
refresh_token = "..."
expiry = 1700000000
```

The token set is rewritten in place each time `cx` refreshes. The file is created with `0600` permissions on Unix.

### Example: OAuth profile (known region, OS keyring)

```toml
auth = "oauth"
credential_storage = "os_store"
region = "eu2"
labels = ["production", "eu"]
```

Tokens live in the OS keyring; nothing sensitive is in this file.

### Example: OAuth profile (custom environment)

```toml
auth = "oauth"
credential_storage = "file"
region = "https://api.myenv.example.com"
oauth_client_id = "abc123-my-client"
labels = ["custom-env"]
```

### Example: API key profile (OS keyring)

```toml
auth = "api_key"
credential_storage = "os_store"
region = "eu1"
labels = ["production", "eu"]
```

Secrets are stored in separate OS-keyring entries scoped to the profile. This
keeps OAuth token sets compatible with Windows Credential Manager's per-entry
size limit.

### Example: API key profile (file, legacy)

```toml
region = "eu1"
api_key = "cxp_your_api_key_here"
labels = ["production", "eu"]
```

Legacy profiles without an `auth` field behave as `auth = "api_key"` automatically.

## Regions

| Region | Endpoint |
|---|---|
| `us1` | `https://api.us1.coralogix.com` |
| `us2` | `https://api.us2.coralogix.com` |
| `us3` | `https://api.us3.coralogix.com` |
| `eu1` | `https://api.eu1.coralogix.com` |
| `eu2` | `https://api.eu2.coralogix.com` |
| `ap1` | `https://api.ap1.coralogix.com` |
| `ap2` | `https://api.ap2.coralogix.com` |
| `ap3` | `https://api.ap3.coralogix.com` |

A fully qualified HTTPS URL can be used as a region value for non-standard environments.

## Console links

After a successful command on entities with a corresponding web console page, `cx` prints a `View in Coralogix: <url>` line to stderr. The console base URL used to build these links is resolved in this order:

1. **`console_url`** in the profile TOML, if set - used as-is (see the field table above). No API call is made when this is set.
2. Otherwise, a **fresh cached `team_url`** in the profile TOML. The first time `cx` resolves a team's console URL (step 3) it writes the result back to the profile file as a machine-managed `cached_console_url` (with a `cached_console_url_at` timestamp), the same way OAuth tokens are cached there. Subsequent invocations reuse it for 7 days, so agents making many sequential calls don't pay a `GET /identity/whoami` round-trip on every command. Env-only invocations (`CX_API_KEY` + `CX_REGION` with no profile file) have nowhere to cache and resolve live each process.
3. Otherwise, `cx` calls `GET /identity/whoami` and uses its `team_url` field verbatim, then caches it per step 2. This is the default on a cold cache - most teams don't need to configure anything to get console links.
4. **No link is printed** if `/identity/whoami` fails, or returns no usable `team_url`.

A failed or unusable `/identity/whoami` response in step 3 never fails the command - it just means no console link, exactly like step 4. When no link can be resolved, `cx` stays silent: no `View in Coralogix` line on stderr, and the command otherwise succeeds normally.

Set `console_url` explicitly in the profile TOML to override this, e.g. for a `Custom` region running a self-hosted console where `/identity/whoami` isn't reachable.

### Disabling console links

The stderr `View in Coralogix` line can be suppressed entirely. This also skips the `/identity/whoami` lookup on a cold cache.

There are three ways to enable it, listed from narrowest to broadest scope:

| Method | Scope | Example |
|---|---|---|
| `--no-console-link` flag | Single invocation | `cx --no-console-link alerts list` |
| `CX_NO_CONSOLE_LINK` env var | Shell session / CI job | `export CX_NO_CONSOLE_LINK=true` |
| `no_console_link = true` in `~/.cx/config.toml` | All invocations | See global config table above |

## Environment variables

Most environment variables override profile file values; `CX_CREDENTIAL_STORAGE`
only controls where new profiles store credentials:

| Variable | Overrides |
|---|---|
| `CX_PROFILE` | `-p` flag / `default_profile` |
| `CX_API_KEY` | `api_key` in profile (also overrides OAuth - sets the bearer token directly) |
| `CX_REGION` | `region` in profile |
| `CX_CREDENTIAL_STORAGE=file` | Setup default only: forces new profiles created by `cx init` or `cx profiles add` to store credentials in the profile file. Useful for headless CI and coding agents that must not access an OS credential store. |
| `CX_HTTP_TIMEOUT` | HTTP request deadline in seconds (equivalent to `--http-timeout`) |
| `CX_READ_ONLY` | `read_only` in global config (accepts `1`, `true`, `yes`, `on`) |
| `CX_EXPERIMENTAL` | Adds to `experimental` in global config (comma-separated feature names) |
| `CX_NO_CONSOLE_LINK` | `no_console_link` in global config (accepts `1`, `true`, `yes`, `on`) |
| `CX_HOME` | Parent directory for cx configuration (`$CX_HOME/.cx`) |

**Precedence order:** CLI flags > environment variables > profile file > global config defaults.

> **Note:** `CX_API_KEY` / `--api-key` always win, even for OAuth profiles. This lets scripts and CI systems inject tokens directly without going through the browser login flow.

> **Env-only mode:** when no profile file exists on disk but both `CX_API_KEY` (or `--api-key`) and `CX_REGION` (or `--region`) are supplied, `cx` runs without a profile file. This is convenient for ephemeral environments (CI runners, containers, ad-hoc scripts) where running `cx profiles add <name>` first would be a paper-cut.

## Request timeouts

Use `--http-timeout <SECONDS>` or `CX_HTTP_TIMEOUT` to set a deadline for every
Coralogix API request, including Olly requests:

```sh
cx --http-timeout 30 alerts list
CX_HTTP_TIMEOUT=30 cx olly artifacts list
```

### Gateway metrics

Each authenticated Coralogix API request identifies `cx` through
`User-Agent: cx-cli/<agent>` and `X-Cx-Sdk-Version: cx-cli-<version>`. When an
agent environment variable is detected, `<agent>` is its lowercased name (for
example, `CURSOR_AGENT` becomes `cursor_agent`); otherwise it is `direct`.
Gateway metrics can use these existing values to identify CLI traffic.

## Read-only mode

Read-only mode is a client-side check. `cx` blocks write commands such as
`create`, `update`, and `delete` before sending the request. Read commands
such as `list`, `get`, and `query` still work if the credential permits them.
This helps prevent accidental writes from agents and automation.

This check does not change the credential's permissions. Another client can
still write if it uses the same credential and that credential permits writes.
For server-side enforcement, use a credential limited to read permissions,
such as an OAuth token from a custom client with
[Read-only access](https://coralogix.com/docs/user-guides/account-management/user-management/oauth-clients/#access-permissions).

Enable the CLI check at any of these scopes:

| Method | Scope | Example |
|---|---|---|
| `--read-only` flag | Single invocation | `cx --read-only alerts list` |
| `CX_READ_ONLY` env var | Shell session / CI job | `export CX_READ_ONLY=true` |
| `read_only = true` in `~/.cx/config.toml` | All invocations | See global config table above |
| `read_only = true` in a profile TOML | Commands targeting that profile | `~/.cx/profiles/production.toml` |
| `RequireReadOnly` administrator policy | Managed device | Enforced despite user configuration |

When a write operation is attempted in read-only mode, `cx` exits with an error:

```
Error: Write operation 'create' is blocked in read-only mode
(--read-only flag, CX_READ_ONLY env var, global or per-profile read_only config, or an administrator policy).
```

This also covers commands that add content or send a real test message:
`cx cases comment`, `cx olly ask`, `cx webhooks test`, `cx integrations test`,
`cx integrations contextual-data test`, and
`cx notifications test connector|destination|preset`.

Local commands (`profiles`, `cleanup`, `completions`) are exempt from read-only enforcement - they manage local configuration and never touch the Coralogix API.

The env var accepts `1`, `true`, `yes`, or `on` (case-insensitive).

## Installation reference

### Pin a CLI version

```bash
CX_VERSION=0.1.0 curl -fsSL https://raw.githubusercontent.com/coralogix/cx-cli/master/install.sh | sh
```

### Cargo

```bash
cargo install coralogix-cli
```

### Pre-built binaries

Download a platform archive from the latest GitHub Release (filenames without a
version always resolve to the current release):

- [macOS Intel](https://github.com/coralogix/cx-cli/releases/latest/download/cx-x86_64-apple-darwin.tar.gz)
- [macOS Apple silicon](https://github.com/coralogix/cx-cli/releases/latest/download/cx-aarch64-apple-darwin.tar.gz)
- [Linux x86_64](https://github.com/coralogix/cx-cli/releases/latest/download/cx-x86_64-unknown-linux-musl.tar.gz)
- [Linux aarch64](https://github.com/coralogix/cx-cli/releases/latest/download/cx-aarch64-unknown-linux-musl.tar.gz)
- [Windows](https://github.com/coralogix/cx-cli/releases/latest/download/cx-x86_64-pc-windows-msvc.zip)
- [SHA-256 checksums](https://github.com/coralogix/cx-cli/releases/latest/download/checksums-sha256.txt)

Every release ships a signature beside the checksum file, so this is the route
to take when a security policy rules out piping a shell script into `sh`. On
Windows, unzip the zip and put `cx.exe` on your `PATH`. Versioned filenames
(`cx-<version>-<target>`) remain on each tagged release for pinning.

<details markdown="1">
<summary>Nix</summary>

```bash
nix run    github:coralogix/cx-cli -- --help     # try without installing
nix profile install github:coralogix/cx-cli      # install into your profile
```

The flake exposes both the `cx` binary and the agent skill bundle:

```nix
{
  inputs.cx-cli.url = "github:coralogix/cx-cli";

  outputs = { self, nixpkgs, cx-cli, ... }: {
    # cx-cli.packages.${system}.default -> the `cx` binary
    # cx-cli.packages.${system}.skills  -> store path with all cx-* skills
  };
}
```

#### Home Manager

Symlink each skill into `~/.claude/skills/` (adjust the target path for other agents):

```nix
# home.nix
{ inputs, pkgs, lib, ... }:
let
  skills = inputs.cx-cli.packages.${pkgs.system}.skills;
in {
  home.packages = [ inputs.cx-cli.packages.${pkgs.system}.default ];

  home.file = lib.mapAttrs'
    (name: _: lib.nameValuePair ".claude/skills/${name}" { source = "${skills}/${name}"; })
    (lib.filterAttrs (_: t: t == "directory") (builtins.readDir skills));
}
```

</details>

<details markdown="1">
<summary>Build from source</summary>

```bash
cargo build --release
cp target/release/cx /usr/local/bin/
```

</details>

## Shell completions

`cx` supports tab-completion for all commands, flags, subcommands, and profile names.

### Managed install (recommended)

Let `cx` install and track a completion script for you. It writes to a standard user-writable location and records the path so `cx completions refresh` can update it later:

```bash
cx completions install zsh
cx completions install bash
cx completions install fish
```

Default paths used by each shell:

| Shell | Default path |
|---|---|
| zsh | `~/.zfunc/_cx` |
| bash | `~/.local/share/bash-completion/completions/cx` |
| fish | `~/.config/fish/completions/cx.fish` |

After installing for **zsh**, add `~/.zfunc` to your `$fpath` if it isn't already there (the install command will tell you):

```bash
# Add to ~/.zshrc:
fpath=(~/.zfunc $fpath)
autoload -Uz compinit && compinit
```

### Refreshing after profile changes

When you add or delete a profile, `cx` will remind you to refresh if you have managed completions. You can run it any time:

```bash
cx completions refresh
```

Only files previously installed by `cx completions install` are updated.

### Profile-name completion

Profile names discovered in `~/.cx/profiles/*.toml` are offered as tab-completion candidates for the `-p`/`--profile` flag and for the `profiles add`, `profiles refresh`, `profiles delete`, and `profiles set-default` subcommands.

When using static completions installed with `cx completions install`, profile names are captured at installation time. After adding or deleting a profile, `cx` will print a reminder to run `cx completions refresh`, which regenerates every file registered in `managed_completions`.

The `managed_completions` field in `~/.cx/config.toml` is updated automatically by `cx completions install` and is read by `cx completions refresh`. Only files recorded here are ever modified by `cx`; files installed by `cx completions generate ... > /path` are not tracked.

For profile names that are always resolved fresh without a manual refresh step, use [dynamic completions](#dynamic-completions-always-fresh-profile-names) instead.

### Manual install

To generate a script yourself and pipe it anywhere:

```bash
cx completions generate zsh > ~/.zfunc/_cx
cx completions generate bash > ~/.local/share/bash-completion/completions/cx
cx completions generate fish > ~/.config/fish/completions/cx.fish
```

### Dynamic completions (always-fresh profile names)

For profile names to update automatically on every Tab press without running `refresh`, source completions dynamically on each shell start. This calls back into `cx` at completion time:

**zsh** - add to `~/.zshrc`:

```bash
source <(COMPLETE=zsh cx)
```

**bash** - add to `~/.bashrc`:

```bash
source <(COMPLETE=bash cx)
```

**fish** - add to `~/.config/fish/config.fish`:

```fish
COMPLETE=fish cx | source
```

<details markdown="1">
<summary><strong>Migrating from cxctl</strong></summary>

`cx` replaces the older Scala-based `cxctl`. If you are looking for documentation on the legacy tool, see the [Coralogix CLI (legacy) docs](https://coralogix.com/docs/developer-portal/infrastructure-as-code/cli/coralogix-cli/). `cx` does not currently cover all legacy surfaces, including LiveTail and account invite flows.

</details>

## OAuth callback ports

The local HTTP callback listener used by the OAuth browser login (`cx init`, or `cx profiles add <name>` on the OAuth path) binds one port from the following fixed allow-list, chosen at random:

```
21783  24861  27654  31847  38129
```

Ensure at least one of these ports is available when signing in.
