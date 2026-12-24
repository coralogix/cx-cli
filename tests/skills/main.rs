//! Integration tests for `cx skills install` (FORGE-657).
//!
//! The installer is exercised through a fake `npx` script placed on PATH that
//! records the arguments it receives, so no Node.js or network is required.

use assert_cmd::Command;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::SeqCst);
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("cx_test_skills_{tag}_{pid}_{id}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A `cx` command hermetically sealed off from the developer's real home,
/// project directory, and PATH.
fn cx(home: &Path, path_dir: &Path) -> Command {
    let cwd = home.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let mut cmd = Command::cargo_bin("cx").expect("cx binary should build");
    cmd.env("HOME", home)
        .env("CX_HOME", home)
        .env("PATH", path_dir)
        .env_remove("CX_EXPERIMENTAL")
        .current_dir(cwd);
    cmd
}

/// Install a fake `npx` into `dir` that answers `--version`, serves
/// `project_json` for `skills ls --json` and `global_json` for `skills ls -g
/// --json` (the scope-aware already-installed detection), and records any
/// other invocation's arguments into `args_file`.
#[cfg(unix)]
fn install_fake_npx(dir: &Path, args_file: &Path, project_json: &str, global_json: &str) {
    use std::os::unix::fs::PermissionsExt;
    // Only `echo` (a shell builtin) is usable here: PATH contains nothing but
    // this directory, so external tools like `cat` would not resolve.
    for json in [project_json, global_json] {
        assert!(
            !json.contains('\''),
            "ls json must not contain single quotes"
        );
    }
    let script = format!(
        "#!/bin/sh\n\
         if [ \"$1\" = \"--version\" ]; then echo \"10.0.0\"; exit 0; fi\n\
         if [ \"$2\" = \"skills@1.8.1\" ] && [ \"$3\" = \"ls\" ]; then\n\
           for a in \"$@\"; do\n\
             if [ \"$a\" = \"-g\" ]; then echo '{global_json}'; exit 0; fi\n\
           done\n\
           echo '{project_json}'; exit 0\n\
         fi\n\
         echo \"$@\" > \"{}\"\n",
        args_file.display()
    );
    let npx = dir.join("npx");
    fs::write(&npx, script).unwrap();
    fs::set_permissions(&npx, fs::Permissions::from_mode(0o755)).unwrap();
}

// ── Missing npx ───────────────────────────────────────────────────────────────

#[test]
fn install_without_npx_fails_with_actionable_error() {
    let home = temp_dir("no_npx");
    let empty_path = temp_dir("no_npx_path");
    let output = cx(&home, &empty_path)
        .args(["skills", "install", "--global"])
        .output()
        .expect("failed to run cx");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Node.js") && stderr.contains("npx"),
        "expected actionable Node.js/npx error, stderr: {stderr}"
    );
}

// ── Non-interactive scope resolution ──────────────────────────────────────────

#[cfg(unix)]
#[test]
fn install_without_scope_and_no_tty_fails_naming_the_flags() {
    let home = temp_dir("no_scope");
    let bin = temp_dir("no_scope_bin");
    install_fake_npx(&bin, &bin.join("args.txt"), "[]", "[]");
    let output = cx(&home, &bin)
        .args(["skills", "install"])
        .output()
        .expect("failed to run cx");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--global") && stderr.contains("--local"),
        "expected error naming --global/--local, stderr: {stderr}"
    );
}

// ── Non-interactive install shell-out ─────────────────────────────────────────

/// A fake `npx` that lists nothing installed and appends each install's
/// arguments, after the value of `INSTALL_INTERNAL_SKILLS`, to `args_file`.
#[cfg(unix)]
fn install_appending_fake_npx(dir: &Path, args_file: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let script = format!(
        "#!/bin/sh\n\
         if [ \"$1\" = \"--version\" ]; then echo \"10.0.0\"; exit 0; fi\n\
         if [ \"$3\" = \"ls\" ]; then echo '[]'; exit 0; fi\n\
         echo \"internal=$INSTALL_INTERNAL_SKILLS $@\" >> \"{}\"\n",
        args_file.display()
    );
    let npx = dir.join("npx");
    fs::write(&npx, script).unwrap();
    fs::set_permissions(&npx, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
#[test]
fn install_adds_the_skills_of_experimental_features_that_are_on() {
    let home = temp_dir("experimental");
    let bin = temp_dir("experimental_bin");
    let args_file = bin.join("args.txt");
    install_appending_fake_npx(&bin, &args_file);

    cx(&home, &bin)
        .env("CX_EXPERIMENTAL", "agent-context")
        .args(["skills", "install", "--global", "--agent", "cursor"])
        .assert()
        .success();

    let version = env!("CARGO_PKG_VERSION");
    let recorded = fs::read_to_string(&args_file).unwrap();
    let lines: Vec<&str> = recorded.lines().collect();
    assert_eq!(
        lines,
        [
            format!(
                "internal= -y skills@1.8.1 add coralogix/cx-cli/skills#v{version} --skill * -y -g -a cursor --json"
            ),
            format!(
                "internal=1 -y skills@1.8.1 add coralogix/cx-cli/skills-experimental#v{version} --skill cx-context -y -g -a cursor --json"
            ),
        ]
    );
}

#[cfg(unix)]
#[test]
fn install_global_runs_fully_noninteractive_command() {
    let home = temp_dir("noninteractive_global");
    let bin = temp_dir("noninteractive_global_bin");
    let args_file = bin.join("args.txt");
    install_fake_npx(&bin, &args_file, "[]", "[]");

    cx(&home, &bin)
        .args(["skills", "install", "--global"])
        .assert()
        .success();

    let recorded = fs::read_to_string(&args_file).unwrap();
    assert_eq!(
        recorded.trim(),
        format!(
            "-y skills@1.8.1 add coralogix/cx-cli/skills#v{} --skill * -y -g --json",
            env!("CARGO_PKG_VERSION")
        )
    );
}

#[cfg(unix)]
#[test]
fn install_local_with_agents_passes_them_through() {
    let home = temp_dir("noninteractive_local");
    let bin = temp_dir("noninteractive_local_bin");
    let args_file = bin.join("args.txt");
    install_fake_npx(&bin, &args_file, "[]", "[]");

    cx(&home, &bin)
        .args([
            "skills",
            "install",
            "--local",
            "--agent",
            "claude-code",
            "--agent",
            "cursor",
        ])
        .assert()
        .success();

    let recorded = fs::read_to_string(&args_file).unwrap();
    assert_eq!(
        recorded.trim(),
        format!(
            "-y skills@1.8.1 add coralogix/cx-cli/skills#v{} --skill * -y -a claude-code cursor --json",
            env!("CARGO_PKG_VERSION")
        )
    );
}

// ── Advanced (interactive) walk ───────────────────────────────────────────────

#[cfg(unix)]
#[test]
fn install_interactive_runs_the_raw_installer() {
    let home = temp_dir("advanced");
    let bin = temp_dir("advanced_bin");
    let args_file = bin.join("args.txt");
    install_fake_npx(&bin, &args_file, "[]", "[]");

    cx(&home, &bin)
        .args(["skills", "install", "--interactive"])
        .assert()
        .success();

    let recorded = fs::read_to_string(&args_file).unwrap();
    assert_eq!(
        recorded.trim(),
        format!(
            "skills@1.8.1 add coralogix/cx-cli/skills#v{}",
            env!("CARGO_PKG_VERSION")
        )
    );
}

// ── Already-installed detection (explicit run reinstalls) ─────────────────────

/// Detection asks the installer itself (`skills ls -g --json`); the fake npx
/// reports one cx skill already installed globally.
#[cfg(unix)]
#[test]
fn install_over_existing_skills_notes_the_update() {
    let home = temp_dir("preinstalled");
    let bin = temp_dir("preinstalled_bin");
    let args_file = bin.join("args.txt");
    install_fake_npx(
        &bin,
        &args_file,
        "[]",
        r#"[{"name": "cx-alerts", "path": "/skills/cx-alerts", "scope": "global",
             "agents": ["Claude Code"], "source": "coralogix/cx-cli",
             "sourceUrl": null, "sourceType": "github"}]"#,
    );

    let output = cx(&home, &bin)
        .args(["skills", "install", "--global"])
        .output()
        .expect("failed to run cx");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("already installed") && stdout.contains("cx-alerts"),
        "expected already-installed note naming the skill, stdout: {stdout}"
    );
    // Explicit install still runs the installer (reinstall/update).
    assert!(args_file.exists(), "installer should still have been run");
}

/// Detection is scoped: skills present only globally must not be reported as
/// already-installed for a `--local` install.
#[cfg(unix)]
#[test]
fn install_local_ignores_globally_installed_skills() {
    let home = temp_dir("scoped");
    let bin = temp_dir("scoped_bin");
    let args_file = bin.join("args.txt");
    install_fake_npx(
        &bin,
        &args_file,
        "[]",
        r#"[{"name": "cx-alerts", "source": "coralogix/cx-cli"}]"#,
    );

    let output = cx(&home, &bin)
        .args(["skills", "install", "--local"])
        .output()
        .expect("failed to run cx");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.contains("already installed"),
        "global skills must not count for a local install, stdout: {stdout}"
    );
    assert!(args_file.exists(), "installer should still have been run");
}

// ── Verbose installer output is suppressed for the -y install ─────────────────

/// The non-interactive install captures the installer's verbose TUI and prints
/// a compact summary instead — the banner must not reach the user, but the
/// count and the "review before use" pointer must.
#[cfg(unix)]
#[test]
fn noninteractive_install_hides_installer_output_and_summarizes() {
    use std::os::unix::fs::PermissionsExt;
    let home = temp_dir("summary");
    let bin = temp_dir("summary_bin");

    // A fake npx that spews a banner to stdout on `skills add`, and reports two
    // cx skills installed for `skills ls --json`.
    let ls_json = r#"[{"name":"cx-alerts","source":"coralogix/cx-cli"},
                      {"name":"cx-dashboards","source":"coralogix/cx-cli"}]"#;
    let script = format!(
        "#!/bin/sh\n\
         if [ \"$1\" = \"--version\" ]; then echo \"10.0.0\"; exit 0; fi\n\
         if [ \"$2\" = \"skills@1.8.1\" ] && [ \"$3\" = \"ls\" ]; then echo '{ls_json}'; exit 0; fi\n\
         echo 'BANNER_LINE_SHOULD_BE_HIDDEN'; exit 0\n"
    );
    let npx = bin.join("npx");
    fs::write(&npx, script).unwrap();
    fs::set_permissions(&npx, fs::Permissions::from_mode(0o755)).unwrap();

    let output = cx(&home, &bin)
        .args(["skills", "install", "--global"])
        .output()
        .expect("failed to run cx");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(
        !stdout.contains("BANNER_LINE_SHOULD_BE_HIDDEN"),
        "installer's verbose output must be suppressed, stdout: {stdout}"
    );
    assert!(
        stdout.contains("Installed 2 cx agent skills") && stdout.contains("Browse them at"),
        "expected the compact summary with a skill-listing pointer, stdout: {stdout}"
    );
}

/// On failure, the installer's diagnostics are surfaced (not swallowed).
#[cfg(unix)]
#[test]
fn noninteractive_install_failure_surfaces_installer_stderr() {
    use std::os::unix::fs::PermissionsExt;
    let home = temp_dir("failout");
    let bin = temp_dir("failout_bin");

    let script = "#!/bin/sh\n\
         if [ \"$1\" = \"--version\" ]; then echo \"10.0.0\"; exit 0; fi\n\
         if [ \"$2\" = \"skills@1.8.1\" ] && [ \"$3\" = \"ls\" ]; then echo '[]'; exit 0; fi\n\
         echo 'INSTALLER_BOOM' 1>&2; exit 1\n";
    let npx = bin.join("npx");
    fs::write(&npx, script).unwrap();
    fs::set_permissions(&npx, fs::Permissions::from_mode(0o755)).unwrap();

    let output = cx(&home, &bin)
        .args(["skills", "install", "--global"])
        .output()
        .expect("failed to run cx");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("INSTALLER_BOOM"),
        "installer diagnostics must be surfaced on failure, stderr: {stderr}"
    );
}

/// Node CLIs often report errors on stdout; a failing install must surface
/// those diagnostics too, not just stderr.
#[cfg(unix)]
#[test]
fn noninteractive_install_failure_surfaces_installer_stdout() {
    use std::os::unix::fs::PermissionsExt;
    let home = temp_dir("failout_stdout");
    let bin = temp_dir("failout_stdout_bin");

    let script = "#!/bin/sh\n\
         if [ \"$1\" = \"--version\" ]; then echo \"10.0.0\"; exit 0; fi\n\
         if [ \"$2\" = \"skills@1.8.1\" ] && [ \"$3\" = \"ls\" ]; then echo '[]'; exit 0; fi\n\
         echo 'INSTALLER_STDOUT_BOOM'; exit 1\n";
    let npx = bin.join("npx");
    fs::write(&npx, script).unwrap();
    fs::set_permissions(&npx, fs::Permissions::from_mode(0o755)).unwrap();

    let output = cx(&home, &bin)
        .args(["skills", "install", "--global"])
        .output()
        .expect("failed to run cx");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("INSTALLER_STDOUT_BOOM"),
        "installer stdout diagnostics must be surfaced on failure, stderr: {stderr}"
    );
}

#[cfg(unix)]
#[test]
fn a_skill_that_fails_to_install_is_reported_and_not_recorded() {
    use std::os::unix::fs::PermissionsExt;
    let home = temp_dir("json_failure");
    let bin = temp_dir("json_failure_bin");
    let npx = bin.join("npx");
    let script = r#"#!/bin/sh
case "$*" in *add*) ;; *) echo '[]'; exit 0;; esac
echo '[{"name":"cx-alerts","status":"failed","error":"EACCES: permission denied"}]'; exit 1
"#;
    fs::write(&npx, script).unwrap();
    fs::set_permissions(&npx, fs::Permissions::from_mode(0o755)).unwrap();

    let output = cx(&home, &bin)
        .args(["skills", "install", "--global"])
        .output()
        .expect("failed to run cx");
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let reason = "cx-alerts: EACCES: permission denied";
    assert!(stderr.contains(reason), "{stderr}");
    assert_eq!(recorded_skills_version(&home), None);
}

/// Only the installer's stderr has the valid names.
#[cfg(unix)]
#[test]
fn a_wrong_agent_name_shows_the_valid_ones() {
    use std::os::unix::fs::PermissionsExt;
    let home = temp_dir("wrong_agent");
    let bin = temp_dir("wrong_agent_bin");
    let npx = bin.join("npx");
    let script = r#"#!/bin/sh
case "$*" in *add*) ;; *) echo '[]'; exit 0;; esac
echo "fix: Valid agents: claude-code, cursor" >&2
echo '[{"status":"failed","error":"Invalid agents: claude"}]'; exit 1
"#;
    fs::write(&npx, script).unwrap();
    fs::set_permissions(&npx, fs::Permissions::from_mode(0o755)).unwrap();

    let output = cx(&home, &bin)
        .args(["skills", "install", "--global", "--agent", "claude"])
        .output()
        .expect("failed to run cx");
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Valid agents: claude-code"), "{stderr}");
}

/// Fail-open contract (see `installed_cx_skills`): an old installer without
/// `--json` prints human-formatted text on exit 0, which fails to parse as
/// JSON. That must count as nothing installed and let the install proceed,
/// rather than erroring out.
#[cfg(unix)]
#[test]
fn install_treats_unparseable_ls_output_as_nothing_installed() {
    let home = temp_dir("unparseable_ls");
    let bin = temp_dir("unparseable_ls_bin");
    let args_file = bin.join("args.txt");
    // Realistic old-installer output: a human-formatted table, not JSON.
    let plain = "cx-alerts  global  Claude Code  coralogix/cx-cli";
    install_fake_npx(&bin, &args_file, plain, plain);

    let output = cx(&home, &bin)
        .args(["skills", "install", "--global"])
        .output()
        .expect("failed to run cx");
    assert!(
        output.status.success(),
        "unparseable ls output must fail open, not error the install"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.contains("already installed"),
        "unparseable ls output must count as nothing installed, stdout: {stdout}"
    );
    assert!(args_file.exists(), "installer should still have been run");
}

// ── Flag conflicts ────────────────────────────────────────────────────────────

#[test]
fn global_and_local_conflict() {
    let home = temp_dir("conflict");
    let bin = temp_dir("conflict_bin");
    cx(&home, &bin)
        .args(["skills", "install", "--global", "--local"])
        .assert()
        .failure();
}

// ── Recorded skills version (HEA-62) ──────────────────────────────────────────

/// The `skills_installed_for` value cx saved in `state.json`, if any.
fn recorded_skills_version(home: &Path) -> Option<String> {
    let contents = fs::read_to_string(home.join(".cx").join("state.json")).ok()?;
    let state: serde_json::Value = serde_json::from_str(&contents).ok()?;
    state["skills_installed_for"].as_str().map(str::to_string)
}

#[cfg(unix)]
#[test]
fn global_install_records_the_cx_version() {
    let home = temp_dir("record_global");
    let bin = temp_dir("record_global_bin");
    install_fake_npx(&bin, &bin.join("args.txt"), "[]", "[]");

    cx(&home, &bin)
        .env("CX_NO_UPDATE_NOTIFIER", "1")
        .args(["skills", "install", "--global"])
        .assert()
        .success();

    assert_eq!(
        recorded_skills_version(&home).as_deref(),
        Some(env!("CARGO_PKG_VERSION"))
    );
}

/// Local skills belong to one project, and `--interactive` may be cancelled
/// (the installer still exits 0), so neither marks the skills as current.
#[cfg(unix)]
#[test]
fn local_and_interactive_installs_record_nothing() {
    for flag in ["--local", "--interactive"] {
        let home = temp_dir("record_none");
        let bin = temp_dir("record_none_bin");
        install_fake_npx(&bin, &bin.join("args.txt"), "[]", "[]");

        cx(&home, &bin)
            .env("CX_NO_UPDATE_NOTIFIER", "1")
            .args(["skills", "install", flag])
            .assert()
            .success();

        assert_eq!(recorded_skills_version(&home), None, "{flag}");
    }
}

// ── Release-tag pin, recorded agents, background refresh (HEA-62) ─────────────

/// The `~/.cx/state.json` that cx reads with `CX_HOME=home`.
fn state_path(home: &Path) -> PathBuf {
    home.join(".cx").join("state.json")
}

fn read_state(home: &Path) -> serde_json::Value {
    fs::read_to_string(state_path(home))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Poll for up to 10 s: the background refresh runs in a detached process.
fn wait_for(mut done: impl FnMut() -> bool) -> bool {
    for _ in 0..100 {
        if done() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

/// Install a fake `npx` whose tagged (`#vX.Y.Z`) install fails with
/// `tag_failure` on stdout, and whose untagged install records its arguments
/// into `args_file`.
#[cfg(unix)]
fn install_fake_npx_failing_tag(dir: &Path, args_file: &Path, tag_failure: &str) {
    use std::os::unix::fs::PermissionsExt;
    assert!(!tag_failure.contains('\''), "no single quotes");
    let script = format!(
        "#!/bin/sh\n\
         if [ \"$1\" = \"--version\" ]; then echo \"10.0.0\"; exit 0; fi\n\
         if [ \"$2\" = \"skills@1.8.1\" ] && [ \"$3\" = \"ls\" ]; then echo '[]'; exit 0; fi\n\
         case \"$4\" in *#*) echo '{tag_failure}'; exit 1;; esac\n\
         echo \"$@\" > \"{}\"\n",
        args_file.display()
    );
    let npx = dir.join("npx");
    fs::write(&npx, script).unwrap();
    fs::set_permissions(&npx, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
#[test]
fn install_falls_back_to_default_branch_when_tag_is_missing() {
    let home = temp_dir("tag_fallback");
    let bin = temp_dir("tag_fallback_bin");
    let args_file = bin.join("args.txt");
    // The installer's real output for a tag that does not exist.
    install_fake_npx_failing_tag(
        &bin,
        &args_file,
        "[SKILLS_GIT_CLONE_FAILED] Failed to clone https://github.com/coralogix/cx-cli.git: \
         fatal: Remote branch v0.0.999 not found in upstream origin",
    );

    cx(&home, &bin)
        .args(["skills", "install", "--global"])
        .assert()
        .success();

    let recorded = fs::read_to_string(&args_file).unwrap();
    assert_eq!(
        recorded.trim(),
        "-y skills@1.8.1 add coralogix/cx-cli/skills --skill * -y -g --json"
    );
}

/// A network, auth or installer failure must not install unpinned skills.
#[cfg(unix)]
#[test]
fn install_does_not_fall_back_on_other_tag_failures() {
    let home = temp_dir("tag_no_fallback");
    let bin = temp_dir("tag_no_fallback_bin");
    let args_file = bin.join("args.txt");
    install_fake_npx_failing_tag(
        &bin,
        &args_file,
        "[SKILLS_GIT_CLONE_TIMEOUT] Clone timed out after 60s",
    );

    cx(&home, &bin)
        .args(["skills", "install", "--global"])
        .assert()
        .failure();

    assert!(
        !args_file.exists(),
        "the default-branch install must not run"
    );
    assert_eq!(recorded_skills_version(&home), None);
}

#[cfg(unix)]
#[test]
fn global_install_records_version_and_agents() {
    let home = temp_dir("records_agents");
    let bin = temp_dir("records_agents_bin");
    install_fake_npx(&bin, &bin.join("args.txt"), "[]", "[]");

    cx(&home, &bin)
        .args(["skills", "install", "--global", "--agent", "cursor"])
        .assert()
        .success();

    let state = read_state(&home);
    assert_eq!(state["skills_installed_for"], env!("CARGO_PKG_VERSION"));
    assert_eq!(state["skills_agents"], serde_json::json!(["cursor"]));
}

#[cfg(unix)]
#[test]
fn outdated_global_skills_refresh_in_the_background() {
    let home = temp_dir("auto_refresh");
    let bin = temp_dir("auto_refresh_bin");
    let args_file = bin.join("args.txt");
    install_fake_npx(&bin, &args_file, "[]", "[]");
    fs::create_dir_all(home.join(".cx")).unwrap();
    fs::write(
        state_path(&home),
        r#"{"skills_installed_for":"0.0.1","skills_agents":["cursor"]}"#,
    )
    .unwrap();

    let output = cx(&home, &bin)
        .env_remove("CX_NO_UPDATE_NOTIFIER")
        .env_remove("CX_NO_SKILLS_AUTO_UPDATE")
        .arg("cleanup")
        .output()
        .expect("failed to run cx");
    assert!(output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("refreshing cx agent skills"),
        "stderr: {stderr}"
    );

    // The detached `cx skills auto-refresh` repeats the recorded install,
    // pinned to this version, then records it.
    assert!(
        wait_for(|| read_state(&home)["skills_installed_for"] == env!("CARGO_PKG_VERSION")),
        "refresh never recorded; state: {}",
        read_state(&home)
    );
    let recorded = fs::read_to_string(&args_file).unwrap();
    assert_eq!(
        recorded.trim(),
        format!(
            "-y skills@1.8.1 add coralogix/cx-cli/skills#v{} --skill * -y -g -a cursor --json",
            env!("CARGO_PKG_VERSION")
        )
    );

    // Now current: the next command is silent.
    let output = cx(&home, &bin)
        .env_remove("CX_NO_UPDATE_NOTIFIER")
        .arg("cleanup")
        .output()
        .expect("failed to run cx");
    assert!(
        !String::from_utf8_lossy(&output.stderr).contains("[cx update]"),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A fake `npx` that lists cx-alerts as installed and appends each install to
/// `log`, with `$AI_AGENT` and its last arguments for the experimental skills.
/// Installing cx-context fails while `fail` exists. The lock file has cx-alerts
/// for this version.
#[cfg(unix)]
struct ExperimentalRig {
    home: PathBuf,
    bin: PathBuf,
    fail: PathBuf,
    log: PathBuf,
}

#[cfg(unix)]
impl ExperimentalRig {
    fn new(tag: &str) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let home = temp_dir(tag);
        let bin = temp_dir(&format!("{tag}_bin"));
        let (fail, log) = (bin.join("fail"), bin.join("log"));
        let npx = bin.join("npx");
        let script = format!(
            r#"#!/bin/sh
if [ "$3" = "ls" ]; then echo '[{{"name":"cx-alerts","source":"coralogix/cx-cli"}}]'; exit 0; fi
case "$*" in
*cx-context*) args="$*"; echo "experimental${{AI_AGENT:+ AI_AGENT=$AI_AGENT}} ${{args#* -g }}" >> "{log}"; [ ! -e "{lock}" ] || echo locked > "{log}.lock"; [ ! -e "{fail}_kill" ] || kill -9 $PPID; [ ! -e "{fail}" ];;
*add*) echo published >> "{log}"; [ ! -e "{fail}_spawn" ] || /bin/rm "$0"; [ ! -e "{fail}_published" ];;
esac
"#,
            log = log.display(),
            lock = home.join(".cx/skills-refresh.lock").display(),
            fail = fail.display()
        );
        fs::write(&npx, script).unwrap();
        fs::set_permissions(&npx, fs::Permissions::from_mode(0o755)).unwrap();
        let lock_dir = home.join("state").join("skills");
        fs::create_dir_all(&lock_dir).unwrap();
        let version = env!("CARGO_PKG_VERSION");
        fs::write(
            lock_dir.join(".skill-lock.json"),
            format!(
                r#"{{"version":3,"skills":{{"cx-alerts":{{"source":"coralogix/cx-cli","ref":"v{version}"}}}}}}"#
            ),
        )
        .unwrap();
        fs::create_dir_all(home.join(".cx")).unwrap();
        Self {
            home,
            bin,
            fail,
            log,
        }
    }

    fn run(&self, experimental: &str, args: &[&str]) -> std::process::Output {
        cx(&self.home, &self.bin)
            .env("XDG_STATE_HOME", self.home.join("state"))
            .env("CX_EXPERIMENTAL", experimental)
            .env_remove("AI_AGENT")
            .env_remove("CX_NO_UPDATE_NOTIFIER")
            .env_remove("CX_NO_SKILLS_AUTO_UPDATE")
            .args(args)
            .output()
            .expect("failed to run cx")
    }

    fn assert_installs(&self, expected: &[&str]) {
        let log = fs::read_to_string(&self.log).unwrap();
        assert_eq!(log.lines().collect::<Vec<_>>(), expected);
    }

    fn wait_until_done(&self) {
        let recorded = || {
            let state = read_state(&self.home);
            state["experimental_skills_pending"].is_null()
        };
        assert!(
            wait_for(recorded),
            "the retry never finished; state: {}",
            read_state(&self.home)
        );
    }
}

#[cfg(unix)]
#[test]
fn a_failed_experimental_install_is_retried_without_the_published_skills() {
    let rig = ExperimentalRig::new("experimental_retry");
    fs::write(&rig.fail, "").unwrap();
    let output = rig.run(
        "agent-context",
        &["skills", "install", "--global", "--agent", "cursor"],
    );
    assert!(!output.status.success(), "{output:?}");

    fs::remove_file(&rig.fail).unwrap();
    rig.run("", &["cleanup"]);
    let state = read_state(&rig.home);
    assert!(state["skills_refresh_attempted_for"].is_null(), "{state}");

    let output = rig.run("agent-context", &["cleanup"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("[cx update]"), "{stderr}");
    rig.wait_until_done();
    rig.assert_installs(&[
        "published",
        "experimental -a cursor --json",
        "experimental -a cursor --json",
    ]);
}

#[cfg(unix)]
#[test]
fn an_experimental_install_that_cannot_start_is_pending() {
    let rig = ExperimentalRig::new("experimental_spawn");
    fs::write(rig.bin.join("fail_spawn"), "").unwrap();
    let install = ["skills", "install", "--global", "--agent", "cursor"];
    let output = rig.run("agent-context", &install);
    assert!(!output.status.success(), "{output:?}");
    let state = read_state(&rig.home);
    let pending = serde_json::json!([["cursor"]]);
    assert_eq!(state["experimental_skills_pending"], pending, "{state}");
}

#[cfg(unix)]
#[test]
fn an_install_keeps_the_retries_of_other_agents() {
    let rig = ExperimentalRig::new("experimental_other_agent");
    let install = |agent| {
        let args = ["skills", "install", "--global", "--agent", agent];
        rig.run("agent-context", &args)
    };
    fs::write(&rig.fail, "").unwrap();
    assert!(!install("cursor").status.success());
    assert!(!install("codex").status.success());
    let state = read_state(&rig.home);
    let pending = serde_json::json!([["cursor"], ["codex"]]);
    assert_eq!(state["experimental_skills_pending"], pending, "{state}");

    fs::remove_file(&rig.fail).unwrap();
    assert!(install("codex").status.success());
    rig.run("agent-context", &["cleanup"]);
    rig.wait_until_done();
    rig.assert_installs(&[
        "published",
        "experimental -a cursor --json",
        "published",
        "experimental -a codex --json",
        "published",
        "experimental -a codex --json",
        "experimental -a cursor --json",
    ]);
}

#[cfg(unix)]
#[test]
fn an_upgrade_refreshes_all_agents_while_one_is_pending() {
    let rig = ExperimentalRig::new("experimental_upgrade");
    let state = r#"{"skills_installed_for":"0.0.1","skills_agents":["codex"],"experimental_skills_pending":[["cursor"]]}"#;
    fs::write(state_path(&rig.home), state).unwrap();
    let lock = rig.home.join("state/skills/.skill-lock.json");
    let contents = fs::read_to_string(&lock).unwrap();
    let old = contents.replace(env!("CARGO_PKG_VERSION"), "0.0.1");
    fs::write(&lock, old).unwrap();

    rig.run("agent-context", &["skills", "auto-refresh"]);
    rig.assert_installs(&[
        "published",
        "experimental -a codex --json",
        "experimental -a cursor --json",
    ]);
    let state = read_state(&rig.home);
    assert_eq!(state["skills_installed_for"], env!("CARGO_PKG_VERSION"));
    assert!(state["experimental_skills_pending"].is_null(), "{state}");
}

/// The skills were installed with plain `npx`: cx has no version for them, and
/// the experimental one is old.
#[cfg(unix)]
#[test]
fn an_experimental_install_that_fails_in_init_is_retried_for_its_agents() {
    let rig = ExperimentalRig::new("experimental_init");
    fs::write(state_path(&rig.home), r#"{"skills_agents":["windsurf"]}"#).unwrap();
    let lock = rig.home.join("state/skills/.skill-lock.json");
    let old_skill = r#""skills":{"cx-context":{"source":"coralogix/cx-cli","ref":"v0.0.1"},"#;
    let contents = fs::read_to_string(&lock).unwrap();
    fs::write(&lock, contents.replace(r#""skills":{"#, old_skill)).unwrap();
    fs::write(&rig.fail, "").unwrap();
    let output = rig.run(
        "agent-context",
        &[
            "init",
            "--url",
            "http://127.0.0.1:9",
            "--api-key",
            "k",
            "--global-skills",
            "--agent",
            "cursor",
        ],
    );
    assert!(output.status.success(), "{output:?}");

    // No notice asks to reinstall the published skills.
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("[cx update]"), "{stderr}");

    fs::remove_file(&rig.fail).unwrap();
    rig.run("agent-context", &["cleanup"]);
    rig.wait_until_done();
    rig.assert_installs(&[
        "experimental -a cursor --json",
        "experimental -a windsurf --json",
        "experimental -a cursor --json",
    ]);
}

#[cfg(unix)]
#[test]
fn no_refresh_starts_during_an_install() {
    let rig = ExperimentalRig::new("experimental_running");
    let output = rig.run("agent-context", &["skills", "install", "--global"]);
    assert!(output.status.success(), "{output:?}");
    assert!(rig.log.with_extension("lock").exists());
    let lock = rig.home.join(".cx/skills-refresh.lock");
    assert!(!lock.exists());

    fs::write(
        state_path(&rig.home),
        r#"{"experimental_skills_pending":[[]]}"#,
    )
    .unwrap();
    fs::write(&lock, "").unwrap();
    rig.run("agent-context", &["cleanup"]);
    let state = read_state(&rig.home);
    assert!(state["skills_refresh_attempted_for"].is_null(), "{state}");
}

#[cfg(unix)]
#[test]
fn an_interrupted_experimental_install_is_retried() {
    let rig = ExperimentalRig::new("experimental_interrupted");
    let kill = rig.bin.join("fail_kill");
    fs::write(&kill, "").unwrap();
    let version = env!("CARGO_PKG_VERSION");
    let attempted = format!(
        r#"{{"skills_refresh_attempted_for":"{version}","skills_refresh_attempted_at":"{}"}}"#,
        chrono::Utc::now().to_rfc3339()
    );
    fs::write(state_path(&rig.home), attempted).unwrap();
    let output = rig.run("agent-context", &["skills", "install", "--global"]);
    assert!(!output.status.success(), "{output:?}");

    fs::remove_file(&kill).unwrap();
    fs::remove_file(rig.home.join(".cx/skills-refresh.lock")).unwrap();
    rig.run("agent-context", &["cleanup"]);
    rig.wait_until_done();
    rig.assert_installs(&[
        "published",
        "experimental --json",
        "experimental AI_AGENT=cx --json",
    ]);
}

/// cx-context is updated by the first command that has its feature on.
#[cfg(unix)]
#[test]
fn an_upgrade_with_the_feature_off_leaves_the_experimental_skill_for_later() {
    let rig = ExperimentalRig::new("experimental_upgrade_off");
    let lock = rig.home.join("state/skills/.skill-lock.json");
    let old_skill = r#""skills":{"cx-context":{"source":"coralogix/cx-cli","ref":"v0.0.1"},"#;
    let contents = fs::read_to_string(&lock).unwrap();
    fs::write(&lock, contents.replace(r#""skills":{"#, old_skill)).unwrap();
    rig.run("", &["cleanup"]);
    let state = read_state(&rig.home);
    assert!(state["skills_refresh_attempted_for"].is_null(), "{state}");

    let version = env!("CARGO_PKG_VERSION");
    let contents = fs::read_to_string(&lock).unwrap();
    fs::write(&lock, contents.replace(version, "0.0.1")).unwrap();
    let old_state = r#"{"skills_installed_for":"0.0.1","skills_agents":["codex"]}"#;
    fs::write(state_path(&rig.home), old_state).unwrap();
    rig.run("", &["cleanup"]);
    let saved = || read_state(&rig.home)["experimental_skills_pending"].is_array();
    assert!(wait_for(saved), "{}", read_state(&rig.home));
    let running = rig.home.join(".cx/skills-refresh.lock");
    assert!(wait_for(|| !running.exists()));
    rig.assert_installs(&["published"]);

    rig.run("agent-context", &["cleanup"]);
    rig.wait_until_done();
    rig.assert_installs(&["published", "experimental -a codex --json"]);
}

#[cfg(unix)]
#[test]
fn a_failed_published_refresh_is_retried_with_the_experimental_skills() {
    let rig = ExperimentalRig::new("experimental_after_published");
    fs::write(state_path(&rig.home), r#"{"skills_installed_for":"0.0.1"}"#).unwrap();
    let lock = rig.home.join("state/skills/.skill-lock.json");
    let contents = fs::read_to_string(&lock).unwrap();
    let old = contents.replace(env!("CARGO_PKG_VERSION"), "0.0.1");
    fs::write(&lock, old).unwrap();
    let fail_published = rig.bin.join("fail_published");
    fs::write(&fail_published, "").unwrap();
    rig.run("agent-context", &["skills", "auto-refresh"]);
    rig.assert_installs(&["published"]);

    fs::remove_file(&fail_published).unwrap();
    rig.run("agent-context", &["skills", "auto-refresh"]);
    rig.assert_installs(&["published", "published", "experimental AI_AGENT=cx --json"]);
}

/// The installer marks a skill that failed for only one agent as current.
#[cfg(unix)]
#[test]
fn a_partly_failed_published_refresh_keeps_the_experimental_install() {
    let rig = ExperimentalRig::new("experimental_partial");
    let state = r#"{"skills_installed_for":"0.0.1","skills_agents":["codex"]}"#;
    fs::write(state_path(&rig.home), state).unwrap();
    let lock = rig.home.join("state/skills/.skill-lock.json");
    let current = fs::read_to_string(&lock).unwrap();
    let old = current.replace(env!("CARGO_PKG_VERSION"), "0.0.1");
    fs::write(&lock, old).unwrap();
    let fail_published = rig.bin.join("fail_published");
    fs::write(&fail_published, "").unwrap();
    rig.run("agent-context", &["skills", "auto-refresh"]);

    fs::remove_file(&fail_published).unwrap();
    fs::write(&lock, current).unwrap();
    rig.run("agent-context", &["cleanup"]);
    rig.wait_until_done();
    rig.assert_installs(&["published", "experimental -a codex --json"]);
}

/// The published skills are current, so their local edits stay.
#[cfg(unix)]
#[test]
fn an_old_experimental_skill_is_refreshed_without_the_published_ones() {
    let rig = ExperimentalRig::new("experimental_old");
    fs::write(state_path(&rig.home), r#"{"skills_agents":["codex"]}"#).unwrap();
    let lock = rig.home.join("state/skills/.skill-lock.json");
    let old_skill = r#""skills":{"cx-context":{"source":"coralogix/cx-cli","ref":"v0.0.1"},"#;
    let contents = fs::read_to_string(&lock).unwrap();
    fs::write(&lock, contents.replace(r#""skills":{"#, old_skill)).unwrap();
    rig.run("agent-context", &["skills", "auto-refresh"]);
    rig.assert_installs(&["experimental -a codex --json"]);
}

#[cfg(unix)]
#[test]
fn a_retry_that_covers_an_agent_replaces_its_own_retry() {
    let rig = ExperimentalRig::new("experimental_covered");
    let pending = r#"{"experimental_skills_pending":[["codex","cursor"],["codex"]]}"#;
    fs::write(state_path(&rig.home), pending).unwrap();
    rig.run("agent-context", &["skills", "auto-refresh"]);
    rig.assert_installs(&["experimental -a codex cursor --json"]);
}

/// Else one that hangs would take the time of the others every day.
#[cfg(unix)]
#[test]
fn a_retry_for_the_usual_agents_keeps_its_place() {
    let rig = ExperimentalRig::new("experimental_order");
    let state =
        r#"{"skills_agents":["codex"],"experimental_skills_pending":[["cursor"],["codex"]]}"#;
    fs::write(state_path(&rig.home), state).unwrap();
    let lock = rig.home.join("state/skills/.skill-lock.json");
    let old_skill = r#""skills":{"cx-context":{"source":"coralogix/cx-cli","ref":"v0.0.1"},"#;
    let contents = fs::read_to_string(&lock).unwrap();
    fs::write(&lock, contents.replace(r#""skills":{"#, old_skill)).unwrap();
    rig.run("agent-context", &["skills", "auto-refresh"]);
    rig.assert_installs(&[
        "experimental -a cursor --json",
        "experimental -a codex --json",
    ]);
}

#[cfg(unix)]
#[test]
fn an_upgrade_with_the_feature_off_does_not_delay_a_retry() {
    let rig = ExperimentalRig::new("experimental_off_attempt");
    let version = env!("CARGO_PKG_VERSION");
    let now = chrono::Utc::now().to_rfc3339();
    let state = format!(
        r#"{{"skills_installed_for":"0.0.1","experimental_skills_pending":[["cursor"]],"skills_refresh_attempted_for":"{version}","skills_refresh_attempted_at":"{now}"}}"#
    );
    fs::write(state_path(&rig.home), state).unwrap();
    let lock = rig.home.join("state/skills/.skill-lock.json");
    let contents = fs::read_to_string(&lock).unwrap();
    fs::write(&lock, contents.replace(version, "0.0.1")).unwrap();
    rig.run("", &["skills", "auto-refresh"]);
    rig.assert_installs(&["published"]);
    let state = read_state(&rig.home);
    assert!(state["skills_refresh_attempted_for"].is_null(), "{state}");
}

#[cfg(unix)]
#[test]
fn interactive_install_without_a_terminal_skips_the_experimental_question() {
    let rig = ExperimentalRig::new("experimental_no_tty");
    let output = rig.run("agent-context", &["skills", "install", "--interactive"]);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let skipped = "Skipped the experimental skills (cx-context)";
    assert!(stdout.contains(skipped), "{stdout}");
    rig.assert_installs(&["published"]);
}

/// The user may have declined the skill in an interactive install. An upgrade
/// installs it.
#[cfg(unix)]
#[test]
fn a_missing_experimental_skill_is_not_installed_unasked() {
    let rig = ExperimentalRig::new("experimental_unasked");
    let output = rig.run("agent-context", &["cleanup"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("[cx update]"), "{stderr}");
    let state = read_state(&rig.home);
    assert!(state["skills_refresh_attempted_for"].is_null(), "{state}");
}

#[cfg(unix)]
#[test]
fn auto_refresh_opt_out_keeps_the_notice() {
    let home = temp_dir("auto_refresh_off");
    let bin = temp_dir("auto_refresh_off_bin");
    let args_file = bin.join("args.txt");
    install_fake_npx(&bin, &args_file, "[]", "[]");
    fs::create_dir_all(home.join(".cx")).unwrap();
    fs::write(state_path(&home), r#"{"skills_installed_for":"0.0.1"}"#).unwrap();
    fs::write(
        home.join(".cx").join("config.toml"),
        "auto_update_skills = false\n",
    )
    .unwrap();

    let output = cx(&home, &bin)
        .env_remove("CX_NO_UPDATE_NOTIFIER")
        .env_remove("CX_NO_SKILLS_AUTO_UPDATE")
        .arg("cleanup")
        .output()
        .expect("failed to run cx");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("cx agent skills are older than cx"),
        "stderr: {stderr}"
    );
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(!args_file.exists(), "no install may run when opted out");
}

#[cfg(unix)]
#[test]
fn unrecorded_old_skills_refresh_with_auto_detected_agents() {
    // Skills from an older cx or plain `npx`: no version recorded, and the
    // installer's lock file dates them before this build.
    let home = temp_dir("auto_refresh_unknown");
    let bin = temp_dir("auto_refresh_unknown_bin");
    let args_file = bin.join("args.txt");
    install_fake_npx(&bin, &args_file, "[]", "[]");
    let lock_dir = home.join("state").join("skills");
    fs::create_dir_all(&lock_dir).unwrap();
    fs::write(
        lock_dir.join(".skill-lock.json"),
        r#"{"version":3,"skills":{"cx-alerts":{"source":"coralogix/cx-cli","updatedAt":"2020-01-01T00:00:00.000Z"}}}"#,
    )
    .unwrap();

    let output = cx(&home, &bin)
        .env("XDG_STATE_HOME", home.join("state"))
        .env_remove("CX_NO_UPDATE_NOTIFIER")
        .env_remove("CX_NO_SKILLS_AUTO_UPDATE")
        .arg("cleanup")
        .output()
        .expect("failed to run cx");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("refreshing cx agent skills"),
        "stderr: {stderr}"
    );

    // No recorded agents: the installer auto-detects them (no `-a`).
    assert!(
        wait_for(|| read_state(&home)["skills_installed_for"] == env!("CARGO_PKG_VERSION")),
        "refresh never recorded; state: {}",
        read_state(&home)
    );
    let recorded = fs::read_to_string(&args_file).unwrap();
    assert_eq!(
        recorded.trim(),
        format!(
            "-y skills@1.8.1 add coralogix/cx-cli/skills#v{} --skill * -y -g --json",
            env!("CARGO_PKG_VERSION")
        )
    );
}

/// Skills installed with plain `npx` leave no `~/.cx`; the refresh must still
/// take its lock and run instead of quietly exiting.
#[cfg(unix)]
#[test]
fn auto_refresh_runs_without_a_cx_config_dir() {
    let home = temp_dir("refresh_no_cx_dir");
    let bin = temp_dir("refresh_no_cx_dir_bin");
    let args_file = bin.join("args.txt");
    install_fake_npx(&bin, &args_file, "[]", "[]");
    assert!(!home.join(".cx").exists());

    cx(&home, &bin)
        .env("CX_NO_UPDATE_NOTIFIER", "1")
        .args(["skills", "auto-refresh"])
        .assert()
        .success();

    assert!(args_file.exists(), "the refresh install must run");
    assert!(
        !home.join(".cx").join("skills-refresh.lock").exists(),
        "the lock is released after the run"
    );
}
