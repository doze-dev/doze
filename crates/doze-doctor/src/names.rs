//! The `.doze` zone's machine setup, part by part (Go doctor's `names: …` lines), and which program answers for the
//! zone. The setup is shared with doze-aws and doze-kafka: whichever of them set the machine up serves all three.

use crate::{Check, Machine, State};
use doze_names::Registry;
use doze_names::setup::By;
use std::path::Path;

/// The zone's checks: each part of the setup, then who holds the resolver and the front door.
pub fn checks(m: &Machine) -> Vec<Check> {
    if m.zone_off {
        return vec![Check::new(
            "names",
            State::Ok,
            format!(
                "the .doze zone is switched off ({}=off): nothing to set up",
                doze_names::ENV_ZONE
            ),
        )];
    }
    let mut out: Vec<Check> = m
        .setup
        .check()
        .steps
        .into_iter()
        .map(|s| step_check(s, m.setup.by))
        .collect();
    if m.setup.fixd_missing() {
        out.push(
            Check::new(
                "names: repair helper",
                State::Warn,
                "not installed, so what doze repairs on its own without a password waits for you",
            )
            .fix(m.setup.by.fix_https()),
        );
    }
    out.extend(crate::https::check(m));
    out.extend(crate::https::orphan_checks(m));
    out.extend(holders(m));
    out
}

/// A setup step as doctor says it: a step in place in plain words, what the system shows of it (the address block,
/// the route file and where it points) under details; a missing one with what is missing, which is the point.
fn step_check(s: doze_names::setup::Step, by: By) -> Check {
    let plain = match s.name.as_str() {
        "network" | "network daemon" => Some("the doze network daemon is running"),
        "resolver route" => Some(".doze names are sent to doze's resolver"),
        "hosts block" => Some("apex .doze names are in the hosts file"),
        "unprivileged ports" => Some("services can listen on low ports without root"),
        _ => None,
    };
    let name = format!("names: {}", s.name);
    match plain.filter(|_| s.done) {
        Some(line) => Check::step(name, true, line).more(vec![s.detail]),
        None => Check::step(name, s.done, s.detail).fix(by.fix_names()),
    }
}

/// Whether every part of the zone's setup is in place (nothing to repair).
pub fn set_up(m: &Machine) -> bool {
    m.zone_off || m.setup.check().ok()
}

/// Who answers for the zone and who holds the front door: whichever doze program started first serves all, so it need
/// not be this stack's daemon. A holder whose process is gone is a leftover, said by [`crate::leftovers`].
fn holders(m: &Machine) -> Vec<Check> {
    let zone = Registry::open(m.home(), "doze doctor");
    let live = |e: &doze_names::Entry| u32::try_from(e.pid).is_ok_and(doze_os::process::alive);
    let mut out = Vec::new();
    if let Some(h) = zone.resolver_holder().filter(live) {
        out.push(resolver(m.home(), &h));
    }
    // A program's front door, or the network daemon's own while none has it.
    let front = zone.ingress_holder().filter(live);
    if let Some(h) = front.or_else(|| zone.netd_ingress_holder().filter(live)) {
        out.push(Check::new(
            "names: front door",
            State::Ok,
            format!(
                "{} (pid {}) is serving port-less http:// names",
                h.owner, h.pid
            ),
        ));
    }
    out
}

/// Who answers for the zone. The network daemon is its preferred holder (#217): a program holding the resolver while
/// the daemon has been up past `prefer::FRESH` is from a doze before #217, which never hands it back, so the daemon
/// stands by for as long as that program runs. Names still work, from that program's code; said, not passed over
/// (the owner's Mac, 2026-12-05: a stack's daemon held it all day and this line said all was well).
fn resolver(home: &Path, h: &doze_names::Entry) -> Check {
    let name = "names: resolver";
    let answering = format!(
        "{} (pid {}) is answering .{}",
        h.owner,
        h.pid,
        doze_names::SUFFIX
    );
    let waiting = (h.owner != doze_names::prefer::NETD_OWNER)
        .then(|| doze_names::prefer::netd_up(home))
        .flatten()
        .filter(|n| i64::from(*n) != h.pid);
    let Some(netd) = waiting else {
        return Check::new(name, State::Ok, answering);
    };
    let restart = match stack_of(home, h.pid) {
        Some(stack) => format!("restart the stack {stack} (doze down, then doze up)"),
        None => format!("restart pid {}", h.pid),
    };
    Check::new(
        name,
        State::Warn,
        format!(
            "{answering}, not the network daemon (pid {netd}), which is standing by for it: that program is from a \
             doze before the network daemon was preferred, and never hands the resolver back. Names work while it \
             runs; {restart} on this doze and the network daemon takes over"
        ),
    )
}

/// The stack whose daemon is `pid`: its name and doze.hcl, from `<home>/projects/*/run/doze.pid` and `project.json`.
fn stack_of(home: &Path, pid: i64) -> Option<String> {
    let dir = std::fs::read_dir(home.join("projects"))
        .ok()?
        .flatten()
        .map(|d| d.path())
        .find(|p| {
            std::fs::read_to_string(p.join("run").join("doze.pid"))
                .is_ok_and(|s| s.trim().parse::<i64>().ok() == Some(pid))
        })?;
    let record: serde_json::Value = std::fs::read(dir.join("project.json"))
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default();
    let field = |k: &str| record.get(k).and_then(|v| v.as_str()).map(str::to_owned);
    Some(match (field("name"), field("config")) {
        (Some(n), Some(c)) => format!("{n} ({c})"),
        (Some(n), None) => n,
        (None, Some(c)) => c,
        (None, None) => crate::shown(&dir),
    })
}

#[cfg(test)]
#[path = "names_tests.rs"]
mod tests;
