//! `glint` — send things to a running Glint daemon from the shell.
//!
//! ```text
//! glint send 42 '{"a":1}' hello          # three core.value events
//! glint send --kind core.log "deployed"   # a log line
//! echo '{"sql":"select 1"}' | glint send --kind sql.query
//! npm run dev 2>&1 | glint pipe --label web
//! glint conformance -- node sdks/js/conformance.mjs
//! glint stats                            # what coding agents did with Glint this week
//! glint install                          # glintd at login + glint() in PHP, Python, Node
//! glint docker                           # the same inside a container (compose snippet)
//! glint report                           # a diagnostics file in ~/Downloads, sent nowhere
//! glint run --timeout 20 -- npx electron . # run hidden, stop it, say what failed
//! glint run -- npm test                  # one run, failing tests and a summary
//! glint tail storage/app.log             # an app's own log: its errors and stacks
//! glint junit build/test-results/*.xml   # JUnit XML
//! ```

mod agents;
mod client;
mod conformance;
mod docker;
mod docker_live;
mod eval;
mod expect;
mod extension;
mod fragile;
mod hook;
mod install;
mod lines;
mod mcp;
mod php_serve;
mod pipe;
mod report;
mod run;
mod send;
mod stack;
mod stats;
mod tail;
mod testrun;

use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use glint_protocol::Level;
use serde_json::json;

use client::Client;
use lines::Base;

#[derive(Parser)]
#[command(name = "glint", version, about = "Send values, logs and program output to Glint")]
struct Cli {
    /// Where glintd listens.
    #[arg(long, global = true, env = "GLINT_URL", default_value = "http://127.0.0.1:23600")]
    url: String,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Send one event per VALUE (or stdin when there is none, or for `-`).
    ///
    /// Values that parse as JSON are sent as JSON; anything else as a string.
    Send {
        /// Values to send.
        values: Vec<String>,
        /// Event kind. core.value, core.log, core.text, core.json, core.html and core.markdown
        /// wrap the value; any other kind takes the JSON value as its payload.
        #[arg(short, long, default_value = "core.value")]
        kind: String,
        /// Level: trace, debug, info, warn, error, fatal.
        #[arg(long, value_parser = parse_level)]
        level: Option<Level>,
        /// Send values as strings, even if they look like JSON.
        #[arg(long)]
        raw: bool,
        /// Input is complete Glint envelopes (JSON object, array or NDJSON).
        #[arg(long, conflicts_with_all = ["kind", "raw", "level"])]
        envelope: bool,
        /// Don't print the ids of stored events.
        #[arg(short, long)]
        quiet: bool,
        #[command(flatten)]
        common: Common,
    },
    /// Forward stdin to Glint line by line, echoing it to stdout.
    ///
    /// Levels are detected from plain text and from JSON log lines (pino, zap, structlog, …);
    /// stack traces are kept together; lines that are Glint envelopes pass through.
    Pipe {
        /// Don't echo input to stdout.
        #[arg(short, long)]
        quiet: bool,
        #[command(flatten)]
        levels: LevelPatterns,
        #[command(flatten)]
        common: Common,
    },
    /// Follow a log file an app writes itself: error records and the stacks under them become
    /// events marked handled. Starts at the end of the file; Ctrl-C stops.
    Tail {
        file: std::path::PathBuf,
        /// Read the file from its start, not only what is added from now on.
        #[arg(long)]
        from_start: bool,
        /// Stop at the end of the file instead of following it.
        #[arg(long)]
        once: bool,
        #[command(flatten)]
        levels: LevelPatterns,
        #[command(flatten)]
        common: Common,
    },
    /// Send the failing tests and a summary from JUnit XML files.
    Junit {
        #[arg(required = true)]
        files: Vec<std::path::PathBuf>,
        #[command(flatten)]
        common: Common,
    },
    /// Forward a coding-agent hook (JSON on stdin) to Glint; always exits 0. It replies with
    /// Glint's news for the agent: recent failures at session start, what failed while a shell
    /// command ran, a file's recent failures, and a Stop guard. Quiet when nothing failed.
    ///
    /// Claude Code, Codex, Gemini CLI, Cursor and GitHub Copilot: `--agent` names the one that runs it, and
    /// `glint hook --agent codex --print-config` prints the settings that install it.
    Hook {
        /// Which agent sent the hook (claude, codex, gemini, cursor, copilot).
        #[arg(long, default_value = "claude", value_parser = ["claude", "claude-code", "codex", "gemini", "gemini-cli", "cursor", "copilot"])]
        agent: String,
        /// Print the agent's hook settings (.claude/settings.json, ~/.codex/hooks.json, the hooks
        /// of ~/.gemini/settings.json, ~/.cursor/hooks.json, ~/.copilot/hooks/hooks.json), then exit.
        #[arg(long)]
        print_config: bool,
    },
    /// Serve MCP on stdio for coding agents, backed by the running glintd.
    ///
    /// Claude Code: `claude mcp add glint -- glint mcp`, or connect over HTTP directly:
    /// `claude mcp add --transport http glint http://127.0.0.1:23600/mcp`.
    Mcp,
    /// Set Glint up on this machine: glintd starts at login, glint() works in every PHP, Python
    /// and Node program with no setup (SDKs stay off when NODE_ENV/APP_ENV=production), and the
    /// coding agents found here (Claude Code, Cursor, VS Code, Windsurf, Gemini CLI, Codex) get
    /// Glint's MCP server; Claude Code also gets the hooks that show its session in Glint.
    Install {
        #[command(flatten)]
        setup: Setup,
    },
    /// Undo `glint install`. Keeps ~/.glint (events and SDK copies).
    Uninstall {
        #[command(flatten)]
        setup: Setup,
    },
    /// glint() and uncaught errors for code in Docker, a dev container or on an SSH machine.
    ///
    /// Writes a copy of the SDKs to ~/.glint/sdk/container and prints what to add to the
    /// service in docker-compose.yml (default), to `docker run` (--run), to devcontainer.json
    /// (--devcontainer), or to an SSH session (--ssh HOST, a reverse tunnel to this glintd).
    /// Run it in the project folder: it names the project after the git repository and maps the
    /// container folder (--app-dir) to this one, so files open in your editor.
    Docker {
        /// Print `docker run` flags.
        #[arg(long, conflicts_with_all = ["devcontainer", "ssh", "live"])]
        run: bool,
        /// Put Glint into this running container now, without recreating it (PHP: Apache
        /// mod_php, php-fpm or CLI): copies the SDK in, adds an ini file, reloads the server.
        #[arg(long, value_name = "CONTAINER", conflicts_with_all = ["devcontainer", "ssh"])]
        live: Option<String>,
        /// With --live: take Glint out of the container again.
        #[arg(long, requires = "live")]
        undo: bool,
        /// With --live: `container path:path here`, comma-separated (default: the container's
        /// bind mounts, so the web root and every mounted plugin or theme map).
        #[arg(long, requires = "live")]
        path_map: Option<String>,
        /// Print a devcontainer.json snippet.
        #[arg(long, conflicts_with = "ssh")]
        devcontainer: bool,
        /// Print the steps for a remote machine reached over SSH.
        #[arg(long, value_name = "HOST")]
        ssh: Option<String>,
        /// Languages to set up: php, python, node (default: what the folder uses).
        #[arg(long, value_delimiter = ',', value_parser = docker::Lang::parse)]
        lang: Vec<docker::Lang>,
        /// Where this folder is in the container or on the remote machine
        /// (default: /var/www/html for PHP, /app otherwise, the workspace in a dev container).
        #[arg(long)]
        app_dir: Option<String>,
        /// The project folder on this machine (default: the current directory).
        #[arg(long)]
        dir: Option<std::path::PathBuf>,
        /// Project name (default: the folder's git repository).
        #[arg(long)]
        project: Option<String>,
    },
    /// PHP's built-in server (`php -S`) that reports to Glint even with a router script.
    ///
    /// Same arguments as `php -S`: `glint php-serve localhost:8000 -t public router.php`. PHP
    /// skips auto_prepend_file for a router script, so a plain `php -S … router.php` records
    /// nothing; this loads Glint first and then hands each request to your router.
    #[command(name = "php-serve")]
    PhpServe {
        /// `php -S` arguments: address, options, router script.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Let phones on Wi-Fi send events (React Native apps on a physical device), or stop that.
    ///
    /// `on` starts a listener on every network of this Mac with a new token, which Metro hands to
    /// the app; it only takes events, each with the token. It lasts until `off` or glintd stops.
    /// USB Android phones need none of this: `adb reverse tcp:23600 tcp:23600`.
    Devices {
        /// on, off or status (default).
        #[arg(default_value = "status", value_parser = ["on", "off", "status"])]
        action: String,
        /// Port for `on`.
        #[arg(long, default_value_t = 23601)]
        port: u16,
    },
    /// Bring the SDK copies in ~/.glint/sdk up to this version (the app runs it after an update).
    #[command(hide = true)]
    SyncSdk,
    /// Glint's Chrome extension: copy it to ~/.glint/extension, print the steps to load it and open the folder.
    Extension {
        /// Do not open the folder in Finder.
        #[arg(long)]
        no_open: bool,
        /// Also print one machine-readable line, `GLINT_JSON:{path, version, did, …}`.
        #[arg(long)]
        json: bool,
    },
    /// Set PHP and Python up again when an upgrade lost glint() (glintd runs it at start).
    #[command(hide = true)]
    Repair {
        /// Also print the result as one machine-readable line, `GLINT_JSON:[…]`.
        #[arg(long)]
        json: bool,
    },
    /// Check that glintd is reachable and glint() is available in each language.
    Doctor {
        /// Also print the result as one machine-readable line, `GLINT_JSON:[…]`.
        #[arg(long)]
        json: bool,
    },
    /// Write a diagnostics file to ~/Downloads and show it in Finder; nothing is sent anywhere.
    ///
    /// It has versions (app, glintd, glint, macOS, arch), `glint doctor`, the last setup.log, the
    /// end of glintd's log, config.toml with secrets removed, whether Glint.app still carries the
    /// download quarantine flag, the login shell's PATH, and the coding agents found.
    Report {
        /// The Glint.app to describe (default: /Applications/Glint.app or ~/Applications/Glint.app).
        #[arg(long)]
        app: Option<std::path::PathBuf>,
        /// Write to this folder instead of ~/Downloads.
        #[arg(long)]
        out: Option<std::path::PathBuf>,
        /// Don't show the file in Finder.
        #[arg(long)]
        no_reveal: bool,
        /// Also print `GLINT_JSON:{"path":…}` (for the window).
        #[arg(long)]
        json: bool,
    },
    /// Run a program hidden for a while and say what failed in it (for coding agents).
    ///
    /// `glint run --timeout 20 -- npx electron .`. The program gets Glint in PHP, Python and Node
    /// with no `glint install` (the variables `glint env` prints) and its own process group; an Electron app in development keeps its windows hidden and unfocused and
    /// uses a temporary userData folder (--show leaves windows alone). At the time limit, on
    /// Ctrl-C or when it exits, everything it started is stopped (only its own processes). Then a
    /// summary of the failures Glint recorded from those processes. Everything goes into one run;
    /// for a test command Glint's runner hooks report each failing test, else the JUnit XML it
    /// wrote or its FAIL lines are read. Exit status: the program's when it failed, else 1 when a
    /// failure was recorded, else 0.
    Run {
        /// Stop the program after this many seconds (0: no limit).
        #[arg(long, default_value_t = 60)]
        timeout: u64,
        /// Show the app's windows (Electron).
        #[arg(long)]
        show: bool,
        /// Don't read the output for test results (JUnit XML, FAIL lines); a terminal program
        /// keeps its terminal.
        #[arg(long)]
        no_parse: bool,
        /// Project name for the events (GLINT_PROJECT); default: the git repository's.
        #[arg(short, long)]
        project: Option<String>,
        /// The program and its arguments, after `--`.
        #[arg(last = true, required = true)]
        command: Vec<String>,
    },
    /// Print the variables that give one shell Glint in PHP, Python and Node, with no install.
    ///
    /// `eval "$(glint env)"` (fish: `glint env | source`). They point at this build's copy of
    /// the SDKs in a cache folder; nothing else on the machine changes. `glint run` sets the same
    /// ones for its command.
    Env {
        /// Shell syntax: zsh, bash or fish (default: from $SHELL).
        #[arg(long, value_parser = ["zsh", "bash", "sh", "fish"])]
        shell: Option<String>,
        /// Project name (GLINT_PROJECT); default: this folder's git repository.
        #[arg(short, long)]
        project: Option<String>,
    },
    /// A test from what programs did: wait for events matching each expectation, fail on errors.
    ///
    /// `glint expect 'label:cart payload.value.total>0' 'label:"order saved"' -- ./checkout.sh`.
    /// Terms (all must hold for one event): label:X, kind:X or kind:sql.*, text:X, has:PATH,
    /// PATH=VALUE (also != > >= < <=, e.g. payload.value.paid=true), count>=N.
    /// Exit 0 PASS, 1 FAIL, 2 could not check.
    Expect {
        /// The expectations, in the order they must be met (see --unordered).
        #[arg(required = true)]
        expect: Vec<String>,
        /// Project to look at; default: this directory's (the git repository's name).
        #[arg(short, long)]
        project: Option<String>,
        /// Look at every project.
        #[arg(long, conflicts_with = "project")]
        all_projects: bool,
        /// The expectations may be met in any order.
        #[arg(long)]
        unordered: bool,
        /// Don't fail when a program error arrives.
        #[arg(long)]
        allow_errors: bool,
        /// Seconds to wait for events still to come.
        #[arg(long, default_value_t = 30)]
        timeout: u64,
        /// Without a command: events of the last N seconds count too.
        #[arg(long, default_value_t = 30)]
        lookback: u64,
        /// A command to run first; only what happens from then on counts.
        #[arg(last = true)]
        command: Vec<String>,
    },
    /// What coding agents did with Glint: who connected, tool calls by tool, hook actions, and
    /// how soon failures reached an agent. Recorded locally by glintd; nothing leaves this machine.
    Stats {
        /// How many days back.
        #[arg(long, default_value_t = 7)]
        days: u32,
        /// Only this project.
        #[arg(short, long)]
        project: Option<String>,
        /// A failure counts as looked at in time when an agent read it within this many minutes.
        #[arg(long, default_value_t = 10)]
        within: u64,
        /// Print glintd's JSON instead.
        #[arg(long)]
        json: bool,
    },
    /// Eval datasets made of recorded LLM calls: list, save, export, and replay them against
    /// another model to see whether it does better.
    Eval {
        #[command(subcommand)]
        cmd: EvalCmd,
    },
    /// Where this project is most likely to break: files ranked by runtime failures Glint
    /// recorded, slow queries, git churn, how many files use them and whether a test mentions
    /// them. Give a file for its weak functions and failing events.
    Fragile {
        /// A file (or folder) of this repository.
        path: Option<String>,
        /// Project to map; default: this directory's (the git repository's name).
        #[arg(short, long)]
        project: Option<String>,
        /// How many files to list.
        #[arg(long, default_value_t = 15)]
        limit: usize,
        /// Print glintd's JSON instead.
        #[arg(long)]
        json: bool,
    },
    /// Check a language SDK against the conformance suite (spec/conformance/).
    ///
    /// Runs the SDK's conformance program three times against an in-memory server: normally,
    /// with Glint unreachable, and with GLINT_ENABLED=0.
    Conformance {
        /// Use this scenarios.json instead of the built-in one.
        #[arg(long)]
        scenarios: Option<String>,
        /// The command that runs the SDK's conformance program.
        #[arg(last = true, required = true)]
        command: Vec<String>,
    },
}

#[derive(Subcommand)]
enum EvalCmd {
    /// Datasets with case counts, or the cases of one dataset.
    List {
        dataset: Option<String>,
        /// Only cases from this project.
        #[arg(short, long)]
        project: Option<String>,
        /// Print JSON instead.
        #[arg(long)]
        json: bool,
    },
    /// Save llm.call events (by id) as cases of DATASET.
    Add {
        dataset: String,
        #[arg(required = true)]
        ids: Vec<String>,
        /// fail: the recorded answer is wrong; pass: it is right.
        #[arg(long, value_parser = ["fail", "pass", "unlabeled"])]
        label: Option<String>,
        /// What is wrong, or what a good answer must do.
        #[arg(long)]
        note: Option<String>,
    },
    /// Write DATASET as JSONL, one case per line (stdout, or a file with -o).
    Export {
        dataset: String,
        #[arg(short, long)]
        out: Option<std::path::PathBuf>,
    },
    /// Remove one case (--id) or the whole dataset.
    Rm {
        dataset: String,
        #[arg(long)]
        id: Option<String>,
    },
    /// Send every case's input to MODEL and compare with what was recorded. Uses your own key
    /// (ANTHROPIC_API_KEY or OPENAI_API_KEY) and costs money; asks first unless --yes. Each answer
    /// is recorded in Glint as an llm.call in a new run, child of the recorded call. Text only:
    /// tool definitions and images are left out.
    Replay {
        dataset: String,
        #[arg(short, long)]
        model: String,
        /// anthropic or openai (any OpenAI-compatible server with --base-url). Default: anthropic
        /// for claude-* models, else openai.
        #[arg(long, value_parser = ["anthropic", "openai"])]
        provider: Option<String>,
        /// API base URL, e.g. http://localhost:11434 for Ollama (no key needed then).
        #[arg(long)]
        base_url: Option<String>,
        /// Only the first N cases.
        #[arg(long)]
        limit: Option<usize>,
        /// max_tokens for every case (default: the recorded one, else 1024).
        #[arg(long)]
        max_tokens: Option<u64>,
        /// Don't ask before sending.
        #[arg(short, long)]
        yes: bool,
    },
}

impl EvalCmd {
    fn into_cmd(self) -> eval::Cmd {
        match self {
            EvalCmd::List { dataset, project, json } => eval::Cmd::List { dataset, project, json },
            EvalCmd::Add { dataset, ids, label, note } => eval::Cmd::Add { dataset, ids, label, note },
            EvalCmd::Export { dataset, out } => eval::Cmd::Export { dataset, out },
            EvalCmd::Rm { dataset, id } => eval::Cmd::Rm { dataset, id },
            EvalCmd::Replay { dataset, model, provider, base_url, limit, max_tokens, yes } => {
                eval::Cmd::Replay(eval::Replay { dataset, model, provider, base_url, limit, max_tokens, yes })
            }
        }
    }
}

#[derive(Args)]
struct Common {
    /// Label shown next to each event (e.g. the service name).
    #[arg(short, long)]
    label: Option<String>,
    /// gray, green, orange, red, blue or purple.
    #[arg(short, long, value_parser = ["gray", "green", "orange", "red", "blue", "purple"])]
    color: Option<String>,
    /// Project name; defaults to the current directory's name.
    #[arg(short, long)]
    project: Option<String>,
    /// Tag, repeatable.
    #[arg(short, long = "tag")]
    tags: Vec<String>,
}

/// For output whose levels Glint cannot tell on its own.
#[derive(Args)]
struct LevelPatterns {
    /// A line matching this regex is an error (as `^\[selftest\] FAIL`).
    #[arg(long, value_name = "REGEX")]
    error_pattern: Option<String>,
    /// A line matching this regex is never an error (as `^\[selftest\] ok`).
    #[arg(long, value_name = "REGEX")]
    ok_pattern: Option<String>,
}

impl LevelPatterns {
    fn get(&self) -> Result<lines::Patterns, String> {
        lines::Patterns::new(self.error_pattern.as_deref(), self.ok_pattern.as_deref())
    }
}

#[derive(Args)]
struct Setup {
    /// Only these parts: service, login, php, python, node, agents (comma-separated).
    #[arg(long, value_delimiter = ',', value_parser = install::Target::parse)]
    only: Vec<install::Target>,
    /// Show what would be done without changing anything.
    #[arg(long)]
    dry_run: bool,
    /// PHP's ini scan directory (default: from `php --ini`).
    #[arg(long)]
    php_ini_dir: Option<std::path::PathBuf>,
    /// Shell profile for PATH and NODE_OPTIONS (default: from $SHELL).
    #[arg(long)]
    shell_profile: Option<std::path::PathBuf>,
    /// Also print the result as one machine-readable line, `GLINT_JSON:[…]` (for the window).
    #[arg(long)]
    json: bool,
}

impl Setup {
    fn args(self, url: &str) -> Result<install::Args, String> {
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from).ok_or("HOME is not set")?;
        let targets = if self.only.is_empty() { install::Target::ALL.to_vec() } else { self.only };
        Ok(install::Args { targets, dry_run: self.dry_run, home, php_ini_dir: self.php_ini_dir, shell_profile: self.shell_profile, url: url.to_owned(), probe: true })
    }
}

/// `glint extension`: the Chrome extension's copy in ~/.glint/extension, made or brought up to
/// date, its path and the steps to load it; the folder opens unless `--no-open`.
fn extension_cmd(no_open: bool, json: bool) -> Result<(), String> {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).ok_or("no HOME")?;
    let synced = install::sync_extension(&home)?;
    let dir = extension::dir(&home);
    let version = extension::installed_version(&home).unwrap_or_default();
    let did = match &synced {
        extension::Synced::Created => "copied".to_owned(),
        extension::Synced::Updated(v) => format!("updated from {v}"),
        extension::Synced::Current(_) => "up to date".to_owned(),
    };
    let opened = !no_open && open_folder(&dir);
    if json {
        let v = serde_json::json!({ "path": dir, "version": version, "did": did, "id": extension::ID, "opened": opened, "steps": extension::STEPS });
        println!("GLINT_JSON:{v}");
        return Ok(());
    }
    println!("Glint's Chrome extension {version} ({did}):\n  {}\n\n{}", dir.display(), extension::STEPS);
    if matches!(synced, extension::Synced::Updated(_)) {
        println!("Already loaded? Press the reload arrow on Glint in chrome://extensions to use the new version.");
    }
    Ok(())
}

/// Shows a folder in the file manager; false when that is not possible.
fn open_folder(dir: &std::path::Path) -> bool {
    let opener = if cfg!(target_os = "macos") { "open" } else if cfg!(windows) { "explorer" } else { "xdg-open" };
    std::process::Command::new(opener).arg(dir).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success() || cfg!(windows))
}

fn devices_cmd(url: &str, action: &str, port: u16) -> Result<(), String> {
    let agent = client::builder().timeout(std::time::Duration::from_secs(5)).build();
    let at = format!("{}/v1/devices", url.trim_end_matches('/'));
    let res = match action {
        "on" => agent.post(&at).send_json(serde_json::json!({ "enabled": true, "port": port })),
        "off" => agent.post(&at).send_json(serde_json::json!({ "enabled": false })),
        _ => agent.get(&at).call(),
    };
    let v: serde_json::Value = match res {
        Ok(r) => r.into_json().map_err(|e| e.to_string())?,
        Err(ureq::Error::Status(_, r)) => return Err(r.into_string().unwrap_or_default()),
        Err(e) => return Err(format!("glintd not reachable at {url} ({e}). Is glintd running?")),
    };
    if v["enabled"].as_bool() == Some(true) {
        let addr = v["address"].as_str().unwrap_or("this Mac's LAN address");
        println!("Phones on this network can send events to {addr}:{} ({} so far).", v["port"], v["accepted"]);
        println!("Each request needs this session's token, which Metro (withGlint) passes to the app; nothing can be read there.");
        println!("Anyone on this network who gets the token (Metro serves it to the app) can add events. Stop with: glint devices off");
    } else {
        println!("Off: glintd listens on this Mac only. Simulators and emulators work anyway; USB Android phones need `adb reverse tcp:23600 tcp:23600`.");
        println!("For a phone on Wi-Fi (an iPhone, or Android without USB): glint devices on");
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn docker_cmd(
    url: &str,
    run: bool,
    devcontainer: bool,
    ssh: Option<String>,
    lang: Vec<docker::Lang>,
    app_dir: Option<String>,
    dir: Option<std::path::PathBuf>,
    project: Option<String>,
) -> Result<(), String> {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).ok_or("HOME is not set")?;
    let dir = match dir {
        Some(d) => d,
        None => std::env::current_dir().map_err(|e| format!("current directory: {e}"))?,
    };
    let dir = dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?;
    let format = match (run, devcontainer, &ssh) {
        (true, _, _) => docker::Format::Run,
        (_, true, _) => docker::Format::Devcontainer,
        (_, _, Some(_)) => docker::Format::Ssh,
        _ => docker::Format::Compose,
    };
    let langs = if lang.is_empty() { docker::detect(&dir) } else { lang };
    let port = url.rsplit(':').next().and_then(|p| p.trim_end_matches('/').parse().ok()).unwrap_or(23600);
    docker::run(&docker::Args { format, langs, dir, app_dir, project, ssh_host: ssh, home, port })
}

fn docker_live_cmd(url: &str, container: String, undo: bool, path_map: Option<String>, dir: Option<std::path::PathBuf>, project: Option<String>, lang: &[docker::Lang]) -> Result<(), String> {
    if lang.iter().any(|l| *l != docker::Lang::Php) {
        return Err("--live sets up PHP only; for Python or Node use `glint docker` and recreate the container".into());
    }
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).ok_or("HOME is not set")?;
    let dir = match dir {
        Some(d) => d,
        None => std::env::current_dir().map_err(|e| format!("current directory: {e}"))?,
    };
    let port = url.rsplit(':').next().and_then(|p| p.trim_end_matches('/').parse().ok()).unwrap_or(23600);
    docker_live::run(&docker_live::Args { container, undo, path_map, project, dir, home, port })
}

fn setup(steps: &[install::Step], dry_run: bool, then: &str, json: bool) -> Result<(), String> {
    if json {
        // One line, behind a marker: a login shell may print its own things around it.
        println!("GLINT_JSON:{}", install::to_json(steps));
    }
    if dry_run {
        println!("(dry run: nothing was changed)");
    }
    if install::print(steps) {
        if !then.is_empty() {
            println!("\n{then}");
        }
        Ok(())
    } else {
        Err("some steps failed (see above)".into())
    }
}

fn parse_level(s: &str) -> Result<Level, String> {
    Level::parse(&s.to_ascii_lowercase()).ok_or_else(|| "expected trace, debug, info, warn, error or fatal".into())
}

fn base(common: Common, via: &str) -> Base {
    let cwd = std::env::current_dir().ok().map(|p| p.display().to_string());
    let mut origin = json!({
        "sdk": concat!("glint-cli/", env!("CARGO_PKG_VERSION")),
        "pid": std::process::id(),
        "via": via,
    });
    if let Some(cwd) = cwd {
        origin["cwd"] = json!(cwd);
    }
    if let Ok(host) = std::env::var("HOSTNAME") {
        origin["host"] = json!(host);
    }
    Base {
        run: format!("{via}-{}", ulid::Ulid::new()),
        project: common.project,
        label: common.label,
        color: common.color,
        tags: common.tags,
        origin,
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let client = Client::new(&cli.url);
    let result = match cli.command {
        Command::Send { values, kind, level, raw, envelope, quiet, common } => {
            let args = send::SendArgs { values, kind, level, raw, envelope, quiet };
            send::run(&args, &base(common, "send"), &client)
        }
        Command::Pipe { quiet, levels, common } => levels.get().and_then(|patterns| pipe::run(&pipe::PipeArgs { quiet, patterns }, &base(common, "pipe"), &client)),
        Command::Mcp => mcp::run(&cli.url),
        Command::Tail { file, from_start, once, levels, mut common } => {
            if common.label.is_none() {
                common.label = file.file_name().map(|n| n.to_string_lossy().into_owned());
            }
            levels.get().and_then(|patterns| tail::run(&tail::Args { file, from_start, once, patterns }, &base(common, "tail"), &client))
        }
        Command::Junit { files, common } => testrun::junit(&files, &base(common, "junit"), &client),
        Command::Hook { agent, print_config } => {
            if print_config {
                let a = hook::adapt::Agent::parse(&agent).unwrap_or(hook::adapt::Agent::Claude);
                println!("{}", hook::config(a, "glint"));
                Ok(())
            } else {
                hook::run(&cli.url, &agent)
            }
        }
        Command::Install { setup: s } => {
            let (dry, json) = (s.dry_run, s.json);
            s.args(&cli.url).and_then(|a| setup(&install::install(&a), dry, "Done. Open a new shell, then try glint(\"hello\") in any PHP, Python or Node program.", json))
        }
        Command::Uninstall { setup: s } => {
            let (dry, json) = (s.dry_run, s.json);
            s.args(&cli.url).and_then(|a| setup(&install::uninstall(&a), dry, "", json))
        }
        Command::Docker { live: Some(container), undo, path_map, dir, project, lang, .. } => docker_live_cmd(&cli.url, container, undo, path_map, dir, project, &lang),
        Command::Docker { run, devcontainer, ssh, lang, app_dir, dir, project, .. } => docker_cmd(&cli.url, run, devcontainer, ssh, lang, app_dir, dir, project),
        Command::Devices { action, port } => devices_cmd(&cli.url, &action, port),
        Command::Extension { no_open, json } => extension_cmd(no_open, json),
        Command::SyncSdk => {
            let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
            // The Chrome extension's copy follows the app too, and is made on the first start.
            match install::sync_extension(&home) {
                Ok(extension::Synced::Created) => eprintln!("glint: Chrome extension copied to ~/.glint/extension"),
                Ok(extension::Synced::Updated(v)) => eprintln!("glint: Chrome extension in ~/.glint/extension updated from {v}"),
                Ok(extension::Synced::Current(_)) => {}
                Err(e) => eprintln!("glint: could not copy the Chrome extension: {e}"),
            }
            return match install::refresh_sdk(&home) {
                Ok(done) if done.is_empty() => ExitCode::SUCCESS,
                Ok(done) => {
                    eprintln!("glint: SDK in ~/.glint/sdk updated to {} ({})", env!("CARGO_PKG_VERSION"), done.join(", "));
                    // A new version may bring more for the agents that already have Glint.
                    let a = install::Args { targets: vec![], dry_run: false, home, php_ini_dir: None, shell_profile: None, url: cli.url.clone(), probe: true };
                    for s in agents::refresh(&a) {
                        match s.result {
                            Ok(d) => eprintln!("glint: {d}"),
                            Err(e) => eprintln!("glint: {e}"),
                        }
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("glint: could not update the SDK: {e}");
                    ExitCode::FAILURE
                }
            };
        }
        Command::Repair { json } => Setup { only: vec![], dry_run: false, php_ini_dir: None, shell_profile: None, json }
            .args(&cli.url)
            .and_then(|a| setup(&install::repair(&a), false, "", json)),
        Command::Doctor { json } => Setup { only: vec![], dry_run: false, php_ini_dir: None, shell_profile: None, json }
            .args(&cli.url)
            .and_then(|a| setup(&install::doctor(&a, &cli.url), false, "", json)),
        Command::Report { app, out, no_reveal, json } => report::run(report::Args { app, out, reveal: !no_reveal, json, url: cli.url.clone() }),
        Command::Expect { expect, project, all_projects, unordered, allow_errors, timeout, lookback, command } => {
            let a = expect::Args { expect, project, all_projects, unordered, allow_errors, timeout, lookback, command };
            return match expect::run(&cli.url, &a) {
                Ok(true) => ExitCode::SUCCESS,
                Ok(false) => ExitCode::from(1),
                Err(e) => {
                    eprintln!("glint: {e}");
                    ExitCode::from(2)
                }
            };
        }
        Command::Stats { days, project, within, json } => stats::run(&cli.url, &stats::Args { days, project, within, json }),
        Command::Eval { cmd } => eval::run(&cli.url, cmd.into_cmd()),
        Command::Fragile { path, project, limit, json } => fragile::run(&cli.url, &fragile::Args { path, project, limit, json }),
        Command::PhpServe { args } => return php_serve::run(&args),
        Command::Env { shell, project } => run::print_env(&cli.url, project, shell.as_deref()),
        Command::Run { timeout, show, no_parse, project, command } => {
            let run = base(Common { label: None, color: None, project: project.clone(), tags: vec![] }, "run");
            return run::run(&cli.url, &run::Args { command, timeout, show, project, no_parse, run });
        }
        Command::Conformance { scenarios, command } => conformance::run(&conformance::Args { command, scenarios }),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("glint: {e}");
            ExitCode::FAILURE
        }
    }
}
