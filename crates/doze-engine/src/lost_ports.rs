//! The ports that one start of a block lost, and who has them. A start whose port was lost is made again on another; once
//! may be chance. Lost again at once to the same program, it is none: nobody but the block was told either port. A
//! program can do that when its server runs apart from it, in a session and with an environment of its own, where nothing
//! shows any more who started it.
//!
//! | Who has the port that was lost                            | Then                                                  |
//! |-----------------------------------------------------------|-------------------------------------------------------|
//! | the second time one of the same name, or one that began   | it is the block's: ready, and who answers is said     |
//! | with this start                                           | (`LostPorts::again`)                                  |
//! | began with its start, and another start lost its port to  | it is of a start that was given up: ended             |
//! | one with the same command line but for the port           |                                                       |
//! | began with its start, and nothing more is known           | left, and said                                        |
//! | was there before, or is another block's, or a forwarder   | left                                                  |

use crate::exec::Grace;
use crate::stranger::Other;
use doze_module_proto::msg::run::Process;
use doze_os::listener::Whose;
use doze_os::process::{AGE_WITHIN, Ask, age, ask_recorded, kill_recorded};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// One that listened at a port which a start had lost.
#[derive(Debug, Clone)]
struct Seen {
    who: Other,
    /// What tells it from a later process of its number.
    mark: String,
    /// Its command line, with the port taken out.
    line: Vec<String>,
    /// Asked to end already.
    asked: bool,
}

/// What one start of a block has lost so far.
#[derive(Debug, Default)]
pub struct LostPorts {
    seen: Mutex<Vec<Seen>>,
    /// The ports, and the names of who had them, theirs too that began before.
    names: Mutex<Vec<(u16, String)>>,
}

impl LostPorts {
    /// Whether `other`, which has the port of a try that began at `since`, is the block's own: an earlier try lost its
    /// port too, to one of this name or this one is as young as the try.
    pub(crate) fn again(&self, other: &Other, since: Instant) -> bool {
        // A block that has just one port may lose that again and again to one stranger.
        let names = lock(&self.names);
        let mut before = names
            .iter()
            .filter(|(port, _)| *port != other.port)
            .peekable();
        before.peek().is_some()
            && (began_with(other.pid, since) || before.any(|(_, name)| *name == other.name))
    }

    /// The try of `of` that began at `since` has lost `port`, or was answered there by another: keeps who has it. It reads
    /// the process table: not for a runtime's worker.
    pub(crate) fn look(&self, port: u16, of: &[Process], since: Instant) {
        let Whose::Other(pid) = doze_os::listener::whose(port, &[]) else {
            return;
        };
        let name = crate::stranger::program(pid);
        let known = |p: &Process| !crate::stranger::is_dozes(pid, p);
        if crate::stranger::forwards(&name) || !of.iter().all(known) {
            return;
        }
        lock(&self.names).push((port, name.clone()));
        let mut seen = lock(&self.seen);
        // One that has several of the ports was told of them some other way.
        if seen.iter().any(|s| s.who.pid == pid) {
            seen.retain(|s| s.who.pid != pid);
            return;
        }
        let Some(mark) = doze_os::identity::mark(pid).filter(|_| began_with(pid, since)) else {
            return;
        };
        let who = Other { port, name, pid };
        seen.push(Seen {
            line: line(&who),
            who,
            mark,
            asked: false,
        });
    }

    /// Who is proven to be of a try that is over, each told once. `serves`: the port of the try that is ready.
    fn proven(&self, serves: Option<u16>) -> Vec<Seen> {
        let mut seen = lock(&self.seen);
        let all = seen.clone();
        let twice = |s: &Seen| {
            let mut others = all.iter().filter(|o| o.who.port != s.who.port);
            !s.line.is_empty() && others.any(|o| o.line == s.line)
        };
        let over = seen
            .iter_mut()
            .filter(|s| Some(s.who.port) != serves && !s.asked && twice(s));
        over.map(|s| {
            s.asked = true;
            s.clone()
        })
        .collect()
    }

    /// Ends what is proven to be left of the tries that are over, in its own time: nothing waits for it.
    pub(crate) fn end_left(&self, block: &str, of: &[Process], serves: Option<u16>) {
        let grace = of.iter().map(|p| Grace::Declared.of(p)).max();
        let grace = grace.unwrap_or_default();
        for left in self.proven(serves) {
            let block = block.to_owned();
            doze_os::task::spawn(async move { end(&block, &left, grace).await });
        }
    }

    /// The start is over: says who may be left of a try and could not be proven to be.
    pub(crate) fn say_left(&self, block: &str, serves: Option<u16>) {
        let seen = lock(&self.seen);
        let left = seen.iter().filter(|s| {
            let over = Some(s.who.port) != serves && !s.asked;
            over && is_still(s)
        });
        for s in left {
            tracing::warn!(
                "\"{block}\": {} listens at port {} since a start that was given up. doze cannot tell whether it is of \
                 \"{block}\": if it is, stop it (kill {})",
                s.who,
                s.who.port,
                s.who.pid
            );
        }
    }
}

fn lock<T>(of: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether `pid` is no older than `since`. One that the system tells no age of is not proven to be.
fn began_with(pid: u32, since: Instant) -> bool {
    age(pid).is_some_and(|age| age <= since.elapsed() + AGE_WITHIN)
}

/// The command line of `who` without its port; empty when it is not told.
fn line(who: &Other) -> Vec<String> {
    let port = who.port.to_string();
    let args = doze_os::identity::arguments(who.pid).unwrap_or_default();
    args.iter().map(|a| a.replace(&port, "PORT")).collect()
}

fn is_still(s: &Seen) -> bool {
    doze_os::identity::mark(s.who.pid).as_ref() == Some(&s.mark)
}

/// Asks it to end, and kills it when it is still there after `grace`.
async fn end(block: &str, left: &Seen, grace: Duration) {
    const LOOK: Duration = Duration::from_millis(100);
    let pid = left.who.pid;
    if !is_still(left) {
        return;
    }
    tracing::info!(
        "\"{block}\": stopping {}, left at port {} by a start that was given up",
        left.who,
        left.who.port
    );
    let mut said = ask_recorded(pid, Ask::Terminate);
    for until in [grace, Duration::from_secs(2)] {
        let since = Instant::now();
        while said.is_ok() && since.elapsed() < until {
            if !is_still(left) {
                return;
            }
            tokio::time::sleep(LOOK).await;
        }
        if is_still(left) {
            said = kill_recorded(pid);
        }
    }
    if is_still(left) {
        let why = said.err().map(|e| format!(": {e}")).unwrap_or_default();
        tracing::warn!("\"{block}\": {} still runs{why}", left.who);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(port: u16, pid: u32, line: &[&str]) -> Seen {
        Seen {
            who: Other {
                port,
                name: "node".into(),
                pid,
            },
            mark: String::new(),
            line: line.iter().map(|a| (*a).to_owned()).collect(),
            asked: false,
        }
    }

    fn proven(seen: Vec<Seen>, serves: Option<u16>) -> Vec<u32> {
        let lost = LostPorts {
            seen: Mutex::new(seen),
            ..LostPorts::default()
        };
        let pids = lost.proven(serves).iter().map(|s| s.who.pid).collect();
        assert!(lost.proven(serves).is_empty(), "each is told once");
        pids
    }

    /// A program that somebody started just before is not of the start, and one of the start is at any part of a second.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn only_what_is_as_young_as_the_start_began_with_it() {
        for _ in 0..5 {
            let before = Instant::now();
            let mut c = std::process::Command::new("/bin/sleep")
                .arg("30")
                .spawn()
                .unwrap();
            std::thread::sleep(Duration::from_millis(230));
            let (of_it, older) = (
                began_with(c.id(), before),
                began_with(c.id(), Instant::now()),
            );
            c.kill().unwrap();
            c.wait().unwrap();
            assert!(of_it, "it began with the start");
            assert!(!older, "it was there before");
        }
    }

    #[test]
    fn only_the_same_command_at_two_ports_is_proven() {
        let a = |port, pid| seen(port, pid, &["node", "server.js", "PORT"]);
        assert_eq!(proven(vec![a(1, 11)], None), [0; 0], "once may be chance");
        assert_eq!(proven(vec![a(1, 11), a(2, 12)], None), [11, 12]);
        assert_eq!(
            proven(vec![a(1, 11), a(2, 12)], Some(2)),
            [11],
            "not the one that serves"
        );
        let b = seen(2, 12, &["node", "other.js", "PORT"]);
        assert_eq!(proven(vec![a(1, 11), b], None), [0; 0]);
        let untold = |port, pid| seen(port, pid, &[]);
        assert_eq!(proven(vec![untold(1, 11), untold(2, 12)], None), [0; 0]);
    }
}
