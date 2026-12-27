//! Who else on this machine uses the `.doze` names: asked by a program about to take the setup away (`dzc uninstall`),
//! which removes it only when the answer is nobody. The setup is one for all of doze's programs, so whichever goes
//! first must leave it to the rest.
//!
//! Every way another user can be told is looked at, and one is enough: a program that used the names here and is still
//! installed (it is recorded: `doze_names::users`), a doze where one is put, stacks and their domains under this home, a
//! program that holds a name now, another home served, and a doze that set the names up itself, as the network daemon's
//! job says, and is still there. The daemon's version says nothing of who uses it: a newer `dzc` put it there as well as
//! a newer doze. A doubt keeps the setup: what is left behind is a small idle service, and what is wrongly removed is
//! somebody's names.

use crate::Machine;
use doze_names::Registry;
use doze_names::routes::Routes;
use doze_names::setup::By;
use doze_names::users;
use doze_order::Order;
use std::path::{Path, PathBuf};

/// The programs that use the names, by the name of their file: `doze-aws` and `doze-kafka` are the former names of
/// `doze-cloud` and `doze-broker`, which may still be installed.
const PROGRAMS: [&str; 5] = [DOZE, "doze-cloud", "doze-broker", "doze-aws", "doze-kafka"];
/// The one of them that installs the network helper.
const DOZE: &str = "doze";
/// doze-containers' own command.
const DZC: &str = "dzc";

/// Where another user's program is looked for, beside where it said it was.
#[derive(Debug, Clone, Default)]
pub struct Places {
    /// Folders a Doze.app may be in.
    pub apps: Vec<PathBuf>,
    /// Folders a program may be in: the person's `PATH`, and where doze's own installer puts it.
    pub bins: Vec<PathBuf>,
}

/// Who else uses the names, in a few words each; empty: nobody.
#[must_use]
pub fn using(m: &Machine, places: &Places) -> Vec<String> {
    let mut out = here(m, places);
    if let Some(home) = m.setup.serves_another() {
        out.push(format!("the doze home {}", crate::shown(&home)));
        return out;
    }
    let doze = |s: &String| s.starts_with("doze (") || s.starts_with("the Doze app");
    if let Some(set_up) = m.setup.set_up_by().filter(|s| s.by == By::Doze)
        && !out.iter().any(doze)
    {
        match set_up.program {
            Some(p) if p.is_file() => {
                out.push(format!("doze ({}), which set them up,", crate::shown(&p)));
            }
            Some(_) => {}
            None => out.push("the older doze that set them up".to_owned()),
        }
    }
    out
}

/// Who uses the names beside doze, asked by a doze that is leaving (`doze uninstall`): its app, its programs, its projects
/// and their domains go with it, so they keep nothing. doze-aws and doze-kafka on their own do, `dzc` does, and so does
/// another home. A module's program under this home goes with the home.
#[must_use]
pub fn using_beside_doze(m: &Machine, places: &Places) -> Vec<String> {
    let mut out: Vec<String> = programs(m, &places.bins)
        .into_iter()
        // A program in the home goes with it. What stands there for a record that cannot be read does not say so.
        .filter(|(name, at)| {
            let record = at.starts_with(m.home().join(users::USERS_DIR));
            name != DOZE && (record || !at.starts_with(m.home()))
        })
        .map(|(name, at)| format!("{name} ({})", crate::shown(&at)))
        .collect();
    // `/usr/local/bin/doze` is where the link would be: the machine's `/usr`, or a test's.
    let link = &m.paths().path_link;
    let usr = link.ancestors().nth(3).unwrap_or(Path::new("/usr"));
    let dzc = users::standalone_dzc(&places.bins, usr);
    let set_up = m.setup.set_up_by().filter(|s| s.by == By::Containers);
    let theirs = set_up
        .and_then(|s| s.program)
        .filter(|p| p.is_file() && !users::of_the_engine(p, usr));
    if let Some(at) = dzc.or(theirs) {
        out.push(format!("{DZC} ({})", crate::shown(&at)));
    }
    if let Some(home) = another_home(m) {
        out.push(format!("the doze home {}", crate::shown(&home)));
    }
    out
}

/// The other home the network daemon here serves, a Mac's or Linux's.
#[must_use]
pub fn another_home(m: &Machine) -> Option<PathBuf> {
    m.setup
        .serves_another()
        .or_else(|| doze_names::here::serves_another(&m.paths().netd_unit, m.home()))
}

/// The other users that are seen on this machine and under this home, whoever set the names up.
fn here(m: &Machine, places: &Places) -> Vec<String> {
    let mut out = Vec::new();
    for app in apps(places) {
        out.push(format!("the Doze app ({})", crate::shown(&app)));
    }
    out.extend(
        programs(m, &places.bins)
            .iter()
            .map(|(name, at)| format!("{name} ({})", crate::shown(at))),
    );
    if let Some(n) = stacks(m.home()) {
        out.push(format!("{n} doze project{}", if n == 1 { "" } else { "s" }));
    }
    let routed = Routes::open(m.home()).recorded().len();
    if routed > 0 {
        out.push(format!(
            "{routed} domain{} of doze projects",
            if routed == 1 { "" } else { "s" }
        ));
    }
    out.extend(holders(m.home()));
    out
}

/// Whether doze itself is on this machine: its app, or its program. Only that can put a newer network helper in place of
/// its own, so only that is left an older one; projects, domains and the AWS and Kafka programs cannot.
#[must_use]
pub fn doze_here(m: &Machine, places: &Places) -> bool {
    let said = m.setup.set_up_by().filter(|s| s.by == By::Doze);
    let is_doze =
        |p: &PathBuf| p.is_file() && (p.ends_with(DOZE) || p.iter().any(|part| part == "Doze.app"));
    apps(places).next().is_some()
        || programs(m, &places.bins).iter().any(|(n, _)| n == DOZE)
        || said.and_then(|s| s.program).is_some_and(|p| is_doze(&p))
}

fn apps(places: &Places) -> impl Iterator<Item = PathBuf> {
    let at = places.apps.iter().map(|d| d.join("Doze.app"));
    at.filter(|a| a.exists())
}

/// The installed programs that use the names, each where it was found first: where a terminal finds doze, in `bins`,
/// and where one that used them said it was.
fn programs(m: &Machine, bins: &[PathBuf]) -> Vec<(String, PathBuf)> {
    let p = m.paths();
    let doze = [&p.path_link, &p.homebrew_doze].map(|at| (DOZE.to_owned(), at.clone()));
    let in_bins = bins
        .iter()
        .flat_map(|dir| PROGRAMS.map(|name| (name.to_owned(), dir.join(name))));
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    for (name, at) in doze
        .into_iter()
        .chain(in_bins)
        .filter(|(_, at)| at.is_file())
        .chain(users::installed(m.home()))
    {
        if !out.iter().any(|(n, _)| *n == name) {
            out.push((name, at));
        }
    }
    out
}

/// After the setup was taken away: the files that were the person's own go too (the authority, whose trust went with
/// it, and the routes record), and `why` is kept in the authority's history. Given back: what to say of an authority that
/// is still there.
pub fn forget_files(m: &Machine, why: &str) -> Option<String> {
    doze_names::setup::trust::cleanup_after(m.home(), why)
}

/// How many projects this home keeps state for; `None` for none.
fn stacks(home: &Path) -> Option<usize> {
    let n = std::fs::read_dir(home.join("projects"))
        .ok()?
        .flatten()
        .filter(|d| d.path().join("project.json").is_file())
        .count();
    (n > 0).then_some(n)
}

/// The other programs holding a name now, each once. A registry that does not say is not one that nobody is in.
fn holders(home: &Path) -> Vec<String> {
    if let Some(why) = doze_names::unread(home) {
        let at = crate::shown(&home.join("names.json"));
        return vec![format!("a program that cannot be told ({at}: {why})")];
    }
    let live = Registry::open(home, "dzc").peek();
    let mut out: Vec<String> = live
        .entries()
        .filter(|(host, e)| !host.starts_with('_') && !users::NOT_USERS.contains(&e.owner.as_str()))
        .map(|(_, e)| format!("{} (pid {})", e.owner, e.pid))
        .collect();
    out.order();
    out.dedup();
    out
}

#[cfg(test)]
#[path = "others_tests.rs"]
mod tests;
