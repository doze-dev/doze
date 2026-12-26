//! Clearing what was left behind (Go `ClearLeftover`): one by its id, or all that a list showed but the data.
//! Each looks again first, against a fresh look at the machine: only what the list named, and only while it still is
//! a leftover, is stopped, deleted or removed. A daemon is asked to stop as `doze down` asks it, waited for as long, and never
//! killed; a folder is deleted under the lock a daemon takes ([`doze_daemon::state_folder`]); routes are removed together,
//! behind one password.

use doze_daemon::state_folder::Runs;

use super::{Leftover, Machine, StateDir, find, forget_routes, route_script};
use crate::settings::plan::Planned;
use crate::settings::repair::{Fail, Hands};

/// What a clear came to: what to say, and whether it is bad news.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cleared {
    pub said: String,
    pub bad: bool,
}

impl Cleared {
    fn ok(said: impl Into<String>) -> Cleared {
        Cleared {
            said: said.into(),
            bad: false,
        }
    }

    fn bad(said: impl Into<String>) -> Cleared {
        Cleared {
            said: said.into(),
            bad: true,
        }
    }
}

/// Clears the leftover `id`, given a fresh look at the machine.
pub fn clear(id: &str, m: &Machine, hands: &mut dyn Hands) -> Cleared {
    let items = find(m);
    let Some(l) = items.iter().find(|l| l.id == id) else {
        let what = match id.split_once(':') {
            Some((_, a)) if !a.is_empty() => a,
            _ => id,
        };
        return Cleared::bad(format!("{what} is no longer left behind; nothing was done"));
    };
    match one(l, m, hands) {
        Ok(said) => Cleared::ok(said),
        Err(Fail::Cancelled) => Cleared::ok("cancelled; nothing was removed"),
        // macOS's dialog closed partway: the person's choice, said with what stands.
        Err(Fail::Declined(why)) => Cleared::ok(why),
        Err(Fail::Failed(why)) => Cleared::bad(why),
    }
}

fn one(l: &Leftover, m: &Machine, hands: &mut dyn Hands) -> Result<String, Fail> {
    if let Some(domain) = l.id.strip_prefix("route:") {
        clear_routes(m, &[domain.to_owned()], hands)?;
        return Ok(format!("removed the route for {domain}"));
    }
    let none = || Fail::Failed(format!("no leftover called “{}”", l.id));
    let d = dir_of(l, m).ok_or_else(none)?;
    match &d.runs {
        Runs::Daemon { pid, mark } => {
            let left = hands.stop_daemon(&d.dir, (*pid, mark))?;
            if left.is_empty() {
                return Ok(format!("stopped pid {pid} and what it ran"));
            }
            let pids: Vec<String> = left.iter().map(u32::to_string).collect();
            Err(Fail::Failed(format!(
                "pid {pid} has stopped, but it left pid {} running",
                pids.join(", ")
            )))
        }
        _ => {
            hands.delete_state(&m.home, &d.dir)?;
            Ok(format!("deleted {}", m.tilde(&d.dir)))
        }
    }
}

/// The state folder that `l` is the row of.
fn dir_of<'a>(l: &Leftover, m: &'a Machine) -> Option<&'a StateDir> {
    m.dirs.iter().find(|d| {
        let its = m.daemon(d).or_else(|| m.data(d));
        its.is_some_and(|its| its.id == l.id)
    })
}

/// Removes the routes' resolver files behind one password, then forgets them from the record.
fn clear_routes(m: &Machine, domains: &[String], hands: &mut dyn Hands) -> Result<(), Fail> {
    if !m.admin {
        return Err(Fail::Failed(NO_PROMPT.into()));
    }
    let script = route_script(domains);
    if script.is_empty() {
        return Err(Fail::Failed("no valid domain to remove".into()));
    }
    let what = if domains.len() == 1 {
        "remove a stale route"
    } else {
        "remove stale routes"
    };
    hands.admin(what, &script)?;
    forget_routes(&m.home, domains).map_err(|e| Fail::Failed(e.to_string()))
}

/// A machine leftover needs the administrator's password, and this face cannot ask for it (Go `errNoPrompt`).
pub(crate) const NO_PROMPT: &str = "this needs the administrator's password, which this app cannot ask for here: in a terminal, doze doctor --fix removes stale routes";

/// What clearing `ids` would do, step by step, doing nothing: shown before a password is asked for. It follows
/// [`clear_these`]: processes one by one, the routes together behind one password.
pub fn plan(ids: &[String], m: &Machine) -> Vec<Planned> {
    let items = find(m);
    let chosen: Vec<&Leftover> = items.iter().filter(|l| ids.contains(&l.id)).collect();
    let mut out = Vec::new();
    for l in chosen.iter().filter(|l| l.kind != "route") {
        let Some(d) = dir_of(l, m) else { continue };
        let what = format!("{}. {}", l.what, l.ask);
        out.push(match d.runs {
            Runs::Daemon { pid, .. } => Planned::Stop { what, pid },
            _ => Planned::Delete {
                what,
                dir: d.dir.clone(),
            },
        });
    }
    let routes: Vec<String> = chosen
        .iter()
        .filter(|l| l.kind == "route")
        .map(|l| l.id.trim_start_matches("route:").to_owned())
        .collect();
    if !routes.is_empty() {
        out.push(Planned::Admin {
            what: if routes.len() == 1 {
                "remove a stale route".into()
            } else {
                "remove stale routes".into()
            },
            script: route_script(&routes),
        });
    }
    out
}

/// What Clean up takes of the list a person sees: all but the data.
#[must_use]
pub fn cleaned_up(items: &[Leftover]) -> Vec<String> {
    let safe = items.iter().filter(|l| !l.danger);
    safe.map(|l| l.id.clone()).collect()
}

/// Those of `ids`, which a list showed, that are left behind still.
pub fn chosen(ids: &[String], m: &Machine) -> Vec<String> {
    let still = find(m).into_iter().map(|l| l.id);
    still.filter(|id| ids.contains(id)).collect()
}

/// Clears exactly the leftovers `ids` names (what a plan showed), each only while it is a leftover still: daemons
/// one by one, the routes together behind one password. Nothing found since is touched.
pub fn clear_these(ids: &[String], m: &Machine, hands: &mut dyn Hands) -> Cleared {
    if ids.is_empty() {
        return Cleared::ok("nothing was left behind to clear");
    }
    if let [one] = ids {
        return clear(one, m, hands);
    }
    let items: Vec<Leftover> = find(m)
        .into_iter()
        .filter(|l| ids.contains(&l.id) && !l.danger)
        .collect();
    let mut failed = Vec::new();
    for l in items.iter().filter(|l| l.kind != "route") {
        match one(l, m, hands) {
            Ok(_) => {}
            Err(Fail::Cancelled) => failed.push(format!("{}: cancelled", l.what)),
            Err(Fail::Failed(why) | Fail::Declined(why)) => {
                failed.push(format!("{}: {why}", l.what))
            }
        }
    }
    let routes: Vec<String> = items
        .iter()
        .filter(|l| l.kind == "route")
        .map(|l| l.id.trim_start_matches("route:").to_owned())
        .collect();
    if !routes.is_empty()
        && let Err(e) = clear_routes(m, &routes, hands)
    {
        failed.push(format!(
            "routes: {}",
            match e {
                Fail::Cancelled => "cancelled".into(),
                Fail::Failed(why) | Fail::Declined(why) => why,
            }
        ));
    }
    if failed.is_empty() {
        Cleared::ok("cleaned up what was left behind")
    } else {
        Cleared::bad(failed.join("; "))
    }
}
