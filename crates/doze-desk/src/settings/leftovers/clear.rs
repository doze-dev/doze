//! Clearing what was left behind (Go `ClearLeftover`): one by its id, or all that a list showed but the data.
//! Each looks again first, against a fresh look at the machine: only what the list named, and only while it still is
//! a leftover, is stopped, deleted or removed. A process is stopped by its exact pid; a folder is deleted only under
//! `<home>/projects` and only without a project record; routes are removed together, behind one password.

use std::path::Path;

use super::{Leftover, Machine, find, forget_routes, route_script};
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
    let (kind, arg) = l.id.split_once(':').unwrap_or((&l.id, ""));
    match kind {
        "pid" => stop(arg, hands),
        "dir" => delete(Path::new(arg), m, hands),
        "route" => clear_routes(m, &[arg.to_owned()], hands)
            .map(|()| format!("removed the route for {arg}")),
        _ => Err(Fail::Failed(format!("no leftover called “{}”", l.id))),
    }
}

/// The process an id names, and its mark.
fn process_of(arg: &str) -> Option<(u32, &str)> {
    let (pid, mark) = arg.split_once(':')?;
    let pid = pid.parse().ok()?;
    (!mark.is_empty()).then_some((pid, mark))
}

/// Asks the process to stop, waits up to five seconds, then stops it at once. Its mark is looked at before each signal: the
/// system hands a dead process's number to the next one.
fn stop(arg: &str, hands: &mut dyn Hands) -> Result<String, Fail> {
    let (pid, mark) =
        process_of(arg).ok_or_else(|| Fail::Failed(format!("“{arg}” names no process")))?;
    let there = |hands: &mut dyn Hands| hands.mark(pid).as_deref() == Some(mark);
    if !there(hands) {
        return Ok(format!("pid {pid} has stopped already"));
    }
    hands.terminate(pid)?;
    for _ in 0..50 {
        if !there(hands) {
            break;
        }
        hands.pause();
    }
    if there(hands) {
        hands.kill(pid)?;
    }
    Ok(format!("stopped pid {pid}"))
}

/// Deletes a state folder: only under `<home>/projects`, only without a project record or the one of shared containers.
fn delete(dir: &Path, m: &Machine, hands: &mut dyn Hands) -> Result<String, Fail> {
    let projects = std::path::PathBuf::from(super::gather::canon(&m.home.join("projects")));
    let canon = std::path::PathBuf::from(super::gather::canon(dir));
    if canon == projects
        || !canon.starts_with(&projects)
        || dir.components().any(|c| c.as_os_str() == "..")
    {
        return Err(Fail::Failed(format!(
            "{} is not a doze state folder",
            dir.display()
        )));
    }
    if dir.join("project.json").is_file() {
        return Err(Fail::Failed(format!(
            "{} belongs to a listed stack; nothing was deleted",
            dir.display()
        )));
    }
    if doze_projects::shared::is_state(&m.home, dir) {
        return Err(Fail::Failed(format!(
            "{} keeps doze's record of the containers that projects share; nothing was deleted",
            dir.display()
        )));
    }
    hands.remove_dir(dir)?;
    Ok(format!("deleted {}", m.tilde(dir)))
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
        let (kind, arg) = l.id.split_once(':').unwrap_or((&l.id, ""));
        match kind {
            "pid" => out.push(Planned::Stop {
                what: l.what.clone(),
                pid: process_of(arg).map(|(pid, _)| pid).unwrap_or_default(),
            }),
            "dir" => out.push(Planned::Delete {
                what: l.what.clone(),
                dir: Path::new(arg).to_path_buf(),
            }),
            _ => {}
        }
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

/// Clears exactly the leftovers `ids` names (what a plan showed), each only while it is a leftover still: processes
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
