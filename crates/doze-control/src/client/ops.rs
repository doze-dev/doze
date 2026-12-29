//! The daemon's operations as typed calls on a connection (Go's `control.Daemon` and `Client` helpers). Each unary
//! call waits at most the connection's timeout.

use super::connection::Connection;
use super::stream::Stream;
use crate::{
    ActionView, Build, ChangeView, DiffersView, Error, LogFrame, LogQuery, Op, Request, ResetView,
    ResourceView, Snapshot, Verb,
};

/// The daemon of the shared containers and this doze do not know the same requests.
pub(super) const OTHER_DOZE: &str = "the shared containers are run by another version of doze, which does not know this request. Update doze to the newest version you have on this machine";

impl Connection {
    /// The stack right now, with each running instance's meters (`status`).
    pub fn snapshot(&self) -> Result<Snapshot, Error> {
        self.call(Request::op(Op::Status)).map(Snapshot::from)
    }

    /// The same for who is about to use an address in it (`reach`). A daemon from before that says what it says.
    pub fn reached(&self) -> Result<Snapshot, Error> {
        match self.call(Request::op(Op::Reach)) {
            Err(Error::Daemon { message, .. }) if message.starts_with("unknown op") => {
                self.snapshot()
            }
            said => said.map(Snapshot::from),
        }
    }

    /// Runs a verb on its target and waits for it.
    pub fn run_verb(&self, verb: Verb, target: &str) -> Result<(), Error> {
        self.call(Request::verb(verb, target)).map(drop)
    }

    /// What a reset of `instance` would delete and leave, deleting nothing (`resetplan`).
    pub fn reset_plan(&self, instance: &str) -> Result<ResetView, Error> {
        self.call(Request::on(Op::ResetPlan, instance))?
            .reset
            .ok_or_else(|| Error::NoResponse("resetplan".to_owned()))
    }

    /// Resets `instance`: what was deleted and left, which a daemon says of a container. `agreed`: the names a person
    /// agreed to lose, and nothing else goes.
    pub fn reset(
        &self,
        instance: &str,
        agreed: Option<Vec<String>>,
    ) -> Result<Option<ResetView>, Error> {
        self.call(Request::reset(instance, agreed)).map(|r| r.reset)
    }

    /// Reads lines an instance printed; it need not be running (`logs`).
    pub fn logs(&self, q: &LogQuery) -> Result<Vec<LogFrame>, Error> {
        self.call(Request::logs(q)).map(|r| r.log)
    }

    /// A builtin instance's sub-resources and the data actions it offers (`resources`).
    pub fn resources(&self, instance: &str) -> Result<(Vec<ResourceView>, Vec<ActionView>), Error> {
        self.call(Request::on(Op::Resources, instance))
            .map(|r| (r.resources, r.actions))
    }

    /// Runs a module's data action on a resource of it and returns what it said (`admin`).
    pub fn admin(
        &self,
        instance: &str,
        action: &str,
        resource: &str,
        input: &str,
    ) -> Result<String, Error> {
        self.call(Request::admin(instance, action, resource, input))
            .map(|r| r.result)
    }

    /// Deletes a shared container, and with `wipe` its data (`remove`); what the daemon says of it.
    pub fn remove(&self, name: &str, wipe: bool) -> Result<String, Error> {
        self.call(Request::remove(name, wipe)).map(|r| r.result)
    }

    /// What applying the doze.hcl on disk would change, changing nothing (`plan`), and the shared containers it could
    /// not have as it asks; an empty target is the whole stack.
    pub fn plan(&self, target: &str) -> Result<(Vec<ChangeView>, Vec<DiffersView>), Error> {
        self.call(Request::on(Op::Plan, target))
            .map(|r| (r.changes, r.differs))
    }

    /// Deletes a shared container with its data (`remove` with `wipe`): of that data, what a person `agreed` to lose by
    /// the names of [`Connection::reset_plan`].
    pub fn remove_all(&self, name: &str, agreed: Vec<String>) -> Result<(), Error> {
        self.call(Request {
            agreed: Some(agreed),
            ..Request::remove(name, true)
        })
        .map(drop)
    }

    /// Deletes a shared container, and lets go of the projects in the folders `release`, which have no doze.hcl any more: a
    /// person said yes to each. With `agreed` its data goes too, as in [`Connection::remove_all`]. What the daemon says of it.
    pub fn remove_and_let_go(
        &self,
        name: &str,
        agreed: Option<Vec<String>>,
        release: Vec<String>,
    ) -> Result<String, Error> {
        self.call(Request {
            release,
            agreed: agreed.clone(),
            ..Request::remove(name, agreed.is_some())
        })
        .map(|r| r.result)
    }

    /// Asks the daemon of the shared containers to end if nobody uses it, because `build` is newer (`share.stop`). `Ok`:
    /// it ends, and nobody is let in any more. An error with the code `in_use` or `not_newer` changed nothing.
    pub fn share_stop(&self, build: &Build) -> Result<(), Error> {
        self.call(Request::share_stop(build)).map(drop)
    }

    /// Asks a daemon that brought its project back after a restart to end, if nothing of the project is awake (`give_way`).
    /// `Ok`: it ends, and nobody is let in any more. An error with the code `in_use` changed nothing.
    pub fn give_way(&self) -> Result<(), Error> {
        self.call(Request::op(Op::GiveWay)).map(drop)
    }

    /// Follows instance-state transitions (`events`): each arrives as an instances frame.
    pub fn events(&self) -> Result<Stream, Error> {
        self.stream(Request::op(Op::Events))
    }

    /// Follows the logs of `names` (empty = every running backend): `logs` with `follow`.
    pub fn follow_logs(&self, names: &[String]) -> Result<Stream, Error> {
        self.stream(Request::follow_logs(names))
    }
}
