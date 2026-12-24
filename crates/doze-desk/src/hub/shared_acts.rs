//! What is done to a shared container, asked of doze's own daemon for them: one function an act, each on a short-lived
//! connection of its own (call them off the UI thread).

use doze_control::{Connection, Verb};
use doze_projects::StackKey;

use super::Hub;
use crate::error::Error;
use crate::shared::{self, Differs, SharedAct, Turned};
use crate::stack::lock;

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

impl Hub {
    /// The shared containers there are, with who uses each (`crate::shared::all`).
    #[must_use]
    pub fn shared(&self) -> Vec<shared::Shared> {
        shared::all(shared::Seen {
            owner: self.sharing().as_ref(),
            stacks: &self.stacks(),
            folder: &shared::on_disk,
        })
    }

    /// Sleeps, wakes, restarts, turns off or on, resets or deletes the shared container `open` (its key), for every
    /// stack: the op of that name (`sleep`, `wake`, `restart`, `off`, `on`, `reset`; `remove` with `wipe`) on its name.
    pub fn shared_act(&self, open: &str, act: SharedAct) -> Result<(), Error> {
        let name = shared::name_of(open).unwrap_or(open);
        let owner = self.sharing().ok_or(Error::Restarting)?;
        doze_control::shared::container(&owner.instances, name).ok_or(Error::Restarting)?;
        let verb = match act {
            SharedAct::Sleep => Some(Verb::Sleep),
            SharedAct::Wake => Some(Verb::Wake),
            SharedAct::Restart => Some(Verb::Restart),
            SharedAct::Off => Some(Verb::Off),
            SharedAct::On => Some(Verb::On),
            SharedAct::Reset => Some(Verb::Reset),
            SharedAct::Delete => None,
        };
        let mut ask = |c: &Connection| match verb {
            Some(verb) => c.run_verb(verb, name).map(drop),
            None => c.remove(name, true),
        };
        match &self.shared.o.keeper {
            Some(k) => {
                let twice = !matches!(act, SharedAct::Reset | SharedAct::Delete);
                k.ask(self.home(), twice, &mut ask)?;
            }
            None => ask(&self.live_client(&owner.key)?.dial()?)?,
        }
        match verb {
            Some(verb) if owner.running => self
                .stack_followed(&owner.key, verb, name)
                .map_err(Error::NotDone),
            _ => Ok(()),
        }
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
