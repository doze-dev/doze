//! Verbs and module actions, each on a short-lived connection of its own, so a long verb never holds up the stream.
//! They block the caller: the UI calls them from a background task.
#![allow(
    clippy::disallowed_methods,
    reason = "a verb: the app runs it with `aside`"
)]

use super::Hub;
use crate::error::Error;
use crate::stack::lock;
use doze_control::{Client, Verb};
use doze_projects::StackKey;
use std::time::Duration;

/// How long a verb or an action may take, as the Go hub allowed.
pub const VERB_TIMEOUT: Duration = Duration::from_secs(30);

/// How long a reset may take: a database is given its time to stop, then its container and volumes go.
const RESET_TIMEOUT: Duration = Duration::from_secs(120);

impl Hub {
    /// Runs a verb on one running stack and waits for it. While the daemon is not answering it refuses at once, as
    /// the dash did: dialling would hang and then say something worse (Go `Do`).
    ///
    /// A sleep or an off of one of the stack's containers is done when the engine says so: it is read again after
    /// the daemon answered ([`Hub::stack_followed`]), and one still awake is said, never shown as done.
    pub fn verb(&self, key: &StackKey, verb: Verb, target: &str) -> Result<(), Error> {
        match self.live_client(key)?.dial()?.run_verb(verb, target) {
            // It goes on, and its row says how far the image is.
            Err(doze_control::Error::Timeout(_)) if self.waits_for_image(key, verb, target) => {
                return Ok(());
            }
            done => done.map_err(|e| goes_on(verb, target, e))?,
        }
        self.stack_followed(key, verb, target)
            .map_err(Error::NotDone)
    }

    /// Whether `verb` starts something of the stack that waits for an image on its way.
    fn waits_for_image(&self, key: &StackKey, verb: Verb, target: &str) -> bool {
        let starts = matches!(verb, Verb::Wake | Verb::Up | Verb::Restart | Verb::Task);
        let st = self.stack(key).filter(|_| starts);
        st.is_some_and(|st| doze_display::waits_for_image(&st.words(), target).is_some())
    }

    /// Runs a module's action on an instance (cancel a query, produce a message) and returns what it said (Go
    /// `Admin`).
    pub fn admin(
        &self,
        key: &StackKey,
        inst: &str,
        action: &str,
        resource: &str,
        input: &str,
    ) -> Result<String, Error> {
        let said = self
            .live_client(key)?
            .dial()?
            .admin(inst, action, resource, input);
        said.map_err(|e| match e {
            doze_control::Error::Timeout(limit) => Error::StillRunning(format!(
                "{inst} is still at it after {} s and goes on",
                limit.as_secs()
            )),
            e => e.into(),
        })
    }

    /// What a reset of the container block `name` would delete and leave. A refusal (its volume mounted elsewhere,
    /// the engine not answering) and a daemon whose reset would leave its volumes are errors: there is nothing to ask.
    pub fn reset_plan(&self, key: &StackKey, name: &str) -> Result<doze_display::Reset, Error> {
        let plan = self.live_client(key)?.dial()?.reset_plan(name);
        resettable(name, plan.map_err(Error::from))
    }

    /// Resets `name`, of nothing but what was `agreed` to ([`Hub::reset_plan`]'s names, for a container), and says what
    /// was deleted and left; `None` for what is no container.
    pub fn reset(
        &self,
        key: &StackKey,
        name: &str,
        agreed: Option<Vec<String>>,
    ) -> Result<Option<String>, Error> {
        let did = self
            .reset_client(key)?
            .dial()?
            .reset(name, agreed)
            .map_err(|e| unanswered(name, e))?;
        let home = doze_display::home();
        Ok(did.map(|v| format!("{name} {}", v.words().done(home.as_deref()))))
    }

    /// [`Hub::live_client`], with the time a reset takes.
    pub(super) fn reset_client(&self, key: &StackKey) -> Result<Client, Error> {
        Ok(self.live_client(key)?.with_timeout(Some(RESET_TIMEOUT)))
    }

    pub(super) fn live_client(&self, key: &StackKey) -> Result<Client, Error> {
        crate::drawing::not_here("a daemon is asked");
        let inner = lock(&self.shared.inner);
        let s = inner.stacks.get(key).ok_or(Error::NotRunning)?;
        if !s.is_live() {
            return Err(Error::NotResponding);
        }
        Ok(s.client().clone().with_timeout(Some(VERB_TIMEOUT)))
    }
}

/// What a daemon said a reset of `name` would do, when it can be done.
pub(super) fn resettable(
    name: &str,
    plan: Result<doze_control::ResetView, Error>,
) -> Result<doze_display::Reset, Error> {
    let plan = match plan {
        Ok(v) => v.words(),
        Err(e) if e.to_string().contains("unknown op") => {
            return Err(Error::NotDone(format!(
                "{name} was not reset: the stack's daemon is from an older doze, whose reset leaves a container's volumes; bring the stack down and up first"
            )));
        }
        Err(e) => return Err(e),
    };
    if plan.refused.is_empty() {
        Ok(plan)
    } else {
        Err(Error::NotDone(format!(
            "{name} cannot be reset now: {}",
            plan.refused
        )))
    }
}

/// A verb the daemon did not answer in time goes on: a slow app is still starting, a long task still runs.
pub(super) fn goes_on(verb: Verb, target: &str, e: doze_control::Error) -> Error {
    let doze_control::Error::Timeout(limit) = e else {
        return e.into();
    };
    let doing = match verb {
        Verb::Wake | Verb::Up | Verb::On => "starting",
        Verb::Restart => "restarting",
        Verb::Sleep | Verb::Off => "stopping",
        _ => "running",
    };
    let who = match target {
        "" => "the stack is".to_owned(),
        name => format!("{name} is"),
    };
    let secs = limit.as_secs();
    Error::StillRunning(format!(
        "{who} still {doing} after {secs} s; it goes on, and the page shows when it is done"
    ))
}

/// A reset the daemon did not answer in time goes on: it did not fail, and what it deletes may be gone already.
fn unanswered(name: &str, e: doze_control::Error) -> Error {
    match e {
        doze_control::Error::Timeout(limit) => Error::StillRunning(format!(
            "the reset of {name} is not done after {}s and goes on: {name} is back in the run when it ends; if it stays off, `doze reset {name}` finishes it",
            limit.as_secs()
        )),
        e => e.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_verb_that_takes_long_is_still_running_and_did_not_fail() {
        let late = |verb, name| goes_on(verb, name, doze_control::Error::Timeout(VERB_TIMEOUT));
        let said = late(Verb::Task, "seed");
        assert!(
            matches!(&said, Error::StillRunning(s) if s.starts_with("seed is still running after 30 s"))
        );
        let said = late(Verb::Wake, "").to_string();
        assert!(said.starts_with("the stack is still starting"), "{said}");
        let refused = doze_control::Error::Refused("no".into());
        assert_eq!(goes_on(Verb::Wake, "db", refused).to_string(), "no");
    }

    #[test]
    fn a_reset_that_takes_long_is_not_said_to_have_failed() {
        let late = unanswered("db", doze_control::Error::Timeout(RESET_TIMEOUT));
        assert!(
            matches!(&late, Error::StillRunning(said) if said.contains("not done after 120s and goes on"))
        );
        let refused = doze_control::Error::Refused("no".into());
        assert_eq!(unanswered("db", refused).to_string(), "no");
    }
}
