//! `doze reset db` for a shared container: this stack's part of it alone. What uses the part is stopped first and woken
//! after, because its tables are gone while the server is not: an app that ran on would go on against an empty
//! database, and nothing would run its migrations.
//!
//! [`Gate`] closes the way in for that long. A start asks for its part before anything else ([`super::using`]), so one
//! that began before the gate closed is stopped here, and one that begins after it waits for the new part.

use super::using::Part;
use crate::Daemon;
use crate::unary::failed;
use doze_control::Response;
use doze_engine::Cause;
use std::sync::Arc;
use tokio::sync::watch;

/// Whether this stack's part may be used, and how often it was closed.
#[derive(Debug)]
pub(super) struct Gate(watch::Sender<Way>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Way {
    closed: bool,
    times: u64,
}

/// Closed until this is dropped.
struct Closed(Arc<Part>);

impl Gate {
    pub(super) fn new() -> Gate {
        Gate(watch::Sender::new(Way::default()))
    }

    /// What `ask` answers, asked while the gate is open: an answer the gate closed under is thrown away, and asked for
    /// again when it is open.
    pub(super) async fn through<T, F: Future<Output = T>>(&self, ask: impl Fn() -> F) -> T {
        let mut way = self.0.subscribe();
        loop {
            // The sender is this gate's own, so it cannot be gone.
            let from = match way.wait_for(|w| !w.closed).await {
                Ok(open) => open.times,
                Err(_) => 0,
            };
            let said = ask().await;
            let now = *self.0.borrow();
            if !now.closed && now.times == from {
                return said;
            }
        }
    }

    fn close(&self) {
        self.0.send_modify(|w| {
            w.closed = true;
            w.times += 1;
        });
    }

    fn open(&self) {
        self.0.send_modify(|w| w.closed = false);
    }
}

impl Drop for Closed {
    fn drop(&mut self) {
        self.0.gate.open();
    }
}

/// The `reset` op for `part`: its data goes, and what ran on it runs again on the new one. It ends when it is done, also
/// when the client that asked has gone.
pub(crate) async fn reset(d: &Daemon, part: Arc<Part>) -> Response {
    let held = match d.claim(part.block(), "reset") {
        Ok(held) => held,
        Err(why) => return failed(&why, ""),
    };
    let owned = d.clone();
    let job = tokio::spawn(async move {
        let _held = held;
        renew(&owned, part).await
    });
    match job.await {
        Ok(Ok(())) => Response {
            ok: true,
            ..Response::default()
        },
        Ok(Err(why)) => failed(&why, ""),
        Err(e) => failed(&format!("the reset ended before it was done: {e}"), ""),
    }
}

async fn renew(d: &Daemon, part: Arc<Part>) -> Result<(), String> {
    let e = d.engine();
    let (block, shared) = (part.block().to_owned(), part.ask.image.clone());
    part.gate.close();
    let closed = Closed(part.clone());
    let stopped = match stop_users(d, &block).await {
        Ok(stopped) => stopped,
        Err((stopped, why)) => {
            let stay = stay_stopped(&stopped);
            return Err(format!(
                "nothing in the shared {shared} was reset: {why}{stay}"
            ));
        }
    };
    if let Err(why) = part.renewed().await {
        let stay = stay_stopped(&stopped);
        return Err(format!(
            "the reset of {block} did not finish: {why}{stay}. Try again: doze reset {block}"
        ));
    }
    drop(closed);
    let mut failures = Vec::new();
    for name in stopped {
        if let Err(why) = e.wake(&name, Cause::Command).await {
            failures.push(format!("{name}: {why}"));
        }
    }
    match failures.is_empty() {
        true => Ok(()),
        false => Err(format!(
            "{}'s data in the shared {shared} was reset, but not everything that uses it started again: {}",
            part.ask.stack,
            failures.join("; ")
        )),
    }
}

pub(super) fn stay_stopped(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => format!(". {one} was stopped and stays stopped"),
        all => format!(". {} were stopped and stay stopped", all.join(", ")),
    }
}

/// As [`stay_stopped`], of those that are woken when what they use is back.
pub(super) fn stopped_until(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => format!(". {one} was stopped until it is back"),
        all => format!(". {} were stopped until it is back", all.join(", ")),
    }
}

/// Stops everything that uses `block`, awake or on its way there; the ones that were, tasks left out: a task runs again
/// when what needs it starts. On a failure also why.
pub(super) async fn stop_users(
    d: &Daemon,
    block: &str,
) -> Result<Vec<String>, (Vec<String>, String)> {
    let e = d.engine();
    let mut stopped = Vec::new();
    for name in e.stack().users_of(block) {
        let up = e.get(&name).is_some_and(|i| {
            use doze_engine::State::{Active, Booting, Crashing, Idle};
            matches!(i.state, Active | Idle | Booting | Crashing)
        });
        if !up {
            continue;
        }
        if let Err(why) = e.stop(&name, Cause::Command).await {
            return Err((stopped, format!("{name} could not be stopped: {why}")));
        }
        if !e.is_task(&name) {
            stopped.push(name);
        }
    }
    Ok(stopped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[tokio::test(start_paused = true)]
    async fn an_answer_from_before_the_gate_closed_is_not_used() {
        let gate = Arc::new(Gate::new());
        let asked = Arc::new(AtomicUsize::new(0));
        let going = tokio::spawn({
            let (gate, asked) = (gate.clone(), asked.clone());
            async move {
                let ask = || async {
                    let n = asked.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_secs(10)).await;
                    n
                };
                gate.through(ask).await
            }
        });
        tokio::time::sleep(Duration::from_secs(5)).await;
        gate.close();
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(asked.load(Ordering::SeqCst), 1, "it waits at the gate");
        gate.open();
        assert_eq!(going.await.ok(), Some(1), "the second answer");
    }

    /// Closed and opened again while the question was out: the answer is of the part that is gone.
    #[tokio::test(start_paused = true)]
    async fn an_answer_the_gate_closed_and_opened_under_is_not_used_either() {
        let gate = Arc::new(Gate::new());
        let asked = AtomicUsize::new(0);
        let ask = || async {
            let n = asked.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_secs(10)).await;
            n
        };
        let shut = async {
            tokio::time::sleep(Duration::from_secs(5)).await;
            gate.close();
            gate.open();
        };
        let (said, ()) = tokio::join!(gate.through(ask), shut);
        assert_eq!(said, 1);
    }

    #[test]
    fn what_stays_stopped_is_named() {
        assert_eq!(stay_stopped(&[]), "");
        assert_eq!(
            stay_stopped(&["api".into()]),
            ". api was stopped and stays stopped"
        );
        assert_eq!(
            stay_stopped(&["api".into(), "web".into()]),
            ". api, web were stopped and stay stopped"
        );
    }
}
