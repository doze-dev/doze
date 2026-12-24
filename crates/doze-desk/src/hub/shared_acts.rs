//! What is done to a shared container, asked of doze's own daemon for them: one function an act, each on a short-lived
//! connection of its own (call them off the UI thread). A stack's own part of one is reset through that stack's daemon
//! ([`Hub::verb`] with `reset` on its block), which stops and starts what uses it.

use doze_control::{Op, ShareAsk, Verb};
use doze_projects::StackKey;

use super::Hub;
use crate::error::Error;
use crate::shared::{self, PartAt, SharedAct, Turned};
use crate::stack::lock;

/// What the plan says of a container that is shared now, or is the stack's own again: it starts empty.
const SHARED: &str = "share";
const OWN: &str = "unshare";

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

    /// doze's own daemon's key, and its block for `image`.
    fn owner_of(&self, image: &str) -> Result<(StackKey, String), Error> {
        let owner = self.sharing().ok_or(Error::Restarting)?;
        let block = doze_control::shared::container(&owner.instances, image)
            .map(|v| v.name.clone())
            .ok_or(Error::Restarting)?;
        Ok((owner.key, block))
    }

    /// Sleeps, wakes, restarts, turns off or on, or resets the shared container of `image`, for every stack: the verb of
    /// that name (`sleep`, `wake`, `restart`, `off`, `on`, `reset`) on its block.
    pub fn shared_act(&self, image: &str, act: SharedAct) -> Result<(), Error> {
        let (key, block) = self.owner_of(image)?;
        let verb = match act {
            SharedAct::Sleep => Verb::Sleep,
            SharedAct::Wake => Verb::Wake,
            SharedAct::Restart => Verb::Restart,
            SharedAct::Off => Verb::Off,
            SharedAct::On => Verb::On,
            SharedAct::Reset => Verb::Reset,
        };
        self.verb(&key, verb, &block)
    }

    /// Deletes one stack's data in a shared container for good (`share.reset` with `forget`): it is not made again, and
    /// the stack is not listed as one that uses it.
    pub fn shared_forget(&self, at: &PartAt) -> Result<(), Error> {
        let (key, container) = self.owner_of(&at.image)?;
        let ask = ShareAsk {
            container,
            stack: at.stack.clone(),
            dir: at.dir.clone(),
            forget: true,
            ..ShareAsk::default()
        };
        self.live_client(&key)?.dial()?.share(Op::ShareReset, ask)?;
        Ok(())
    }

    /// The containers of the running stack `key` that would start empty if it were restarted on the doze.hcl on disk,
    /// because `shared` was turned on or off: the changes `plan` calls `share` and `unshare`. A daemon that does not
    /// know them says none, and a file that does not load is the restart's to say.
    #[must_use]
    pub fn starts_empty(&self, key: &StackKey) -> Vec<Turned> {
        let changes = self
            .live_client(key)
            .and_then(|c| Ok(c.dial()?.plan("")?))
            .unwrap_or_default();
        changes
            .into_iter()
            .filter(|c| c.change == SHARED || c.change == OWN)
            .map(|c| Turned {
                name: c.instance,
                image: c.name,
                shared: c.change == SHARED,
            })
            .collect()
    }

    /// Whether the page of an instance is its shared container's in Containers: the image it is opened by.
    #[must_use]
    pub fn shared_image(&self, key: &StackKey, instance: &str) -> Option<String> {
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
