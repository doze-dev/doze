//! `doze status` of a stack that no daemon runs: what each instance is then.
//!
//! | The instance                                        | Its state   | Its note                                            |
//! |-----------------------------------------------------|-------------|-----------------------------------------------------|
//! | nothing of it runs                                  | `stopped`   |                                                     |
//! | a daemon that died left its processes               | `running`   | `left running (pid 4711)`                           |
//! | the same, and its container is up                   | `running`   | `its container shop-db is left running`             |
//! | its container sleeps in the containers engine       | `stopped`   | `its container shop-db is left asleep, not stopped` |
//! | a task, one that is switched off, a shared container whose state is known | its own | |

use super::status::Report;
use crate::paint::Paint;
use crate::stack::Stack;
use doze_config::Config;
use doze_control::words;
use doze_daemon::left_running::{self, Left};
use doze_display::Look;

/// What runs for `stack` without a daemon. Nothing is looked for while something has the daemon's lock: what runs is
/// that one's.
pub(crate) fn left(stack: &Stack, cfg: &Config) -> Left {
    match doze_daemon::lock_holder(stack.key.dir()) {
        doze_daemon::LockHolder::Nobody => left_running::look(stack.key.dir(), Some(cfg)),
        _ => Left::default(),
    }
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
        for v in &mut self.views {
            let look = if runs.contains(v.name.as_str()) {
                Look::Running
            } else {
                Look::Stopped
            };
            if v.state.is_empty() && words::look(v) == Look::Asleep {
                look.word().clone_into(&mut v.state);
            }
        }
    }

    /// The lines above the table.
    pub(crate) fn not_running(&self, p: Paint) -> String {
        let said = match self.left.is_empty() {
            true => p.dim("doze is not running · doze up starts it"),
            false => p.warn(
                "doze is not running, but left something running · doze down ends it · doze up starts doze again",
            ),
        };
        format!("{said}\n\n")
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use doze_control::InstanceView;
    use doze_daemon::left_running::LeftContainer;

    fn container(block: &str, asleep: bool) -> LeftContainer {
        LeftContainer {
            block: block.into(),
            container: format!("shop-{block}"),
            asleep,
        }
    }

    /// Every state of the module's table.
    #[test]
    fn each_instance_says_what_it_is_without_a_daemon() {
        let web = ("web".to_owned(), 7);
        let on = |name: &str| InstanceView {
            name: name.into(),
            kind: "app".into(),
            ..InstanceView::default()
        };
        let task = InstanceView {
            kind: "task".into(),
            ..on("web")
        };
        let paused = InstanceView {
            paused: true,
            ..on("web")
        };
        let left = |processes: &[(String, u32)], containers: &[LeftContainer]| Left {
            processes: processes.to_vec(),
            containers: containers.to_vec(),
        };
        let more = ("web".to_owned(), 8);
        let cases = [
            (on("web"), left(&[], &[]), "stopped", ""),
            (
                on("web"),
                left(std::slice::from_ref(&web), &[]),
                "running",
                "left running (pid 7)",
            ),
            (
                on("web"),
                left(&[web.clone(), more], &[]),
                "running",
                "left running (pid 7, 8)",
            ),
            (
                on("web"),
                left(&[], &[container("web", false)]),
                "running",
                "its container shop-web is left running",
            ),
            (
                on("web"),
                left(&[web], &[container("web", false)]),
                "running",
                "its container shop-web is left running",
            ),
            (
                on("web"),
                left(&[], &[container("web", true)]),
                "stopped",
                "its container shop-web is left asleep, not stopped",
            ),
            (task, left(&[], &[]), "not run", ""),
            (paused, left(&[], &[]), "paused", ""),
        ];
        for (view, left, word, note) in cases {
            let mut r = Report::declared(vec![view], std::time::SystemTime::UNIX_EPOCH);
            r.nobody_runs(&left);
            let said = r.left.get("web").map_or("", String::as_str);
            assert_eq!(
                (words::look(&r.views[0]).word(), said),
                (word, note),
                "{left:?}"
            );
            let drawn = r.human(Paint::new(false));
            assert_eq!(drawn.contains("doze down ends it"), !note.is_empty());
            assert!(drawn.contains(note), "{drawn}");
        }
    }

    #[test]
    fn what_was_left_of_a_block_that_is_gone_is_said_too() {
        let mut r = Report::declared(Vec::new(), std::time::SystemTime::UNIX_EPOCH);
        r.nobody_runs(&Left {
            processes: vec![("old".into(), 9)],
            containers: Vec::new(),
        });
        let want = "old, which is not in doze.hcl any more: left running (pid 9)";
        assert!(r.human(Paint::new(false)).contains(want));
    }
}
