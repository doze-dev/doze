//! The look before one service of a running stack starts, turned on or woken (Go `PreflightInstance`): each
//! 127.0.0.1 port its doze.hcl fixes (doze-config's one rule), and who holds it. Nothing to say for one already awake, or a task.

use std::path::Path;

use super::{Fix, FixKind, Looked, PreCheck, Preflight, bad, edit};
use crate::overview::Shape;

/// The checks before `name` of the running stack in `dir` (read as `shape`) starts; `awake` says it already is.
pub fn preflight_instance(
    name: &str,
    awake: bool,
    task: bool,
    dir: &Path,
    shape: &Shape,
    looked: &Looked,
) -> Preflight {
    let mut p = Preflight {
        stack: name.to_owned(),
        ..Preflight::default()
    };
    if awake || task || shape.error.is_some() {
        return p;
    }
    let fixed = shape
        .decls
        .iter()
        .filter(|d| d.name == name)
        .flat_map(|d| d.fixed.iter());
    let conf = dir.join("doze.hcl");
    p.checks = fixed
        .filter_map(|port| in_the_way(name, *port, &conf, looked))
        .collect();
    p.blocked = !p.checks.is_empty();
    p
}

/// What is in the way of `name` taking `port`, if anything.
fn in_the_way(name: &str, port: u16, conf: &Path, looked: &Looked) -> Option<PreCheck> {
    let crash = format!("{name} would crash on start.");
    let check: PreCheck = match looked.held.get(&port) {
        Some(h) if !h.doze || !h.stack.is_empty() => {
            if h.stack.is_empty() {
                let mut c = bad(
                    format!("Port {port} for {name} is taken"),
                    format!("{crash} doze never stops a process it did not start without asking."),
                    vec![
                        Fix {
                            label: format!("Stop pid {}, then start {name}", h.pid),
                            kind: FixKind::Stop(h.pid),
                            primary: true,
                        },
                        edit(conf),
                    ],
                );
                (c.detail, c.mono) = (format!("{} (pid {})", h.command, h.pid), true);
                c
            } else {
                bad(
                    format!(
                        "Port {port} for {name} is used by {} in {}",
                        h.service, h.stack
                    ),
                    format!(
                        "Two services cannot both have it. Stop {} first.",
                        h.service
                    ),
                    vec![edit(conf)],
                )
            }
        }
        None if looked.unbindable.contains(&port) => {
            let mut c = bad(
                format!("Port {port} for {name} is taken"),
                crash,
                vec![edit(conf)],
            );
            c.detail = "by a process of another user, which doze cannot see or stop".into();
            c
        }
        _ => return None,
    };
    Some(check)
}
