//! A daemon started with nobody there: projects come back by themselves after a restart, asleep. It serves its addresses,
//! and what any other daemon does ahead of the first use, it leaves to that use: no image is pulled, no container made, and
//! the containers engine is not asked for anything, for a question alone may start it and its virtual machine. A
//! container that is woken is made ready then, as always.
//!
//! It is one word on the daemon's command line, and holds for as long as that daemon runs. The daemon of the shared
//! containers gets it from the project's that starts it ([`crate::ctl`]).

use crate::reset_note::Place;
use doze_config::Config;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// The word.
pub const ARG: &str = "--asleep";

static ASLEEP: AtomicBool = AtomicBool::new(false);

/// This process is such a daemon when `args` say so.
pub(crate) fn told(args: &[String]) {
    if args.iter().any(|a| a == ARG) {
        ASLEEP.store(true, Ordering::Relaxed);
    }
}

/// Whether this process is such a daemon.
pub(crate) fn is() -> bool {
    ASLEEP.load(Ordering::Relaxed)
}

/// What the next daemon of `cfg` would have to finish before it serves, which may take the containers engine: a reset or a
/// restore that an earlier one was stopped in the middle of. `None`: nothing. It reads files alone.
#[must_use]
pub fn unfinished(cfg: &Config) -> Option<String> {
    let place = Place::declared(cfg);
    let shared = cfg.instances.iter().any(|i| i.shared().is_some());
    if shared && Place::shared(Path::new(&cfg.home)).owes() {
        return Some("a reset of a shared container is not finished".into());
    }
    cfg.instances.iter().find_map(|i| {
        let container = crate::container::ContainerPlanner::new(cfg, i, Default::default());
        let container = container.map(|c| c.want().container.clone());
        let half = place.barred(&i.name, container.as_deref()).is_some()
            || !place.of_old_names(&i.name, container.as_deref()).is_empty();
        half.then(|| format!("a reset or a restore of {} is not finished", i.name))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(home: &Path, project: &Path) -> Config {
        let hcl = format!(
            "home = {:?}\n\napp \"web\" {{\n  run = \"true\"\n}}\n",
            home.to_string_lossy()
        );
        let path = project.join("doze.hcl");
        std::fs::write(&path, hcl).unwrap();
        let at = path.to_string_lossy().into_owned();
        crate::entry::with_options("0.0.0", &doze_config::NoModules, Default::default(), |o| {
            doze_config::load(&at, o)
        })
        .unwrap()
    }

    #[test]
    fn a_reset_that_is_half_done_is_seen_without_the_engine() {
        let root = tempfile::tempdir().unwrap();
        let (home, project) = (root.path().join("home"), root.path().join("p"));
        for d in [&home, &project] {
            std::fs::create_dir_all(d).unwrap();
        }
        let cfg = cfg(&home, &project);
        assert_eq!(unfinished(&cfg), None);
        Place::declared(&cfg).write_mark("web").unwrap();
        let said = unfinished(&cfg).unwrap();
        assert!(said.contains("web"), "{said}");
    }
}
