//! A container's variables that nothing sets. `env("NAME")` is then empty, and an image is started with an empty
//! password or address, which it may refuse in words of its own; Compose warns of the same. And a mount whose folder
//! was to come from one: `doze init` writes such a source with a default that says so ([`stand_in`]), as a source cannot
//! be empty. No folder of that name is made or mounted: the block starts without the mount, and this says so.
//!
//! `doze lint` says these, and `doze up` before anything starts ([`crate::Config::start_warnings`]).

use crate::dotenv::DotEnv;
use crate::error::At;
use crate::load::Runnable;
use crate::model::{Config, Kind, title};
use doze_order::Order;
use std::collections::{BTreeMap, BTreeSet};

const MARK: &str = "-is-not-set";

/// What stands in a mount's source for the value of `variable`, which nothing sets.
#[must_use]
pub fn stand_in(variable: &str) -> String {
    format!("{variable}{MARK}")
}

/// The variable whose value [`stand_in`] stands for in the path `source`.
pub(crate) fn stood_in(source: &str) -> Option<&str> {
    source
        .split(['/', '\\'])
        .filter_map(|part| part.strip_suffix(MARK))
        .find(|name| {
            !name.is_empty()
                && !name.starts_with(|c: char| c.is_ascii_digit())
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

/// What is said of the containers that will start: their mounts left out, and the variables they read that are not set
/// and have no default.
pub(crate) fn warnings(
    cfg: &Config,
    runnables: &[Runnable<'_>],
    env: &DotEnv,
    at: &BTreeMap<String, At>,
) -> Vec<String> {
    let mut out = Vec::new();
    for i in cfg.instances.iter().filter(|i| i.enabled) {
        let place = at
            .get(&i.name)
            .map_or_else(|| cfg.path.clone(), ToString::to_string);
        for m in i.container().into_iter().flat_map(|c| &c.unset_mounts) {
            out.push(format!(
                "{place}: {}: {} is not set, so nothing is mounted at {}: set it, or write the folder as the mount's source",
                i.title(),
                m.variable,
                m.path
            ));
        }
    }
    let mut said = BTreeSet::new();
    for r in runnables {
        if r.kind != Kind::Container || !r.enabled {
            continue;
        }
        for read in crate::refs::environment(&r.body) {
            let set = |name: &String| env.sets(name);
            if set(&read.name) || read.unless.iter().any(set) {
                continue;
            }
            env.said(&read.name);
            // One block written once and stamped many times is said once.
            if said.insert((r.def.to_string(), read.name.clone())) {
                let name = &read.name;
                out.push(format!(
                    "{}: {}: {name} is not set, here or in .env, so env(\"{name}\") is empty: set it, or give it a default, as in env(\"{name}\", \"…\")",
                    r.def,
                    title(r.kind, "", &r.name),
                ));
            }
        }
    }
    out.order();
    out
}

#[cfg(test)]
mod tests {
    use super::{stand_in, stood_in};

    #[test]
    fn a_path_names_the_variable_it_waits_for() {
        for (path, want) in [
            ("/w/shop/SITE_DIR-is-not-set", Some("SITE_DIR")),
            ("/srv/STAGE-is-not-set/logs", Some("STAGE")),
            ("C:\\shop\\SITE_DIR-is-not-set", Some("SITE_DIR")),
            ("/w/shop/site", None),
            ("/w/the flag-is-not-set", None),
            ("/w/-is-not-set", None),
            ("/w/SITE_DIR-is-not-set-yet", None),
        ] {
            assert_eq!(stood_in(path), want, "{path}");
        }
        assert_eq!(stood_in(&stand_in("X_1")), Some("X_1"));
    }
}
