//! `doze status` of a stack that no daemon runs: what each instance is then.
//!
//! | The instance                                        | Its state   | Its note                                            |
//! |-----------------------------------------------------|-------------|-----------------------------------------------------|
//! | nothing of it runs                                  | `stopped`   |                                                     |
//! | a daemon that died left its processes               | `running`   | `left running (pid 4711)`                           |
//! | the same, and its container is up                   | `running`   | `its container shop-db is left running`             |
//! | its container sleeps in the containers engine       | `stopped`   | `its container shop-db is left asleep, not stopped` |
//! | a `doze down` or its daemon still waits for it      | `stopping`  | what is left of it, when that is known              |
//! | a process that cannot be proven to be its           | `unknown`   | the pid, and how to look at it                      |
//! | its container is up and may be another project's    | `unknown`   | which one, and how to stop it                       |
//! | the containers engine does not say                  | `unknown`   | that; why is said once, above the table             |
//! | nothing of it runs, and another program is at its address | `stopped` | who, in place of the address                    |
//! | a task, one that is switched off, a shared container whose state is known | its own | |

use super::status::Report;
use crate::ctx::Host;
use crate::paint::Paint;
use crate::stack::Stack;
use doze_config::Config;
use doze_control::{InstanceView, words};
use doze_daemon::left_running::{self, Left};
use doze_display::Look;

/// What runs for `stack` without a daemon that answers.
pub(crate) fn left(stack: &Stack, cfg: &Config) -> Left {
    left_running::look(stack.key.dir(), Some(cfg))
}

/// What a stack without a daemon that answers is, for the line above its table.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Gone {
    #[default]
    Clean,
    /// It left something that `doze down` ends.
    LeftSome,
    Stopping,
}

impl Report {
    /// Says of each instance what it is with no daemon, `left` being what still runs.
    pub(crate) fn nobody_runs(&mut self, left: &Left) {
        let mut runs = std::collections::BTreeSet::new();
        for c in &left.containers {
            let how = match c.asleep {
                true => "asleep, not stopped",
                false => "running",
            };
            let said = format!("its container {} is left {how}", c.container);
            self.left.insert(c.block.clone(), said);
            if !c.asleep {
                runs.insert(c.block.as_str());
            }
        }
        for (block, pid) in &left.processes {
            runs.insert(block);
            let said = self.left.entry(block.clone()).or_default();
            // Beside a container it is only doze's own process for it.
            match said.strip_suffix(')') {
                None if said.is_empty() => *said = format!("left running (pid {pid})"),
                Some(more) => *said = format!("{more}, {pid})"),
                None => {}
            }
        }
        self.gone = match (&left.stopping, self.left.is_empty()) {
            (Some(_), _) => Gone::Stopping,
            (None, false) => Gone::LeftSome,
            (None, true) => Gone::Clean,
        };
        let unknown = self.not_known(left);
        for v in &mut self.views {
            let own = v.kind == "container" && v.shared.is_empty() && !v.paused;
            let silent = left.unknown.is_some() && own;
            if silent {
                also(self.left.entry(v.name.clone()).or_default(), NOT_SAID);
            }
            let waited = |names: &Vec<String>| names.contains(&v.name);
            let look = if left.stopping.as_ref().is_some_and(waited) {
                Look::Stopping
            } else if silent {
                // What runs of it is only doze's own process beside it.
                Look::Unknown
            } else if runs.contains(v.name.as_str()) {
                Look::Running
            } else if unknown.contains(&v.name) {
                Look::Unknown
            } else {
                Look::Stopped
            };
            if v.state.is_empty() && words::look(v) == Look::Asleep {
                look.word().clone_into(&mut v.state);
            }
        }
    }

    /// Says of each block what may be left of it; which those are.
    fn not_known(&mut self, left: &Left) -> std::collections::BTreeSet<String> {
        let mut pids: std::collections::BTreeMap<&str, Vec<String>> = Default::default();
        for (block, pid) in &left.unproven {
            pids.entry(block).or_default().push(pid.to_string());
        }
        let pids = pids.into_iter().map(|(block, pids)| {
            let pids = pids.join(",");
            let why =
                format!("pid {pids} may be left of it, but that is not proven (ps -p {pids})");
            (block.to_owned(), why)
        });
        let mut unknown = std::collections::BTreeSet::new();
        for (block, why) in pids.chain(left.unsure.iter().cloned()) {
            also(self.left.entry(block.clone()).or_default(), &why);
            unknown.insert(block);
        }
        unknown
    }

    /// Takes the address out of each at whose address somebody else is; what was left at its own is no stranger.
    pub(crate) fn strangers(&mut self, host: &dyn Host, stack: &str) {
        let asks = |v: &&InstanceView| {
            v.shared.is_empty() && !v.paused && !self.left.contains_key(&v.name)
        };
        let of = |v: &InstanceView| (v.name.clone(), v.endpoint.clone());
        let asked = match self.gone {
            // What still stops has its address.
            Gone::Stopping => Vec::new(),
            _ => self.views.iter().filter(asks).map(of).collect(),
        };
        let held = host.who_is_there(stack, asked);
        for v in &mut self.views {
            if let Some(why) = held.get(&v.name) {
                v.nowhere(why);
            }
        }
    }

    /// The lines above the table.
    pub(crate) fn not_running(&self, p: Paint) -> String {
        let said = match self.gone {
            Gone::Clean => p.dim("doze is not running · doze up starts it"),
            Gone::Stopping => p.dim("doze is stopping · doze down waits for it"),
            Gone::LeftSome => p.warn(
                "doze is not running, but left something running · doze down ends it · doze up starts doze again",
            ),
        };
        let why = self.not_back.as_ref().map(|why| {
            let line = format!("it did not come back after the restart: {why}");
            format!("{}\n", p.warn(&line))
        });
        format!("{said}\n{}\n", why.unwrap_or_default())
    }

    /// What was left of blocks that doze.hcl does not have any more.
    pub(crate) fn left_of_others(&self) -> Vec<String> {
        let gone = self
            .left
            .iter()
            .filter(|(block, _)| self.views.iter().all(|v| v.name != **block));
        gone.map(|(block, said)| format!("{block}, which is not in doze.hcl any more: {said}"))
            .collect()
    }
}

/// The note of each container while its engine does not say what is up.
const NOT_SAID: &str = "the containers engine does not say";

/// Says `why` too, after what is `said` already.
fn also(said: &mut String, why: &str) {
    if !said.is_empty() {
        said.push_str("; ");
    }
    said.push_str(why);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use doze_daemon::left_running::LeftContainer;

    fn container(block: &str, asleep: bool) -> LeftContainer {
        LeftContainer {
            block: block.into(),
            container: format!("shop-{block}"),
            asleep,
        }
    }

    fn web_app() -> InstanceView {
        InstanceView {
            name: "web".into(),
            kind: "app".into(),
            ..InstanceView::default()
        }
    }

    /// The view of web, what is left → its state, and its note.
    fn said<const N: usize>(cases: [(InstanceView, Left, &str, &str); N]) {
        for (view, left, word, note) in cases {
            let header = match (&left.stopping, left.processes.len() + left.containers.len()) {
                (Some(_), _) => "doze is stopping",
                (None, 0) => "doze is not running · doze up",
                _ => "doze down ends it",
            };
            let mut r = Report::declared(vec![view], std::time::SystemTime::UNIX_EPOCH);
            r.nobody_runs(&left);
            let said = r.left.get("web").map_or("", String::as_str);
            assert_eq!(
                (words::look(&r.views[0]).word(), said),
                (word, note),
                "{left:?}"
            );
            let drawn = r.human(Paint::new(false));
            assert!(drawn.contains(header), "{header}: {drawn}");
            assert!(drawn.contains(note), "{drawn}");
        }
    }

    /// The module's table, of what is known.
    #[test]
    fn each_instance_says_what_it_is_without_a_daemon() {
        let web = ("web".to_owned(), 7);
        let task = InstanceView {
            kind: "task".into(),
            ..web_app()
        };
        let paused = InstanceView {
            paused: true,
            ..web_app()
        };
        let left = |processes: &[(String, u32)], containers: &[LeftContainer]| Left {
            processes: processes.to_vec(),
            containers: containers.to_vec(),
            ..Left::default()
        };
        let more = ("web".to_owned(), 8);
        let cases = [
            (web_app(), left(&[], &[]), "stopped", ""),
            (
                web_app(),
                left(std::slice::from_ref(&web), &[]),
                "running",
                "left running (pid 7)",
            ),
            (
                web_app(),
                left(&[web.clone(), more], &[]),
                "running",
                "left running (pid 7, 8)",
            ),
            (
                web_app(),
                left(&[], &[container("web", false)]),
                "running",
                "its container shop-web is left running",
            ),
            (
                web_app(),
                left(&[web], &[container("web", false)]),
                "running",
                "its container shop-web is left running",
            ),
            (
                web_app(),
                left(&[], &[container("web", true)]),
                "stopped",
                "its container shop-web is left asleep, not stopped",
            ),
            (task, left(&[], &[]), "not run", ""),
            (paused, left(&[], &[]), "paused", ""),
        ];
        said(cases);
    }

    #[test]
    fn what_nobody_can_say_or_still_stops_is_not_said_to_have_stopped() {
        let web = ("web".to_owned(), 7);
        let db = InstanceView {
            kind: "container".into(),
            ..web_app()
        };
        let silent = || Left {
            unknown: Some("it said nothing for 5s".into()),
            ..Left::default()
        };
        let waits = |names: &[&str]| Left {
            stopping: Some(names.iter().map(|n| (*n).to_owned()).collect()),
            ..Left::default()
        };
        let unproven = Left {
            unproven: vec![("web".into(), 9)],
            ..Left::default()
        };
        let unsure = Left {
            unsure: vec![("web".into(), "it may be another's".into())],
            ..Left::default()
        };
        let not_proven = "pid 9 may be left of it, but that is not proven (ps -p 9)";
        let cases = [
            (db.clone(), silent(), "unknown", NOT_SAID),
            (web_app(), silent(), "stopped", ""),
            (
                db.clone(),
                Left {
                    processes: vec![web],
                    ..silent()
                },
                "unknown",
                "left running (pid 7); the containers engine does not say",
            ),
            (web_app(), unproven, "unknown", not_proven),
            (db, unsure, "unknown", "it may be another's"),
            (web_app(), waits(&["web"]), "stopping", ""),
            (web_app(), waits(&["db"]), "stopped", ""),
        ];
        said(cases);
    }

    /// A database that somebody started without doze on what a cut first start left: that it runs is not hidden.
    #[test]
    fn what_runs_is_said_before_a_first_start_that_was_not_finished() {
        let db = InstanceView {
            kind: "container".into(),
            ..web_app()
        };
        let why = "the first start of web was not finished: it was stopped";
        for (up, note) in [
            (
                true,
                format!("its container shop-web is left running · {why}"),
            ),
            (false, why.to_owned()),
        ] {
            let mut r = Report::declared(vec![db.clone()], std::time::SystemTime::UNIX_EPOCH);
            let containers = up.then(|| container("web", false)).into_iter().collect();
            r.nobody_runs(&Left {
                containers,
                ..Left::default()
            });
            r.unfinished.insert("web".into(), why.into());
            let drawn = r.human(Paint::new(false));
            assert!(drawn.contains(&format!("  {note}")), "{drawn}");
        }
    }

    #[test]
    fn what_was_left_of_a_block_that_is_gone_is_said_too() {
        let mut r = Report::declared(Vec::new(), std::time::SystemTime::UNIX_EPOCH);
        r.nobody_runs(&Left {
            processes: vec![("old".into(), 9)],
            ..Left::default()
        });
        let want = "old, which is not in doze.hcl any more: left running (pid 9)";
        assert!(r.human(Paint::new(false)).contains(want));
    }
}
