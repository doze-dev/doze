//! What is done to a shared container, asked of doze's own daemon for them: one function an act, each on a short-lived
//! connection of its own (call them off the UI thread).
#![allow(
    clippy::disallowed_methods,
    reason = "a verb: the app runs it with `aside`"
)]

use doze_containers_view::shared::Agreed;
use doze_control::{Connection, Verb};
use doze_projects::StackKey;

use super::Hub;
use super::keeper::Asked;
use crate::error::Error;
use crate::shared::{self, Differs, SharedAct, Turned};
use crate::stack::lock;
use crate::view::StackView;

/// What the plan says of a container that is shared now (or shared under another name), or is the stack's own again:
/// its data does not come along.
const SHARED: &str = "share";
const OWN: &str = "unshare";

/// What starting a running stack again on the doze.hcl on disk would touch of the shared containers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ahead {
    pub turned: Vec<Turned>,
    pub differs: Vec<Differs>,
}

/// An act that was not answered in time goes on: what it deletes may be gone already.
fn act_goes_on(act: SharedAct, name: &str, e: Error) -> Error {
    let Error::Control(doze_control::Error::Timeout(limit)) = e else {
        return e;
    };
    Error::StillRunning(format!(
        "{} of {name} is not done after {} s; it goes on, and its row says when it is",
        act.word(),
        limit.as_secs()
    ))
}

impl Hub {
    /// The shared containers there are, with who uses each (`crate::shared::all`).
    #[must_use]
    pub fn shared(&self) -> Vec<shared::Shared> {
        let engine = lock(&self.shared.engine).containers.clone();
        shared::all(shared::Seen {
            owner: self.sharing().as_ref(),
            stacks: &self.stacks(),
            engine: &engine,
            folder: &|dir| self.folder(dir).left,
        })
    }

    /// Each of them as the counts take it.
    pub(super) fn shared_counted(
        &self,
        engine: &[doze_containers_view::Container],
    ) -> Vec<crate::containers::Counted> {
        shared::all(shared::Seen {
            owner: self.sharing().as_ref(),
            stacks: &self.stacks(),
            engine,
            // Who uses one changes no count: no folder is looked for.
            folder: &|_| shared::Folder::Gone,
        })
        .iter()
        .map(shared::counted)
        .collect()
    }

    /// Sleeps, wakes, restarts, turns off or on, resets or deletes the shared container `open` (its key), for every
    /// stack: the op of that name (`sleep`, `wake`, `restart`, `off`, `on`, `reset`; `remove` with `wipe`) on its name.
    /// `agreed`: what a person agreed to lose, by [`Hub::shared_reset_plan`]'s names, and the folders of the projects a
    /// delete lets go of; nothing else is deleted, and no other project is let go of. What a reset deleted and left is said.
    pub fn shared_act(
        &self,
        open: &str,
        act: SharedAct,
        agreed: &Agreed,
    ) -> Result<Option<String>, Error> {
        if act == SharedAct::Start && self.shared_owner(open).is_err() {
            let name = shared::name_of(open).unwrap_or(open);
            return self.start_for_a_stack(name).map(|()| None);
        }
        let (owner, name) = self.shared_owner(open)?;
        let verb = match act {
            SharedAct::Sleep => Some(Verb::Sleep),
            SharedAct::Wake | SharedAct::Start => Some(Verb::Wake),
            SharedAct::Restart => Some(Verb::Restart),
            SharedAct::Off => Some(Verb::Off),
            SharedAct::On => Some(Verb::On),
            SharedAct::Reset => Some(Verb::Reset),
            SharedAct::Delete => None,
        };
        let mut did = None;
        let mut ask = |c: &Connection| match verb {
            Some(Verb::Reset) => c.reset(name, Some(agreed.loses.clone())).map(|r| did = r),
            Some(verb) => c.run_verb(verb, name).map(drop),
            None => {
                let (loses, lets_go) = (agreed.loses.clone(), agreed.lets_go.clone());
                c.remove_and_let_go(name, Some(loses), lets_go).map(drop)
            }
        };
        let deletes = matches!(act, SharedAct::Reset | SharedAct::Delete);
        match doze_control::shared::container(&owner.instances, name) {
            Some(was) if act == SharedAct::Delete => {
                let asked = self.leaving(was, || self.ask_owner(&owner, false, &mut ask));
                asked.map_err(|e| act_goes_on(act, name, e))?;
            }
            _ => {
                let asked = self.ask_owner(&owner, !deletes, &mut ask);
                asked.map_err(|e| act_goes_on(act, name, e))?;
            }
        }
        if let Some(verb) = verb.filter(|_| owner.running) {
            self.stack_followed(&owner.key, verb, name)
                .map_err(Error::NotDone)?;
        }
        let home = doze_display::home();
        Ok(did.map(|r| format!("{name} {}", r.words().done(home.as_deref()))))
    }

    /// Has a running stack that uses the shared container `name` wake it, when neither a daemon nor the record says anything of
    /// it: the settings it is made with are that stack's. Its daemon starts the one for them.
    fn start_for_a_stack(&self, name: &str) -> Result<(), Error> {
        let stacks = self.stacks();
        let running = stacks.iter().filter(|s| s.running);
        let mut blocks = running.flat_map(|s| s.instances.iter().map(move |v| (s, v)));
        let (stack, v) = blocks
            .find(|(_, v)| v.shared == name)
            .ok_or_else(|| Error::NoneUses(name.to_owned()))?;
        let conn = self.live_client(&stack.key)?.dial()?;
        conn.run_verb(Verb::Wake, &v.name)?;
        Ok(())
    }

    /// What a reset or a delete of the shared container `open` would delete and leave, as its daemon says; a daemon is
    /// started to look when none runs. One that cannot be reset now is an error: there is nothing to ask.
    pub fn shared_reset_plan(&self, open: &str) -> Result<doze_display::Reset, Error> {
        let (owner, name) = self.shared_owner(open)?;
        let mut plan = None;
        let asked = self.ask_owner(&owner, true, &mut |c| {
            plan = Some(c.reset_plan(name)?);
            Ok(())
        });
        let plan = asked.and_then(|()| plan.ok_or(Error::Restarting));
        super::verbs::resettable(name, plan)
    }

    /// The daemon's view, and the name `open` has there.
    fn shared_owner<'a>(&self, open: &'a str) -> Result<(StackView, &'a str), Error> {
        let name = shared::name_of(open).unwrap_or(open);
        let owner = self.sharing().ok_or(Error::Restarting)?;
        if doze_control::shared::container(&owner.instances, name).is_none() {
            return Err(if owner.running {
                Error::Restarting
            } else {
                Error::NoRecord(name.to_owned())
            });
        }
        Ok((owner, name))
    }

    /// Asks that daemon, which the keeper finds or starts.
    fn ask_owner(&self, owner: &StackView, twice: bool, ask: Asked<'_>) -> Result<(), Error> {
        match &self.shared.o.keeper {
            Some(k) => k.ask(self.home(), twice, ask)?,
            None => ask(&self.reset_client(&owner.key)?.dial()?)?,
        }
        Ok(())
    }

    /// What restarting the running stack `key` on the doze.hcl on disk would do to the containers it shares: those
    /// whose data does not come along (`shared` turned on or off: the changes `plan` calls `share` and `unshare`), and
    /// those that others use with other settings (its `differs`). A daemon that does not know them says none, and a
    /// file that does not load is the restart's to say.
    #[must_use]
    pub fn ahead(&self, key: &StackKey) -> Ahead {
        let (changes, differs) = self
            .live_client(key)
            .and_then(|c| Ok(c.dial()?.plan("")?))
            .unwrap_or_default();
        Ahead {
            turned: changes
                .into_iter()
                .filter(|c| c.change == SHARED || c.change == OWN)
                .map(|c| Turned {
                    name: c.instance,
                    what: c.name,
                    shared: c.change == SHARED,
                })
                .collect(),
            differs: differs.into_iter().map(Differs::from).collect(),
        }
    }

    /// The key of the shared container that `instance` of a stack is, whose page is in Containers.
    #[must_use]
    pub fn shared_key(&self, key: &StackKey, instance: &str) -> Option<String> {
        let inner = lock(&self.shared.inner);
        inner.stacks.get(key)?.with_state(|st| {
            st.view
                .instances
                .iter()
                .find(|v| v.name == instance && !v.shared.is_empty())
                .map(|v| shared::key(&v.shared))
        })
    }
}
