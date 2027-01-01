//! A first start whose block has another check by now: the likeliest mistake in a new block is a wrong `ready` line, and a
//! `doze up` that restarts for the corrected one would cut the first start, and refuse what is left. But `ready` is doze's
//! own question, and no part of the container. So the run that is there is asked the new one before anything is stopped.
//!
//! | The block now                                          | Its first start                                       |
//! |--------------------------------------------------------|-------------------------------------------------------|
//! | makes another container (image, `env`, a volume, …)    | is not asked: only a restart brings that              |
//! | has another `ready`, `ready_timeout` or `port` alone   | is asked: its new check, and that its new port listens, or one of its image's when it names none |
//! | the same, and no port can show that it is finished     | is not asked: a check alone proves nothing (`no_port.rs`) |
//! | the same, and both are so                              | is finished                                           |
//! | the same, and one is not yet                           | goes on, and is asked again                           |

use super::fresh_look::is_heard;
use super::no_port::{exposed, of_image};
use super::ready_words::without_command;
use super::unfinished;
use super::{ContainerPlanner, engine};
use doze_containers_proto::control::{Answer, ContainerView, Op, ReadyState};
use std::time::{Duration, Instant};

/// How long the new check has at once. The engine goes on with it, and says how it went when it is asked again.
const ASKS: Duration = Duration::from_millis(700);

/// What a first start is by its block as it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum JudgedAgain {
    /// Nothing was asked.
    Another,
    Finished,
    /// Why not, in words that go on after its name.
    NotYet(String),
}

impl ContainerPlanner {
    /// Asks the first start that runs what its block, which `now` is of, asks by now (blocking, for a moment). One that is
    /// finished by that is noted so.
    ///
    /// # Errors
    /// The engine does not say, or it cannot be written down.
    pub(crate) fn judged_again(&self, now: &ContainerPlanner) -> Result<JudgedAgain, String> {
        let its = self.all_its();
        let marks = self.first.marks(&its);
        let (ports, named) = match now.port() {
            Some(port) => (vec![port], format!("its port {port}")),
            None => {
                let ports = exposed(&marks);
                let named = of_image(&ports);
                (ports, named)
            }
        };
        if !self.is_made_as(now) || ports.is_empty() {
            return Ok(JudgedAgain::Another);
        }
        let sets_up = |m: &&unfinished::Mark| unfinished::sets_up(std::slice::from_ref(*m));
        let run = marks.iter().find(sets_up).map(|m| m.run.clone());
        let Some(run) = run.filter(|run| !run.is_empty()) else {
            return Ok(JudgedAgain::Another);
        };
        let up = |v: Option<ContainerView>| v.filter(|v| self.is_up_in(v, &run));
        let Some(before) = up(engine::found(&self.socket, &self.want)?) else {
            return Ok(JudgedAgain::Another);
        };
        if let Err(why) = self.passes(now)? {
            return Ok(JudgedAgain::NotYet(why));
        }
        // After its check: the server that runs the scripts of a first start passes one too.
        match is_heard(&self.socket, &before, &ports) {
            Some(true) => {}
            Some(false) => {
                let why = format!("nothing listens on {named} for others yet");
                return Ok(JudgedAgain::NotYet(why));
            }
            // An engine that does not say what is open: nothing but the check speaks for it then.
            None => return Ok(JudgedAgain::Another),
        }
        // What was asked is of the run that is there before and after.
        if up(engine::found(&self.socket, &self.want)?).is_none() {
            return Ok(JudgedAgain::Another);
        }
        self.is_ready_now();
        match self.is_unfinished() {
            false => Ok(JudgedAgain::Finished),
            true => Err("that its first start is finished could not be written down".into()),
        }
    }

    /// Whether `now` makes the same container: only how it is judged, and the port that doze fronts, may differ.
    fn is_made_as(&self, now: &ContainerPlanner) -> bool {
        let mut want = now.want.clone();
        want.port = self.want.port;
        want.env_unread.is_none() && want.fingerprint() == self.want.fingerprint()
    }

    /// Whether the check of `now` passes in its container; what is missing otherwise.
    fn passes(&self, now: &ContainerPlanner) -> Result<Result<(), String>, String> {
        // A port is all it asks for.
        if now.want.ready.as_ref().is_none_or(|p| p.kind == "tcp") {
            return Ok(Ok(()));
        }
        let ask = Op::ContainerReady {
            container: self.want.container.clone(),
            by: Some(now.want.judged()),
        };
        let mut c = engine::connect(&self.socket)?;
        c.give_up_at(Instant::now() + ASKS);
        let said = match c.call(ask) {
            Ok(Answer::Container(v)) => Some(*v),
            // It holds the answer back until it knows.
            _ => engine::found(&self.socket, &self.want)?,
        };
        let ready = said.and_then(|v| v.ready);
        Ok(match ready.map(|r| (r.state, r.why)) {
            Some((ReadyState::Ready, _)) => Ok(()),
            Some((ReadyState::NotReady, Some(why))) => Err(without_command(&why, &now.want)),
            _ => Err("its new `ready` check has not passed yet".into()),
        })
    }
}

#[cfg(test)]
#[path = "judged_again_tests.rs"]
mod tests;
