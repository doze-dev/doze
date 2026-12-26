//! Which 127.0.0.1 ports a stack takes (docs/containers/addresses.md): only those its doze.hcl fixes, so which stack
//! starts first decides nothing. The one rule: the daemon's front door holds them, `doze doctor` says where two stacks
//! fix the same one, and the checks before Up look only at them.
//!
//! Fixed: an app's or a service's `port` (`localhost:3000`, from habit), a container's `host_port`, any block's
//! `port` with names off, a loopback `listen`, and a `console` on 127.0.0.1 (a program told to serve there). Not
//! fixed: a container's `port` with names on, its image's own port reached at its name. Claiming 127.0.0.1 at it
//! whenever that was free made the stack that started first take a port another stack's process needed (post's mail
//! took market's 8025).

use crate::model::{Instance, Spec};

/// One 127.0.0.1 port a block fixes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fixed {
    pub port: u16,
    /// What in the block fixes it, in the file's words: `host_port = 8025`, `console = "http://127.0.0.1:8025"`.
    pub why: String,
}

/// The 127.0.0.1 ports `i` fixes, with names on or off (`names`).
pub fn fixed(i: &Instance, names: bool) -> Vec<Fixed> {
    let mut out = Vec::new();
    let mut claim = |port: u16, why: String| {
        if port > 0 {
            out.push(Fixed { port, why });
        }
    };
    if let Some(port) = loopback_port(&i.listen) {
        claim(port, format!("listen = \"{}\"", i.listen));
        return out;
    }
    match &i.spec {
        Spec::Command(c) => {
            if !c.task {
                claim(i.port, format!("port = {}", i.port));
            }
            if let Some(port) = loopback_port(&c.console) {
                claim(port, format!("console = \"{}\"", c.console));
            }
        }
        Spec::Container(c) if c.host_port => claim(i.port, format!("host_port = {}", i.port)),
        // Another daemon holds them.
        Spec::Shared(_) => return out,
        _ if !names => claim(i.port, format!("port = {} (names off)", i.port)),
        _ => {}
    }
    for p in &i.ports {
        match p.host_port {
            true => claim(p.port, format!("host_port = {} in {}", p.port, p.title())),
            false if !names => claim(p.port, format!("{} (names off)", p.title())),
            false => {}
        }
    }
    out
}

/// Whether doze.hcl fixes 127.0.0.1 at `i`'s own `port` with names on, which doze then holds for it beside its name.
pub fn holds_own_port(i: &Instance) -> bool {
    fixed(i, true).iter().any(|f| f.port == i.port)
}

/// The port of a `http://127.0.0.1:8025/…`, `localhost:3000` or `[::1]:5432` address; `None` for any other host.
pub fn loopback_port(addr: &str) -> Option<u16> {
    let rest = addr.split_once("://").map_or(addr, |(_, r)| r);
    let host_port = rest.split(['/', '?', '#']).next()?;
    let (host, port) = host_port.rsplit_once(':')?;
    let local = matches!(host, "127.0.0.1" | "localhost" | "[::1]");
    local
        .then(|| port.parse().ok())
        .flatten()
        .filter(|p| *p > 0)
}

#[cfg(test)]
#[path = "ports_tests.rs"]
mod tests;
