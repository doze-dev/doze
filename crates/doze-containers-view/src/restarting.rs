//! A container that ends and is started again by its restart policy, over and over: between two tries the engine has it as
//! exited, which reads as if it were over. Every surface asks here whether it is between tries.

use crate::invocation::Invocation;
use crate::{Container, Line};
use doze_containers_proto::control::{ContainerPhase, NeedsYouView};
use doze_runspec::RestartPolicy;

/// Takes from the engine's notices how often each of `all` failed lately ([`crate::Container::failures`]).
pub fn tell(all: &mut [Container], notices: &[NeedsYouView]) {
    for c in all {
        let mut of_it = notices
            .iter()
            .filter(|n| n.kind == "container-keeps-exiting" && n.subject == c.id && !n.cleared);
        c.failures = of_it
            .find_map(|n| n.details.get("times")?.parse().ok())
            .unwrap_or(0);
    }
}

/// Whether `c` has exited and the engine is about to start it again: its policy says so, and nobody stopped it.
#[must_use]
pub fn is(c: &Container) -> bool {
    ended_by_itself(c)
        && match c.request.restart {
            RestartPolicy::No => false,
            RestartPolicy::Always | RestartPolicy::UnlessStopped => c.exit_code.is_some(),
            RestartPolicy::OnFailure { max_retries: 0 } => failed(c),
            // Its tries may be used up, which the engine does not say: only while it says that it keeps failing, and not
            // more often than it is tried.
            RestartPolicy::OnFailure { max_retries } => {
                failed(c) && (1..=max_retries).contains(&c.failures)
            }
        }
}

fn failed(c: &Container) -> bool {
    c.exit_code.is_some_and(|code| code != 0)
}

fn ended_by_itself(c: &Container) -> bool {
    let down = crate::container::phase(c) == ContainerPhase::Exited;
    down && !c.stopped_by.as_deref().is_some_and(|by| !by.is_empty())
}

/// How often at most `c`, which failed, is started again (`on-failure:3`): whether it will be again is then for the engine to
/// say. `None`: its policy has no such number, or it did not fail, and [`is`] knows.
#[must_use]
pub fn tries(c: &Container) -> Option<u32> {
    match c.request.restart {
        RestartPolicy::OnFailure { max_retries } if max_retries > 0 => {
            (ended_by_itself(c) && failed(c)).then_some(max_retries)
        }
        _ => None,
    }
}

/// `restarting (1)`, with the code it last ended with; `None` unless it [`is`] between tries.
#[must_use]
pub fn state(c: &Container) -> Option<String> {
    let code = c.exit_code.filter(|_| is(c))?;
    Some(format!("restarting ({code})"))
}

/// Under a list: `api failed 5 times in the last minute and is started again each time. See why: dzc logs api`, also
/// while a try of it runs.
#[must_use]
pub fn note(c: &Container, inv: &Invocation) -> Option<Line> {
    if c.failures == 0 || c.request.restart == RestartPolicy::No {
        return None;
    }
    let (name, n) = (&c.name, c.failures);
    if tries(c).is_some_and(|most| n > most) {
        return Some(
            Line::of(format!(
                "{name} failed {n} times in the last minute and is not started again. See why: "
            ))
            .cool(inv.cmd(&format!("logs {name}"))),
        );
    }
    Some(
        Line::of(format!(
            "{name} failed {n} times in the last minute and is started again each time. See why: "
        ))
        .cool(inv.cmd(&format!("logs {name}")))
        .text(", or end it: ")
        .cool(inv.cmd(&format!("stop {name}"))),
    )
}

#[cfg(test)]
#[path = "restarting_tests.rs"]
mod tests;
