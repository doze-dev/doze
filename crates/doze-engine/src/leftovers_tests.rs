#![allow(clippy::unwrap_used, clippy::panic)]
use super::*;
use doze_os::process::Ask;
use std::time::Duration;

const PID: u32 = 4242;
const MARK: &str = "boot-1:9000";
const TOKEN: &str = "ab-12";

/// What a record holds that proves its process.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Kept {
    /// This build's: a mark and a token.
    MarkAndToken,
    /// A mark, no token.
    MarkOnly,
    /// An older doze's: the start in seconds.
    StartOnly,
    /// The pid alone.
    PidOnly,
}

/// How what was read of the pid's holder compares with the record.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Reads {
    Same,
    Other,
    Unreadable,
}

/// Whether the token is found in a process's environment.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Token {
    Carried,
    Missing,
    Unreadable,
}

const PRESENCES: [Presence; 3] = [Presence::Here, Presence::NotOurs, Presence::Gone];
const KEPT: [Kept; 4] = [
    Kept::MarkAndToken,
    Kept::MarkOnly,
    Kept::StartOnly,
    Kept::PidOnly,
];
const READS: [Reads; 3] = [Reads::Same, Reads::Other, Reads::Unreadable];
const TOKENS: [Token; 3] = [Token::Carried, Token::Missing, Token::Unreadable];

fn record(kept: Kept) -> Read {
    Read {
        pid: PID,
        spawned: (kept != Kept::PidOnly).then_some(1_000),
        ask: Ask::Terminate,
        grace: Duration::from_secs(8),
        mark: matches!(kept, Kept::MarkAndToken | Kept::MarkOnly).then(|| MARK.to_owned()),
        token: (kept == Kept::MarkAndToken).then(|| TOKEN.to_owned()),
        named: 0,
    }
}

fn carried(t: Token) -> Option<bool> {
    match t {
        Token::Carried => Some(true),
        Token::Missing => Some(false),
        Token::Unreadable => None,
    }
}

/// One row: every fact the rule reads.
#[derive(Debug, Clone, Copy)]
struct Row {
    kept: Kept,
    leader: Presence,
    reads: Reads,
    group: Presence,
    token: Token,
    before_boot: bool,
    members_known: bool,
}

fn seen(r: Row) -> Seen {
    let here = r.leader == Presence::Here;
    Seen {
        before_boot: r.before_boot,
        leader: r.leader,
        mark: match r.reads {
            Reads::Same if here => Some(MARK.to_owned()),
            Reads::Other if here => Some("boot-1:9999".to_owned()),
            _ => None,
        },
        started: match r.reads {
            Reads::Same if here => Some(1_003),
            Reads::Other if here => Some(5_000),
            _ => None,
        },
        group: r.group,
        // Two members: one that may carry the token, one that never does.
        members: r
            .members_known
            .then(|| vec![(PID + 1, carried(r.token)), (PID + 2, Some(false))]),
    }
}

fn rows() -> Vec<Row> {
    let mut out = Vec::new();
    for kept in KEPT {
        for leader in PRESENCES {
            for reads in READS {
                for group in PRESENCES {
                    for token in TOKENS {
                        for before_boot in [false, true] {
                            for members_known in [false, true] {
                                out.push(Row {
                                    kept,
                                    leader,
                                    reads,
                                    group,
                                    token,
                                    before_boot,
                                    members_known,
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

/// Whether the facts of `r` prove the leader, said apart from the rule: by its mark, whatever the clocks say; or
/// (an older record) by its start, when the record is of this boot.
fn leader_proven(r: Row) -> bool {
    match r.kept {
        Kept::MarkAndToken | Kept::MarkOnly => r.reads == Reads::Same,
        Kept::StartOnly => r.reads == Reads::Same && !r.before_boot,
        Kept::PidOnly => false,
    }
}

/// Every combination of what a record holds and what the system says: nothing is ever signalled without proof.
#[test]
fn nothing_is_signalled_without_proof_in_any_state() {
    let all = rows();
    assert_eq!(all.len(), 4 * 3 * 3 * 3 * 3 * 2 * 2);
    for r in all {
        let verdict = judge(&record(r.kept), &seen(r));
        match &verdict {
            Verdict::Leader => {
                assert_eq!(r.leader, Presence::Here, "{r:?}");
                assert!(leader_proven(r), "{r:?}: the leader was not proven");
            }
            Verdict::Members(pids) => {
                assert_eq!(
                    (r.leader, r.group),
                    (Presence::Gone, Presence::Here),
                    "{r:?}"
                );
                assert_eq!(r.kept, Kept::MarkAndToken, "{r:?}: no token, no member");
                assert!(r.members_known && r.token == Token::Carried, "{r:?}");
                assert_eq!(pids, &[PID + 1], "{r:?}: only the member that carries it");
            }
            Verdict::Gone => {
                // The record goes only when its tree is provably not running, never on what a clock says: only a
                // mark proves another process, and a start that differs may be a stepped clock.
                let stranger = r.leader == Presence::NotOurs
                    || (r.leader == Presence::Here
                        && r.reads == Reads::Other
                        && matches!(r.kept, Kept::MarkAndToken | Kept::MarkOnly));
                let nothing = r.leader == Presence::Gone && r.group == Presence::Gone;
                assert!(stranger || nothing, "{r:?}");
            }
            Verdict::Unproven(pids) => {
                assert!(!pids.is_empty(), "{r:?}: it names what to look at");
                assert!(
                    r.leader == Presence::Here || r.group != Presence::Gone,
                    "{r:?}: something is there"
                );
            }
        }
        // The other way: whatever is proven is acted on, so the rule is not simply "never".
        if r.leader == Presence::Here && leader_proven(r) {
            assert_eq!(verdict, Verdict::Leader, "{r:?}");
        }
    }
}

fn row() -> Row {
    Row {
        kept: Kept::MarkAndToken,
        leader: Presence::Gone,
        reads: Reads::Unreadable,
        group: Presence::Here,
        token: Token::Carried,
        before_boot: false,
        members_known: true,
    }
}

/// The cases a person would name, each with its answer.
#[test]
fn the_named_cases() {
    let said = |r: Row| judge(&record(r.kept), &seen(r));
    // The leader died and its children live on in its group: only the one that carries the token.
    assert_eq!(said(row()), Verdict::Members(vec![PID + 1]));
    // The same group with no token in the record (an older doze's): a stranger's group cannot be told from ours.
    let old = Row {
        kept: Kept::StartOnly,
        ..row()
    };
    assert_eq!(said(old), Verdict::Unproven(vec![PID + 1, PID + 2]));
    // A script took the number, started servers in its group and left: none of them carries the token.
    let stranger = Row {
        token: Token::Missing,
        ..row()
    };
    assert_eq!(said(stranger), Verdict::Unproven(vec![PID + 1, PID + 2]));
    // The group could not be listed: the recorded pid is named, nothing signalled.
    let unlisted = Row {
        members_known: false,
        ..row()
    };
    assert_eq!(said(unlisted), Verdict::Unproven(vec![PID]));
    // A group of another user's processes is not ours to signal.
    let theirs = Row {
        group: Presence::NotOurs,
        ..row()
    };
    assert!(matches!(said(theirs), Verdict::Unproven(_)));
    // The number went to another process: the record goes and that process is left alone.
    let reused = Row {
        leader: Presence::Here,
        reads: Reads::Other,
        ..row()
    };
    assert_eq!(said(reused), Verdict::Gone);
    // A record with no mark, written before the machine started by the clock, with the same number alive and even
    // the same start: never signalled. Nor forgotten: after a forward step of the clock every record reads so, and
    // this may be a running server.
    let before = Row {
        kept: Kept::StartOnly,
        leader: Presence::Here,
        reads: Reads::Same,
        before_boot: true,
        ..row()
    };
    assert_eq!(said(before), Verdict::Unproven(vec![PID]));
    // With a mark the clocks are not asked: the mark is of one boot.
    let before_marked = Row {
        leader: Presence::Here,
        reads: Reads::Same,
        before_boot: true,
        ..row()
    };
    assert_eq!(said(before_marked), Verdict::Leader);
    // The mark cannot be read and the pid's holder carries the token: that it is of the tree does not make it the
    // leader of the group that would be signalled.
    let markless_now = Row {
        leader: Presence::Here,
        reads: Reads::Unreadable,
        token: Token::Carried,
        ..row()
    };
    assert_eq!(said(markless_now), Verdict::Unproven(vec![PID]));
    // A record with no mark whose process seems to have started at another time: the clock may have been stepped
    // under a running server, so it is neither signalled nor forgotten.
    let stepped = Row {
        kept: Kept::StartOnly,
        leader: Presence::Here,
        reads: Reads::Other,
        ..row()
    };
    assert_eq!(said(stepped), Verdict::Unproven(vec![PID]));
    // A failed look at a live process keeps its record for the next sweep.
    let unread = Row {
        kept: Kept::StartOnly,
        leader: Presence::Here,
        reads: Reads::Unreadable,
        ..row()
    };
    assert_eq!(said(unread), Verdict::Unproven(vec![PID]));
}

/// A record whose writing was cut short (a full disk, a daemon killed meanwhile) was deleted, and nobody heard of the
/// database that may still run: a second one then started on its data.
#[test]
fn a_record_that_does_not_read_stays_and_is_named() {
    if !doze_os::process::sweep_needed() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("backend-kafka.pid");
    for cut in ["", "12", "not a pid\n"] {
        std::fs::write(&file, cut).unwrap();
        let mut said = Vec::new();
        assert!(
            sweep(d.path(), &crate::graph::Holds::default(), &mut |l| said
                .push(l))
            .is_empty()
        );
        assert!(file.exists(), "{cut:?}");
        assert!(
            said.iter()
                .any(|l| l.contains("\"kafka\"") && l.contains("backend-kafka.pid")),
            "{cut:?}: {said:?}"
        );
    }
    // Written before the machine started: whatever it was of is gone.
    let long_ago = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    let open = std::fs::OpenOptions::new().write(true).open(&file).unwrap();
    open.set_modified(long_ago).unwrap();
    let mut said = Vec::new();
    sweep(d.path(), &crate::graph::Holds::default(), &mut |l| {
        said.push(l)
    });
    assert!(!file.exists() && said.is_empty(), "{said:?}");
}
