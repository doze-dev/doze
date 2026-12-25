//! Who else on this machine uses the `.doze` names: asked by a program about to take the setup away (`dzc uninstall`),
//! which removes it only when the answer is nobody. The setup is one for all of doze's programs, so whichever goes
//! first must leave it to the rest.
//!
//! Every way another user can be told is looked at, and one is enough: a doze on this machine, stacks and their
//! domains under this home, a program that holds a name now, another home served, a newer daemon (some newer program
//! put it there). A doubt keeps the setup: what is left behind is a small idle service, and what is wrongly removed is
//! somebody's names.

use crate::Machine;
use doze_names::Registry;
use doze_names::routes::Routes;
use doze_names::setup::NetdState;
use std::path::{Path, PathBuf};

/// The programs whose names in the registry are not another user's: the containers engine's own (it is going), the
/// network daemon's and dzc's.
const OURS: [&str; 3] = ["doze-containers", doze_names::prefer::NETD_OWNER, "dzc"];

/// Who else uses the names, in a few words each; empty: nobody. `apps`: the folders a Doze.app is looked for in.
#[must_use]
pub fn using(m: &Machine, apps: &[PathBuf]) -> Vec<String> {
    let mut out = Vec::new();
    for app in apps
        .iter()
        .map(|d| d.join("Doze.app"))
        .filter(|a| a.exists())
    {
        out.push(format!("the Doze app ({})", crate::shown(&app)));
    }
    for doze in [&m.paths().path_link, &m.paths().homebrew_doze] {
        if doze.is_file() {
            out.push(format!("doze ({})", crate::shown(doze)));
        }
    }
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
    if let Some(home) = m.setup.serves_another() {
        out.push(format!("the doze home {}", crate::shown(&home)));
    }
    if m.setup.netd_state() == NetdState::Newer {
        out.push("a newer doze, which set them up".to_owned());
    }
    out
}

/// After the setup was taken away: the files that were the person's own go too (the authority, whose trust went with
/// it, and the routes record), and `why` is kept in the authority's history.
pub fn forget_files(m: &Machine, why: &str) {
    let _ = doze_names::ca_history::remove_keeping_history(&doze_names::ca::ca_dir(m.home()), why);
    Routes::open(m.home()).remove_all();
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

/// The other programs holding a name now, each once.
fn holders(home: &Path) -> Vec<String> {
    let live = Registry::open(home, "dzc").peek();
    let mut out: Vec<String> = live
        .entries()
        .filter(|(host, e)| !host.starts_with('_') && !OURS.contains(&e.owner.as_str()))
        .map(|(_, e)| format!("{} (pid {})", e.owner, e.pid))
        .collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
#[path = "others_tests.rs"]
mod tests;
