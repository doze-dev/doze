//! The person's `PATH` when nobody handed doze one. A Mac app started at login, from the Finder or the Dock gets
//! launchd's `/usr/bin:/bin:/usr/sbin:/sbin`, and so does every stack daemon it starts and every app and task that
//! daemon runs: `go run ./cmd/api` then fails with "go: command not found" although a terminal finds `go`. As VS Code
//! does ("resolve shell environment"), doze asks the person's login shell once, with a time limit and no terminal, and
//! gives what it runs that shell's `PATH` and the variables tool managers set (proto, mise, asdf, nvm, Go, Cargo, …).
//!
//! - Started from a terminal (its `PATH` is more than the system's folders): nothing is added; the terminal's wins.
//! - The shell answers: its `PATH` first, then any of doze's own folders it lacks; the tool-manager variables doze's own
//!   environment does not already hold.
//! - The shell is slow ([`LIMIT`]), prints no answer, or cannot start: a fallback `PATH` of the folders installers use
//!   (Homebrew, proto, Cargo, mise, asdf, …) that exist, and the doctor says so.
//!
//! A variable a block sets in `doze.hcl` (`env`, `env_file`) always wins over these (`doze_engine::process::
//! with_extra`). The shell runs with [`RESOLVING_ENV`] set, so a startup file can skip slow work, and a doze started
//! from inside it never asks again.

mod ask;
#[cfg(test)]
mod tests;

use doze_order::Keyed;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

pub use ask::{ask, login_shell};

/// Set for the shell doze asks (as VS Code's `VSCODE_RESOLVING_ENVIRONMENT`): a startup file can test it, and a doze
/// started from that shell never asks in turn.
pub const RESOLVING_ENV: &str = "DOZE_RESOLVING_SHELL_ENV";

/// How the app's answer is passed to the `doze` commands it runs (`ok: …` or `warn: …`), so `doze doctor` reports
/// what the app found without asking the shell again.
pub const NOTE_ENV: &str = "DOZE_SHELL_ENV";

/// How long the login shell has to answer.
pub const LIMIT: Duration = Duration::from_secs(3);

/// The folders launchd and a bare system give: a `PATH` of these alone is not a person's.
const SYSTEM: [&str; 6] = [
    "/usr/bin",
    "/bin",
    "/usr/sbin",
    "/sbin",
    "/usr/local/bin",
    "/usr/local/sbin",
];

/// Variables tool managers and language installs set, taken from the shell besides `PATH`.
const TAKEN: [&str; 24] = [
    "PROTO_HOME",
    "MISE_DATA_DIR",
    "MISE_CONFIG_DIR",
    "MISE_SHELL",
    "ASDF_DIR",
    "ASDF_DATA_DIR",
    "NVM_DIR",
    "NVM_BIN",
    "GOPATH",
    "GOROOT",
    "GOBIN",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "PYENV_ROOT",
    "RBENV_ROOT",
    "NODENV_ROOT",
    "VOLTA_HOME",
    "BUN_INSTALL",
    "PNPM_HOME",
    "DENO_INSTALL",
    "JAVA_HOME",
    "SDKMAN_DIR",
    "HOMEBREW_PREFIX",
    "LANG",
];

/// Prefixes of the same: every `MISE_…`, `ASDF_…` and `PROTO_…` the shell has.
const TAKEN_PREFIX: [&str; 3] = ["MISE_", "ASDF_", "PROTO_"];

/// Where installers put programs, under the home folder or not: the fallback `PATH`, the ones that exist, in order.
const FALLBACK: [&str; 14] = [
    "~/.proto/shims",
    "~/.proto/bin",
    "~/.local/share/mise/shims",
    "~/.asdf/shims",
    "~/.volta/bin",
    "~/.bun/bin",
    "~/.cargo/bin",
    "~/go/bin",
    "~/.local/bin",
    "/opt/homebrew/bin",
    "/opt/homebrew/sbin",
    "/usr/local/go/bin",
    "/usr/local/bin",
    "/usr/local/sbin",
];

/// Why the shell gave no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// It did not answer within the limit (a slow or waiting startup file).
    Slow(Duration),
    /// It ended without printing doze's answer: its output was something else (a banner, an error).
    NoAnswer,
    /// Its answer had no `PATH`.
    NoPath,
    /// It could not be started.
    Start(String),
}

impl std::fmt::Display for Why {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Why::Slow(d) => write!(f, "it did not answer within {} s", d.as_secs_f32()),
            Why::NoAnswer => f.write_str("it ended without printing its environment"),
            Why::NoPath => f.write_str("its environment had no PATH"),
            Why::Start(e) => write!(f, "it could not be started ({e})"),
        }
    }
}

/// What doze gives the processes it starts, and where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// doze already has a person's `PATH` (a terminal started it), or is running inside the shell being asked:
    /// nothing is added.
    Inherited,
    /// The login shell's.
    Shell {
        shell: PathBuf,
        vars: BTreeMap<String, String>,
    },
    /// The shell gave no answer: a fallback `PATH`.
    Fallback {
        shell: PathBuf,
        why: Why,
        vars: BTreeMap<String, String>,
    },
}

impl Found {
    /// The variables to add to what doze starts (none when it inherited a person's).
    pub fn vars(&self) -> &BTreeMap<String, String> {
        static NONE: BTreeMap<String, String> = BTreeMap::new();
        match self {
            Found::Inherited => &NONE,
            Found::Shell { vars, .. } | Found::Fallback { vars, .. } => vars,
        }
    }

    /// Whether what doze starts gets the person's `PATH` (not the fallback).
    pub fn ok(&self) -> bool {
        !matches!(self, Found::Fallback { .. })
    }

    /// One line for a person: where the `PATH` came from, or why it is the fallback.
    pub fn said(&self) -> String {
        match self {
            Found::Inherited => "doze was started with your PATH (from a terminal)".into(),
            Found::Shell { shell, vars } => format!(
                "from your login shell ({}): {} folders on PATH",
                shell.display(),
                vars.get("PATH").map_or(0, |p| p.split(':').count())
            ),
            Found::Fallback { shell, why, .. } => format!(
                "your login shell ({}) was asked for its PATH and {why}, so apps started from the Doze app get a \
                 fallback PATH (Homebrew, proto, Cargo, …); keep its startup files quick and quiet without a terminal \
                 (they see {RESOLVING_ENV}=1), or start stacks from a terminal",
                shell.display()
            ),
        }
    }

    /// The line passed to the `doze` commands the app runs ([`NOTE_ENV`]).
    pub fn note(&self) -> String {
        let state = if self.ok() { "ok" } else { "warn" };
        format!("{state}: {}", self.said())
    }
}

/// What doze's own environment holds, as [`decide`] reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Own {
    pub path: Option<String>,
    /// [`RESOLVING_ENV`] is set: this doze runs inside the shell being asked.
    pub resolving: bool,
    pub home: Option<PathBuf>,
    /// doze's own values of the variables the shell's would replace.
    pub vars: BTreeMap<String, String>,
}

impl Own {
    /// This process's.
    pub fn now() -> Own {
        Own {
            path: std::env::var("PATH").ok(),
            resolving: std::env::var_os(RESOLVING_ENV).is_some(),
            home: std::env::var_os("HOME").map(PathBuf::from),
            vars: std::env::vars().filter(|(k, _)| taken(k)).keyed(),
        }
    }
}

/// Whether `path` is only the system's folders (launchd's, or none at all): not a person's. Never on Windows, where a
/// desktop app gets the person's `PATH`.
pub fn minimal(path: Option<&str>) -> bool {
    if cfg!(windows) {
        return false;
    }
    path.unwrap_or_default()
        .split(':')
        .all(|d| d.is_empty() || SYSTEM.contains(&d.trim_end_matches('/')))
}

/// Whether the shell's `key` is one doze takes.
pub fn taken(key: &str) -> bool {
    TAKEN.contains(&key) || TAKEN_PREFIX.iter().any(|p| key.starts_with(p))
}

/// The state table: `force` asks the shell even when doze has a person's `PATH` (doctor's look); `ask` is the shell's
/// answer (its whole environment), asked at most once.
pub fn decide(
    own: &Own,
    force: bool,
    shell: &Path,
    ask: impl FnOnce() -> Result<BTreeMap<String, String>, Why>,
) -> Found {
    if own.resolving || (!force && !minimal(own.path.as_deref())) {
        return Found::Inherited;
    }
    let own_path = own.path.as_deref().unwrap_or_default();
    let shell = shell.to_path_buf();
    match ask().and_then(|env| match env.get("PATH") {
        Some(p) if !p.trim().is_empty() => Ok(env),
        _ => Err(Why::NoPath),
    }) {
        Ok(env) => {
            let path = merge_path(env.get("PATH").map_or("", String::as_str), own_path);
            let mut vars: BTreeMap<String, String> = env
                .into_iter()
                .filter(|(k, v)| taken(k) && own.vars.get(k) != Some(v))
                .keyed();
            vars.insert("PATH".into(), path);
            Found::Shell { shell, vars }
        }
        Err(why) => {
            let path = fallback_path(own_path, own.home.as_deref(), |p| p.is_dir());
            let vars = BTreeMap::from([("PATH".to_owned(), path)]);
            Found::Fallback { shell, why, vars }
        }
    }
}

/// `first`'s folders, then those of `then` it lacks; each once, empty ones dropped. Merging again changes nothing.
pub fn merge_path(first: &str, then: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for d in first.split(':').chain(then.split(':')) {
        if !d.is_empty() && !out.contains(&d) {
            out.push(d);
        }
    }
    out.join(":")
}

/// The installers' folders that `exists` says are there, ahead of doze's own `PATH` (launchd's, when it is empty).
pub fn fallback_path(own: &str, home: Option<&Path>, exists: impl Fn(&Path) -> bool) -> String {
    let found: Vec<String> = FALLBACK
        .iter()
        .filter_map(|d| match d.strip_prefix("~/") {
            Some(rest) => home.map(|h| h.join(rest)),
            None => Some(PathBuf::from(d)),
        })
        .filter(|p| exists(p))
        .map(|p| p.display().to_string())
        .collect();
    let own = if own.is_empty() {
        "/usr/bin:/bin:/usr/sbin:/sbin"
    } else {
        own
    };
    merge_path(&found.join(":"), own)
}

/// What this process gives the processes it starts, worked out once for its life (the app's, a daemon's): a restart
/// asks again.
pub fn once() -> &'static Found {
    ONCE.get_or_init(|| look(false))
}

static ONCE: OnceLock<Found> = OnceLock::new();

/// What belongs to the shell that was asked, or to this doze, and not to the person's environment.
const NOT_THEIRS: [&str; 9] = [
    "PWD",
    "OLDPWD",
    "SHLVL",
    "_",
    RESOLVING_ENV,
    NOTE_ENV,
    // The one this process was started for counts.
    "DOZE_HOME",
    // What keeps a test from the machine is never a shell's to say.
    crate::guard::UNDER_TEST,
    crate::guard::REAL_MACHINE,
];

/// The whole environment of the person's login shell, for what is started as if they had done it in a terminal, and why it
/// could not be had: then only the fallback `PATH` is in it. The values may be secrets: they go to a process and nowhere
/// else.
pub struct Whole {
    pub vars: BTreeMap<String, String>,
    pub why: Option<String>,
}

/// Its values are never printed.
impl std::fmt::Debug for Whole {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Whole")
            .field("vars", &self.vars.len())
            .field("why", &self.why)
            .finish()
    }
}

/// Asks the login shell for all it has, whatever this process was started with, and waits for `limit` at most.
pub fn whole(limit: Duration) -> Whole {
    let shell = login_shell();
    let has = |name: &str| std::env::var_os(name).is_some();
    whole_of((&Own::now(), &has), &shell, || ask(&shell, limit))
}

/// `has`: whether this process has a variable of that name. One of doze's own that it was started with counts before the
/// shell's: it says where and how this very run works.
fn whole_of(
    (own, has): (&Own, &dyn Fn(&str) -> bool),
    shell: &Path,
    ask: impl FnOnce() -> Result<BTreeMap<String, String>, Why>,
) -> Whole {
    let mut all = BTreeMap::new();
    let found = decide(own, true, shell, || {
        let env = ask()?;
        all.clone_from(&env);
        Ok(env)
    });
    all.retain(|k, _| {
        let doze_has = k.starts_with("DOZE_") && has(k);
        !NOT_THEIRS.contains(&k.as_str()) && !doze_has
    });
    let why = match &found {
        Found::Fallback { shell, why, .. } => {
            all.clear();
            Some(format!("the login shell {}: {why}", shell.display()))
        }
        _ => None,
    };
    all.extend(found.vars().clone());
    Whole { vars: all, why }
}

/// Asks now: with `force`, even when this process has a person's `PATH` (what the Doze app would get).
pub fn look(force: bool) -> Found {
    let own = Own::now();
    let shell = login_shell();
    decide(&own, force, &shell, || ask(&shell, LIMIT))
}

/// Gives a `doze` command this process runs what [`once`] found, and [`NOTE_ENV`] for `doze doctor` to report: the
/// app's stack actions, doctor and setup runs. The daemon such a command starts then has a person's `PATH` and asks
/// no shell of its own.
pub fn give(cmd: &mut std::process::Command) -> &mut std::process::Command {
    let found = once();
    cmd.envs(found.vars()).env(NOTE_ENV, found.note())
}

/// What [`once`] found, if it has finished: for a page that must not wait on the shell.
pub fn known() -> Option<&'static Found> {
    ONCE.get()
}
