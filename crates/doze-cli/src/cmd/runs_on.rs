//! `doze sleep` with no daemon that answers. What a daemon that died left goes on without doze, awake: nobody can put it to
//! sleep, and "nothing is awake" would be a lie. Said as `doze status` and `doze down` tell it.

use crate::cmd::backup::listed;
use crate::diag::{Diagnostic, ids};
use doze_daemon::left_running::Left;
use std::collections::BTreeSet;

/// Why `sleep` of `names` (empty: of everything) did not do it, `left` being what runs without a daemon; `None`: nothing of
/// them is awake.
pub(crate) fn why(left: &Left, names: &[String]) -> Option<Diagnostic> {
    let asked = |block: &&String| names.is_empty() || names.contains(block);
    let refused = |what: String| Diagnostic::new(ids::DAEMON_REFUSED, what);
    if let Some(waits) = &left.stopping {
        let waits: Vec<String> = waits.iter().filter(asked).cloned().collect();
        return (!waits.is_empty()).then(|| {
            refused(format!(
                "doze is stopping, and {} may still run: nothing was put to sleep",
                listed(&waits)
            ))
            .fix("doze down waits for it")
        });
    }
    let processes = left.processes.iter().map(|(block, _)| block);
    let containers = left.containers.iter().filter(|c| !c.asleep);
    let runs: BTreeSet<&String> = processes.chain(containers.map(|c| &c.block)).collect();
    let runs: Vec<String> = runs.into_iter().filter(asked).cloned().collect();
    let doubts = doubts(left, asked);
    let what = match runs.is_empty() {
        false => format!(
            "doze is not running, but left {} running: nothing was put to sleep",
            listed(&runs)
        ),
        true if doubts.is_empty() => return None,
        true => {
            "doze is not running, and what it left may be awake: nothing was put to sleep".into()
        }
    };
    let d = doubts.into_iter().fold(refused(what), Diagnostic::note);
    Some(d.fix("doze down ends what is left; doze up starts doze again"))
}

/// What is not known of those `asked` for.
fn doubts(left: &Left, asked: impl Fn(&&String) -> bool) -> Vec<String> {
    let unproven = left.unproven.iter().filter(|(block, _)| asked(&block));
    let unproven = unproven.map(|(block, pid)| {
        format!("pid {pid} may be left of {block}, but that is not proven (ps -p {pid})")
    });
    let unsure = left.unsure.iter().filter(|(block, _)| asked(&block));
    let unsure = unsure.map(|(block, why)| format!("{block}: {why}"));
    unproven.chain(unsure).chain(left.unknown.clone()).collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use doze_daemon::left_running::LeftContainer;

    fn container(block: &str, asleep: bool) -> LeftContainer {
        LeftContainer {
            block: block.into(),
            container: format!("shop-{block}"),
            asleep,
        }
    }

    /// What is left, what is asked for, and what is said of it (empty: nothing is awake).
    #[test]
    fn nothing_is_awake_is_said_only_when_that_is_so() {
        let left = |processes: &[&str], containers: &[LeftContainer]| Left {
            processes: processes.iter().map(|b| ((*b).to_owned(), 7)).collect(),
            containers: containers.to_vec(),
            ..Left::default()
        };
        let api = left(&["api"], &[container("db", false)]);
        let unknown = Left {
            unknown: Some("the engine does not say".into()),
            ..Left::default()
        };
        let unproven = Left {
            unproven: vec![("api".into(), 7)],
            ..Left::default()
        };
        let unsure = Left {
            unsure: vec![("db".into(), "it may be another project's".into())],
            ..Left::default()
        };
        let stopping = Left {
            stopping: Some(vec!["db".into()]),
            ..Left::default()
        };
        let rows: [(&Left, &[&str], &str); 13] = [
            (&Left::default(), &[], ""),
            (&left(&[], &[container("db", true)]), &[], ""),
            (&api, &[], "left api and db running"),
            (&api, &["db"], "left db running"),
            (&api, &["web"], ""),
            (&unknown, &[], "may be awake"),
            (&unproven, &[], "may be awake"),
            (&unproven, &["db"], ""),
            (&unsure, &["db"], "may be awake"),
            (&unsure, &["api"], ""),
            (&stopping, &[], "db may still run"),
            (&stopping, &["api"], ""),
            (
                &left(&["api"], &[container("api", true)]),
                &[],
                "left api running",
            ),
        ];
        for (left, names, said) in rows {
            let names: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
            let why = why(left, &names);
            assert_eq!(why.is_none(), said.is_empty(), "{left:?} {names:?}");
            let why = why.map(|d| d.message).unwrap_or_default();
            assert!(why.contains(said), "{why}");
        }
    }
}
