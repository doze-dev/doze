//! What a stack says of a container it shares with others: its own view, with the state folded in from the one place
//! that owns it, doze's own daemon for shared containers. The app and the CLI both read both daemons, and both fold
//! here; nothing else puts the two together.

use crate::{GoDuration, InstanceView, Snapshot};

/// How the daemon that runs the shared containers stands. Whoever read it says so, once; what each container reads as then
/// is worked out here and nowhere else.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Stands {
    /// It says what each does.
    #[default]
    Answers,
    /// It does not run, and was stopped in an orderly way, or none ever ran: nothing starts it until an app needs it.
    Stopped,
    /// It does not run, and did not get to stop: the daemon of each stack that runs and uses one is starting it again.
    Crashed,
    /// It does not run, and its record cannot be read: why.
    Unread(String),
    /// It runs and does not answer: [`silence`].
    Silent(String),
    /// It starts or stops.
    Away,
}

/// What is said of that daemon, the process `pid`, when it does not answer, `why` in the client's words. The way out is its
/// pid: `doze down` ends a project's own daemon and never this one. The first line is enough beside a container.
#[must_use]
pub fn silence(pid: Option<u32>, why: &str) -> String {
    let who = pid.map(|pid| format!(" (pid {pid})")).unwrap_or_default();
    let who = format!("doze's daemon for shared containers{who} runs but does not answer");
    let Some(pid) = pid else {
        return format!("{who}: {why}\nTry again in a moment");
    };
    let first = match doze_os::identity::stopped(pid) {
        true => format!("It is suspended: kill -CONT {pid} lets it go on. Or else"),
        false => "Try again in a moment; if it stays so,".to_owned(),
    };
    format!(
        "{who}: {why}\n{first} kill -9 {pid} ends it: its containers run on, and it starts again when a project needs it"
    )
}

/// The daemon that runs the shared containers, as last read, or the record it left.
#[derive(Debug, Clone, Copy)]
pub struct Owner<'a> {
    pub stands: &'a Stands,
    pub instances: &'a [InstanceView],
    /// How long a container of it sits idle before it sleeps, when the container does not say.
    pub idle_timeout: GoDuration,
}

impl<'a> Owner<'a> {
    /// `said`: what it answered, or what its record has.
    #[must_use]
    pub fn new(stands: &'a Stands, said: &'a Snapshot) -> Owner<'a> {
        Owner {
            stands,
            instances: &said.instances,
            idle_timeout: said.idle_timeout,
        }
    }

    /// The word, and why, in place of the container's own state. `runs`: the stack that asks does; `known`: the container is
    /// among [`Owner::instances`]. `None`: its own state holds.
    ///
    /// A stack that runs keeps that daemon up, so one that was stopped all the same was stopped by somebody. With no such
    /// stack it ended because nobody needs it: its containers sleep.
    fn instead(&self, runs: bool, known: bool) -> Option<(&'static str, &'a str)> {
        let away = (doze_display::SHARED_MARK, "");
        let stopped = (doze_display::STOPPED, "");
        match self.stands {
            Stands::Answers => (!known).then_some(away),
            Stands::Away => (runs || !known).then_some(away),
            Stands::Crashed if runs => Some(away),
            Stands::Stopped if runs => Some(stopped),
            Stands::Crashed | Stands::Stopped => (!known).then_some(stopped),
            Stands::Unread(why) | Stands::Silent(why) => Some((doze_display::UNKNOWN, why)),
        }
    }
}

/// `view`, one stack's own, with what the owner says of the container: its state, its reason and every stack's
/// connections. While its daemon does not answer, the state is a word for that (`Owner::instead`): `shared`, which reads
/// "restarting", only while something does bring it back. `runs`: the stack does. A view that is not of a shared
/// container comes back as it was.
///
/// The stack's own error comes first: it says why this stack was started without the container, which its state, as good
/// as it may be for the others, would hide. The state is then the word `refused`.
///
/// Its memory and CPU are left out: they are not this stack's, and are shown once, in Containers.
#[must_use]
pub fn said(view: &InstanceView, runs: bool, owner: Owner<'_>) -> InstanceView {
    let mut out = view.clone();
    if view.shared.is_empty() {
        return out;
    }
    // Nothing the stack's own daemon might have said of these is a fact it owns.
    out.state = doze_display::SHARED_MARK.to_owned();
    (out.ram, out.cpu, out.conns) = (0, 0.0, 0);
    out.holders.clear();
    out.waits_for.clear();
    if !view.last_error.is_empty() {
        doze_display::REFUSED.clone_into(&mut out.state);
        return out;
    }
    let c = container(owner.instances, &view.shared);
    if let Some(c) = c {
        take(&mut out, c, owner.idle_timeout);
    }
    if let Some((word, why)) = owner.instead(runs, c.is_some()) {
        word.clone_into(&mut out.state);
        why.clone_into(&mut out.last_error);
    }
    out
}

/// What the owner says of the container `c`, into a stack's view of it.
fn take(out: &mut InstanceView, c: &InstanceView, idle_timeout: GoDuration) {
    out.state.clone_from(&c.state);
    out.disabled |= c.disabled;
    out.conns = c.conns;
    // A dependant there is no stack's business here; connections and what is done in the container are everybody's.
    out.holders = c
        .holders
        .iter()
        .filter(|h| matches!(h.kind.as_str(), "connection" | "session"))
        .cloned()
        .collect();
    out.started_at = c.started_at.clone();
    out.idle_since = c.idle_since.clone();
    out.idle_after = if c.idle_after.is_zero() {
        idle_timeout
    } else {
        c.idle_after
    };
    out.last_error.clone_from(&c.last_error);
    (out.restart_count, out.restart_max) = (c.restart_count, c.restart_max);
    out.next_restart = c.next_restart.clone();
    out.checks.clone_from(&c.checks);
    out.first_start.clone_from(&c.first_start);
    out.first_start_cut = c.first_start_cut;
    out.pulling.clone_from(&c.pulling);
    out.container.clone_from(&c.container);
    out.waits_for.clone_from(&c.waits_for);
    if !(c.kept_asleep_by.is_empty() && c.kept_asleep_while.is_empty()) {
        out.kept_asleep_by.clone_from(&c.kept_asleep_by);
        out.kept_asleep_while.clone_from(&c.kept_asleep_while);
    }
    out.unserved = c.unserved;
    for p in &mut out.ports {
        let its = c.ports.iter().find(|o| o.name == p.name);
        p.unopened = its.map_or(0, |o| o.unopened);
    }
    if !c.unreachable.is_empty() {
        out.nowhere(&c.unreachable);
    } else if out.address.is_empty() {
        out.address.clone_from(&c.address);
    }
}

/// The shared container called `name`, among the owner's. The name is all that tells two apart: two of them may run
/// one image.
#[must_use]
pub fn container<'a>(owner: &'a [InstanceView], name: &str) -> Option<&'a InstanceView> {
    owner.iter().find(|v| !name.is_empty() && v.name == name)
}

#[cfg(all(test, feature = "words"))]
#[path = "shared_tests.rs"]
mod tests;
