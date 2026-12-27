//! `doze doctor`'s port clashes: every stack this machine knows, read from its doze.hcl, and the 127.0.0.1 ports two of
//! them fix. Such a port goes to whichever stack starts first, and the other's start fails ("address already in use";
//! market's mailpit after a restart brought post up first). Only fixed ports count, as docs/containers/addresses.md
//! says a stack takes them (doze-config's `ports`).

use crate::config::Loader;
use crate::project::Project;
use doze_config::Config;
use doze_doctor::{Check, State};
use doze_order::Order;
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
    configs.order();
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

pub(crate) fn read(config: &Path) -> Option<Config> {
    let dir = config.parent()?.to_path_buf();
    let p = Project {
        config: config.to_path_buf(),
        dir: dir.clone(),
        source: None,
    };
    Loader::process(&dir).shape(&p).ok()
}

/// The 127.0.0.1 ports `cfg` fixes, by doze-config's one rule ([`doze_config::ports::fixed`]).
pub(crate) fn fixed(cfg: &Config) -> Vec<Claim> {
    let stack = cfg.stack();
    cfg.instances
        .iter()
        .flat_map(|i| {
            doze_config::ports::fixed(i, cfg.defaults.names)
                .into_iter()
                .map(|f| Claim {
                    stack: stack.clone(),
                    block: i.name.clone(),
                    port: f.port,
                    why: f.why,
                })
        })
        .collect()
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
        .action("give one of them another port in its doze.hcl (a container needs no host_port with .doze names, which `doze dns-setup` sets up)")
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
