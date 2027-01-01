//! A container's page says plainly what was asked for when it was made (the app's Overview, beside Reach it): its
//! command, its environment, its mounts, its networks and its restart rule; each only when there is something to
//! say. Before this they were only in Inspect's whole view. What looks secret in its environment ([`crate::secrets`]) is
//! hidden until the person asks to see it.

use crate::{Container, secrets};
use doze_os::dotenv::UNSAID;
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

fn env(line: &str) -> Env {
    match line.split_once('=') {
        Some((name, value)) if !secrets::is_setting(name, value) => Env {
            name: UNSAID.to_owned(),
            value: line.to_owned(),
            masked: secrets::MASK.to_owned(),
        },
        Some((name, value)) => Env {
            name: name.to_owned(),
            value: value.to_owned(),
            masked: secrets::masked(name, value),
        },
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
