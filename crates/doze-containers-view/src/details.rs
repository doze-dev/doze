//! A container's page says plainly what was asked for when it was made (the app's Overview, beside Reach it): its
//! command, its environment, its mounts, its networks and its restart rule; each only when there is something to
//! say. Before this they were only in Inspect's whole view. The value of a name that looks secret (a password, a
//! token, a key) and the password in an address (`postgres://app:…@db`) are hidden until the person asks to see them.

use crate::Container;
use doze_runspec::{Mount, NetworkMode, RestartPolicy};

/// One variable of its environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Env {
    /// `POSTGRES_PASSWORD`.
    pub name: String,
    /// Its value as set; for a bare name, what the view says of it instead.
    pub value: String,
    /// What shows while it is hidden: the value with its secret part masked. Equal to `value` when nothing is secret.
    pub masked: String,
}

impl Env {
    /// Whether part of it is hidden until asked.
    #[must_use]
    pub fn secret(&self) -> bool {
        self.masked != self.value
    }
}

/// What a container was asked to be, said plainly.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Details {
    /// The entrypoint and command given (`node server.js`); `None` when the image's own are used.
    pub command: Option<String>,
    /// The environment given at create, in its order.
    pub env: Vec<Env>,
    /// Folders of this Mac and scratch space mounted into it (`~/code/blog → /app`, `tmpfs → /tmp`); the volumes are
    /// Reach it's.
    pub mounts: Vec<String>,
    /// The networks it joins (`blog_default`).
    pub networks: Option<String>,
    /// When it is restarted (`always`, `on failure, at most 5 times`); `None` for never, the default.
    pub restart: Option<String>,
}

/// The mask written in place of what is hidden.
pub const MASK: &str = "••••••••";

/// The parts of a variable's name that say it holds a secret.
const SECRET_PARTS: [&str; 14] = [
    "PASSWORD",
    "PASSWD",
    "PASS",
    "PWD",
    "PASSPHRASE",
    "PAT",
    "JWT",
    "SECRET",
    "TOKEN",
    "KEY",
    "APIKEY",
    "CREDENTIALS",
    "PRIVATE",
    "AUTH",
];

/// How the keys and tokens begin that their makers mark as such.
const SECRET_STARTS: [&str; 14] = [
    "sk_live_",
    "sk_test_",
    "rk_live_",
    "rk_test_",
    "whsec_",
    "sk-",
    "ghp_",
    "gho_",
    "ghs_",
    "github_pat_",
    "glpat-",
    "xoxb-",
    "xoxp-",
    "npm_",
];

/// Whether the variable named `name` looks like it holds a secret: one of its `_`-parts is a secret's word
/// (`DB_PASSWORD`, `GITHUB_TOKEN`, `AWS_SECRET_ACCESS_KEY`), never by a word inside another (`MONKEY`, `PASSAGE`). `PWD`
/// alone is the folder a shell is in; `MYSQL_PWD` is a password.
#[must_use]
pub fn secret_name(name: &str) -> bool {
    if name == "PWD" {
        return false;
    }
    name.to_ascii_uppercase()
        .split(['_', '-', '.'])
        .any(|part| SECRET_PARTS.contains(&part))
}

/// `value` with the password of an address in it masked (`postgres://app:s3cret@db/app` →
/// `postgres://app:••••••••@db/app`); unchanged when it holds none.
fn mask_userinfo(value: &str) -> String {
    let Some(scheme) = value.find("://") else {
        return value.to_owned();
    };
    let rest = value.get(scheme + 3..).unwrap_or_default();
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let auth = rest.get(..auth_end).unwrap_or_default();
    let Some(at) = auth.rfind('@') else {
        return value.to_owned();
    };
    let user = auth.get(..at).unwrap_or_default();
    let Some(colon) = user.find(':') else {
        return value.to_owned();
    };
    let head = value.get(..scheme + 3 + colon + 1).unwrap_or_default();
    let tail = value.get(scheme + 3 + at..).unwrap_or_default();
    format!("{head}{MASK}{tail}")
}

/// Whether `value` is a key or a token by its own looks, whatever its name.
fn secret_value(value: &str) -> bool {
    let signed = value.starts_with("eyJ") && value.split('.').count() == 3;
    signed || SECRET_STARTS.iter().any(|s| value.starts_with(s))
}

/// `value` with what is given in it under a secret's name masked, as a database's settings do
/// (`Server=db;Password=s3cret;Encrypt=no` → `Server=db;Password=••••••••;Encrypt=no`).
fn mask_named(value: &str) -> String {
    let in_name = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.');
    let (mut out, mut rest) = (String::new(), value);
    while let Some((before, after)) = rest.split_once('=') {
        out.push_str(before);
        out.push('=');
        rest = after;
        let name = before.rsplit(|c| !in_name(c)).next().unwrap_or_default();
        if !secret_name(name) && !name.eq_ignore_ascii_case("pwd") {
            continue;
        }
        let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''));
        let end = match quote {
            Some(q) => after.get(1..).and_then(|v| v.find(q)).map(|at| at + 2),
            None => after.find(|c: char| c.is_whitespace() || matches!(c, ';' | '&' | ',')),
        };
        let end = end.unwrap_or(after.len());
        if end > 0 {
            out.push_str(MASK);
        }
        rest = after.get(end..).unwrap_or_default();
    }
    out + rest
}

fn env(line: &str) -> Env {
    match line.split_once('=') {
        Some((name, value)) => {
            let secret = secret_name(name) || secret_value(value);
            let masked = if secret && !value.is_empty() {
                MASK.to_owned()
            } else {
                mask_named(&mask_userinfo(value))
            };
            Env {
                name: name.to_owned(),
                value: value.to_owned(),
                masked,
            }
        }
        None => {
            let said = "taken from the shell that made it".to_owned();
            Env {
                name: line.to_owned(),
                value: said.clone(),
                masked: said,
            }
        }
    }
}

/// A word of a command as a shell would need it typed: quoted when it holds a space or a quote.
fn word(w: &str) -> String {
    if !w.is_empty() && !w.contains([' ', '\t', '"', '\'', '\\', '$']) {
        return w.to_owned();
    }
    format!("'{}'", w.replace('\'', r"'\''"))
}

fn command(c: &Container) -> Option<String> {
    let given = |v: &Option<Vec<String>>| {
        v.as_ref()
            .filter(|v| v.iter().any(|w| !w.is_empty()))
            .cloned()
            .unwrap_or_default()
    };
    let words: Vec<String> = [given(&c.request.entrypoint), given(&c.request.command)]
        .concat()
        .iter()
        .map(|w| word(w))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

fn mounts(c: &Container, home: Option<&str>) -> Vec<String> {
    c.request
        .mounts
        .iter()
        .filter_map(|m| {
            let (from, target, read_only) = match m {
                Mount::Bind {
                    source,
                    target,
                    read_only,
                    ..
                } => (crate::format::tilde(source, home), target, *read_only),
                Mount::Tmpfs {
                    target, read_only, ..
                } => ("scratch space in memory".to_owned(), target, *read_only),
                Mount::Volume { .. } => return None,
            };
            let ro = if read_only { " · read-only" } else { "" };
            Some(format!("{from} → {target}{ro}"))
        })
        .collect()
}

fn networks(c: &Container) -> Option<String> {
    let first = match &c.request.network_mode {
        NetworkMode::Bridge => "the default bridge".to_owned(),
        NetworkMode::Host => "the engine's own (host)".to_owned(),
        NetworkMode::None => "none: loopback alone".to_owned(),
        NetworkMode::Container(other) => format!("{other}'s, shared"),
        NetworkMode::Named(n) => n.clone(),
    };
    let all: Vec<String> = std::iter::once(first)
        .chain(c.request.extra_networks.iter().cloned())
        .collect();
    Some(all.join(", "))
}

fn restart(c: &Container) -> Option<String> {
    match c.request.restart {
        RestartPolicy::No => None,
        RestartPolicy::Always => Some("always".to_owned()),
        RestartPolicy::UnlessStopped => Some("always, unless someone stopped it".to_owned()),
        RestartPolicy::OnFailure { max_retries: 0 } => Some("when it fails".to_owned()),
        RestartPolicy::OnFailure { max_retries: n } => Some(format!(
            "when it fails, at most {}",
            crate::format::count(usize::try_from(n).unwrap_or(usize::MAX), "time", "times")
        )),
    }
}

/// What `c` was asked to be; `home` is the person's home folder, written `~`.
#[must_use]
pub fn details(c: &Container, home: Option<&str>) -> Details {
    Details {
        command: command(c),
        env: c.request.env.iter().map(|l| env(l)).collect(),
        mounts: mounts(c, home),
        networks: networks(c),
        restart: restart(c),
    }
}

#[cfg(test)]
#[path = "details_tests.rs"]
mod tests;
