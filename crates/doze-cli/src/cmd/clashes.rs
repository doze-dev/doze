//! `doze doctor`'s port clashes: every stack this machine knows, read from its doze.hcl, and the 127.0.0.1 ports two of
//! them fix. Such a port goes to whichever stack starts first, and the other's start fails ("address already in use";
//! market's mailpit after a restart brought post up first). Only fixed ports count, as docs/containers/addresses.md
//! says a stack takes them: an app's or a service's `port`, a container's `host_port`, any block's `port` with names off,
//! a loopback `listen`, and a `console` on 127.0.0.1 (a program told to serve there).

use crate::config::Loader;
use crate::project::Project;
use doze_config::{Config, Spec};
use doze_doctor::{Check, State};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// One 127.0.0.1 port a stack's doze.hcl fixes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Claim {
    pub stack: String,
    pub block: String,
    pub port: u16,
    /// What in the block fixes it: `host_port = 8025`, `console = "http://127.0.0.1:8025"`.
    pub why: String,
}

/// The doctor's lines: one per clashing port, or one saying there is none. Nothing when no stack is known.
pub(crate) fn checks(home: &Path) -> Vec<Check> {
    let mut configs: Vec<PathBuf> = doze_projects::list(home)
        .into_iter()
        .map(|p| PathBuf::from(p.config))
        .filter(|c| c.is_file())
        .collect();
    configs.sort();
    configs.dedup();
    if configs.is_empty() {
        return Vec::new();
    }
    let (mut claims, mut unread) = (Vec::new(), 0);
    for config in &configs {
        match read(config) {
            Some(cfg) => claims.extend(fixed(&cfg)),
            None => unread += 1,
        }
    }
    said(&claims, configs.len() - unread, unread)
}

fn read(config: &Path) -> Option<Config> {
    let dir = config.parent()?.to_path_buf();
    let p = Project {
        config: config.to_path_buf(),
        dir: dir.clone(),
        source: None,
    };
    Loader::process(&dir).shape(&p).ok()
}

/// The 127.0.0.1 ports `cfg` fixes.
pub(crate) fn fixed(cfg: &Config) -> Vec<Claim> {
    let stack = cfg.stack();
    let names = cfg.defaults.names;
    let mut out = Vec::new();
    let mut claim = |block: &str, port: u16, why: String| {
        if port > 0 {
            out.push(Claim {
                stack: stack.clone(),
                block: block.to_owned(),
                port,
                why,
            });
        }
    };
    for i in &cfg.instances {
        if let Some(port) = loopback_port(&i.listen) {
            claim(&i.name, port, format!("listen = \"{}\"", i.listen));
            continue;
        }
        match &i.spec {
            Spec::Command(c) => {
                if !c.task {
                    claim(&i.name, i.port, format!("port = {}", i.port));
                }
                if let Some(port) = loopback_port(&c.console) {
                    claim(&i.name, port, format!("console = \"{}\"", c.console));
                }
            }
            Spec::Container(c) if c.host_port => {
                claim(&i.name, i.port, format!("host_port = {}", i.port));
            }
            _ if !names => claim(&i.name, i.port, format!("port = {} (names off)", i.port)),
            _ => {}
        }
    }
    out
}

/// The port of a `http://127.0.0.1:8025/…`, `localhost:3000` or `[::1]:5432` address; `None` for any other host.
pub(crate) fn loopback_port(addr: &str) -> Option<u16> {
    let rest = addr.split_once("://").map_or(addr, |(_, r)| r);
    let host_port = rest.split(['/', '?', '#']).next()?;
    let (host, port) = host_port.rsplit_once(':')?;
    let local = matches!(host, "127.0.0.1" | "localhost" | "[::1]");
    local
        .then(|| port.parse().ok())
        .flatten()
        .filter(|p| *p > 0)
}

/// The lines for `claims` from `read` stacks (`unread` could not be read).
pub(crate) fn said(claims: &[Claim], read: usize, unread: usize) -> Vec<Check> {
    let mut by_port: BTreeMap<u16, Vec<&Claim>> = BTreeMap::new();
    for c in claims {
        by_port.entry(c.port).or_default().push(c);
    }
    let mut out: Vec<Check> = by_port
        .into_iter()
        .filter(|(_, cs)| {
            cs.iter()
                .any(|c| c.stack != cs.first().map_or("", |f| f.stack.as_str()))
        })
        .map(|(port, cs)| clash(port, &cs))
        .collect();
    if out.is_empty() {
        let mut detail = format!(
            "no two stacks fix the same 127.0.0.1 port ({read} {} read)",
            if read == 1 { "stack" } else { "stacks" }
        );
        if unread > 0 {
            detail.push_str(&format!("; {unread} could not be read"));
        }
        out.push(Check::new("ports", State::Ok, detail));
    }
    out
}

fn clash(port: u16, cs: &[&Claim]) -> Check {
    let who: Vec<String> = cs
        .iter()
        .map(|c| format!("{}'s {} ({})", c.stack, c.block, c.why))
        .collect();
    let detail = format!(
        "{} {} fix 127.0.0.1:{port}: whichever stack starts second cannot listen there",
        join(&who),
        if who.len() == 2 { "both" } else { "all" }
    );
    Check::new(format!("ports: 127.0.0.1:{port}"), State::Warn, detail)
        .action("give one of them another port in its doze.hcl (a container needs no host_port with names on)")
}

fn join(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

#[cfg(test)]
#[path = "clashes_tests.rs"]
mod tests;
