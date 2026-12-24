//! What of this stack uses a shared container, stopped. The container is another daemon's, so nothing tells an app that is
//! awake that its database is another one now, or that somebody else listens where it was: only stopping it does.

use crate::Daemon;
use doze_engine::Cause;

/// Said of what was stopped, and is not woken again by itself.
pub(super) fn stay_stopped(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => format!(". {one} was stopped and stays stopped"),
        all => format!(". {} were stopped and stay stopped", all.join(", ")),
    }
}

/// Said of what is woken when what it uses is back.
pub(super) fn stopped_until(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => format!(". {one} was stopped until it is back"),
        all => format!(". {} were stopped until it is back", all.join(", ")),
    }
}

/// Stops everything that uses `block`, awake or on its way there, each killed when it does not end in its grace. The ones
/// that were, tasks left out: a task runs again when what needs it starts. On a failure also why.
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
        // One that is no longer up may still be ending.
        if let Err(why) = e.stop_whole(&name, Cause::Command).await {
            return Err((stopped, format!("{name} could not be stopped: {why}")));
        }
        if up && !e.is_task(&name) {
            stopped.push(name);
        }
    }
    Ok(stopped)
}

#[cfg(test)]
mod tests {
    use super::*;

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
