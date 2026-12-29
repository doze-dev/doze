//! What a plain `doze up` passes over: the blocks that `doze off` turned off, and those that need one of them. Nobody named
//! them, so they are no mistake: each is said in a line, and the rest starts. `doze up NAME` of one is refused, as ever.

use crate::cmd::backup::listed;
use crate::notice::Notices;
use doze_config::Config;
use doze_config::model::{Condition, Dependency};
use doze_control::{InstanceView, Snapshot};
use doze_display::Look;
use std::path::Path;

/// `closure`, each after what it needs, without what is off as `snap` has it and what needs that; said in `notices`.
pub(crate) fn without(
    home: &Path,
    notices: &mut Notices,
    (cfg, snap): (&Config, &Snapshot),
    closure: Vec<String>,
) -> Vec<String> {
    let mut views = snap.instances.clone();
    crate::shared::fold(home, &mut views, true);
    let passed = Passed::over(cfg, &views, closure);
    for line in passed.said() {
        notices.add(line);
    }
    passed.rest
}

#[derive(Debug, Default)]
struct Passed {
    /// What is off, by the block's name.
    off: Vec<String>,
    /// The same of a container that projects share: the block, and the container's own name.
    shared: Vec<(String, String)>,
    /// What needs them and sleeps: the names, and what of it is off.
    needing: Vec<(Vec<String>, Vec<String>)>,
    /// What starts.
    rest: Vec<String>,
}

impl Passed {
    fn over(cfg: &Config, views: &[InstanceView], closure: Vec<String>) -> Passed {
        let mut p = Passed::default();
        // Each that does not start, with what is off of what it needs.
        let mut because: Vec<(String, Vec<String>)> = Vec::new();
        for name in closure {
            let view = views.iter().find(|v| v.name == name);
            // One that a restore or a reset keeps asleep has more to say than that it is off: its start does.
            let is_off = |v: &&InstanceView| {
                doze_control::words::look(v) == Look::Off
                    && v.kept_asleep_while.is_empty()
                    && v.kept_asleep_by.is_empty()
            };
            if let Some(v) = view.filter(is_off) {
                match v.shared.is_empty() {
                    true => p.off.push(name.clone()),
                    false => p.shared.push((name.clone(), v.shared.clone())),
                }
                because.push((name.clone(), vec![name]));
                continue;
            }
            let deps = cfg.instance(&name).map(|i| &i.deps[..]).unwrap_or_default();
            // One that is needed lazily is not waited for, unless another daemon runs it.
            let waits = |d: &Dependency| {
                let shared = || cfg.instance(&d.name).is_some_and(|i| i.shared().is_some());
                d.condition != Condition::Lazy || shared()
            };
            let needs = |n: &str| deps.iter().any(|d| d.name == n && waits(d));
            let its = because.iter().filter(|(n, _)| needs(n));
            let its: Vec<String> = its.flat_map(|(_, off)| off.iter().cloned()).collect();
            let its = crate::stack::unique(&its);
            if its.is_empty() {
                p.rest.push(name);
                continue;
            }
            because.push((name.clone(), its.clone()));
            // One that is awake all the same runs on, and there is nothing to say of it.
            if view.is_some_and(|v| crate::cmd::status::awake(&v.state)) {
                continue;
            }
            match p.needing.iter_mut().find(|(_, off)| *off == its) {
                Some((names, _)) => names.push(name),
                None => p.needing.push((vec![name], its)),
            }
        }
        p
    }

    fn said(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.off.is_empty() {
            let (are, them) = number(&self.off);
            out.push(format!(
                "{} {are} off, so up does not start {them}: doze on {} switches {them} on",
                listed(&self.off),
                self.off.join(" ")
            ));
        }
        for (block, container) in &self.shared {
            out.push(format!(
                "{block} is the shared container {container}, which is off, so up does not start it: doze containers on {container} switches it on for every project"
            ));
        }
        for (names, off) in &self.needing {
            let do_not = match names.len() {
                1 => "does not start: it needs",
                _ => "do not start: they need",
            };
            let (names, needs, are) = (listed(names), listed(off), number(off).0);
            out.push(format!("{names} {do_not} {needs}, which {are} off"));
        }
        out
    }
}

fn number(names: &[String]) -> (&'static str, &'static str) {
    match names.len() {
        1 => ("is", "it"),
        _ => ("are", "them"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doze_config::Instance;

    /// `api` needs `web`, which needs `db`; `jobs` needs `db` too, and `mail` does so lazily.
    fn passed(off: &[&str], awake: &[&str], shared: &str) -> Passed {
        let all = [
            ("db", ""),
            ("web", "db"),
            ("api", "web"),
            ("jobs", "db"),
            ("mail", "db"),
        ];
        let deps = |name: &str, need: &str| {
            let one = (!need.is_empty()).then(|| Dependency {
                name: need.into(),
                condition: match name {
                    "mail" => Condition::Lazy,
                    _ => Condition::Healthy,
                },
            });
            one.into_iter().collect()
        };
        let cfg = Config {
            instances: all
                .map(|(name, need)| Instance {
                    name: name.into(),
                    deps: deps(name, need),
                    ..Instance::default()
                })
                .into(),
            ..Config::default()
        };
        let views = all.map(|(name, _)| InstanceView {
            name: name.into(),
            disabled: off.contains(&name),
            state: if awake.contains(&name) {
                "active"
            } else {
                "reaped"
            }
            .into(),
            shared: if name == shared { "postgres-18" } else { "" }.into(),
            ..InstanceView::default()
        });
        Passed::over(&cfg, &views, all.map(|(n, _)| n.to_owned()).into())
    }

    #[test]
    fn what_is_off_and_what_needs_it_is_said_and_the_rest_starts() {
        let p = passed(&[], &[], "");
        assert!(p.said().is_empty() && p.rest.len() == 5);
        let p = passed(&["db"], &[], "");
        assert_eq!(p.rest, ["mail"]);
        assert_eq!(
            p.said(),
            [
                "db is off, so up does not start it: doze on db switches it on",
                "web, api and jobs do not start: they need db, which is off",
            ]
        );
        let p = passed(&["web", "mail"], &[], "");
        assert_eq!(p.rest, ["db", "jobs"]);
        assert_eq!(
            p.said(),
            [
                "web and mail are off, so up does not start them: doze on web mail switches them on",
                "api does not start: it needs web, which is off",
            ]
        );
    }

    #[test]
    fn what_is_awake_runs_on_and_a_shared_one_is_switched_on_for_all() {
        let p = passed(&["db"], &["web", "api", "jobs"], "db");
        assert_eq!(p.rest, ["mail"]);
        assert_eq!(
            p.said(),
            [
                "db is the shared container postgres-18, which is off, so up does not start it: doze containers on postgres-18 switches it on for every project"
            ]
        );
    }
}
