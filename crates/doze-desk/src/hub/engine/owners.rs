//! What the stacks say of the containers they own, for one reading of the engine: the stacks are read once for all of
//! its containers, not once for each.

use doze_containers_view::{Container, verbs::stack_of};

use crate::containers::Counted;
use crate::hub::Hub;
use crate::shared;
use crate::view::StackView;

/// The stacks at one moment.
pub(super) struct Owners {
    stacks: Vec<StackView>,
    /// Doze's own daemon for the shared containers, with its last words.
    sharing: Option<StackView>,
}

impl Hub {
    pub(super) fn owners(&self) -> Owners {
        Owners {
            stacks: self.stacks(),
            sharing: self.sharing(),
        }
    }
}

impl Owners {
    /// The running stack its daemon names `name`.
    pub(super) fn named(&self, name: &str) -> Option<&StackView> {
        self.stacks
            .iter()
            .chain(&self.sharing)
            .find(|s| s.running && s.name == name)
    }

    /// Whether the stack of `c` turned it off, as its running daemon says.
    pub(super) fn turned_off(&self, c: &Container) -> bool {
        let Some((stack, block)) = stack_of(c) else {
            return false;
        };
        self.named(&stack).is_some_and(|s| {
            s.instances
                .iter()
                .any(|i| i.name == block && i.disabled && !i.paused)
        })
    }

    /// The port of this machine that the stack of `c` serves it on, as its running daemon says; `None` with names on.
    pub(super) fn served_port(&self, c: &Container) -> Option<u16> {
        let (stack, block) = stack_of(c)?;
        let view = if stack == doze_projects::shared::NAME {
            self.sharing.as_ref()
        } else {
            self.named(&stack)
        };
        let view = view.filter(|v| v.link.is_live())?;
        let its = view.instances.iter().find(|i| i.name == block)?;
        doze_containers_view::address::here(&its.address)
    }

    /// The containers that stacks share, as the counts take them.
    pub(super) fn counted(&self, engine: &[Container]) -> Vec<Counted> {
        shared::all(shared::Seen {
            owner: self.sharing.as_ref(),
            stacks: &self.stacks,
            engine,
            // Who uses one changes no count: no folder is looked for.
            folder: &|_| shared::Folder::Gone,
        })
        .iter()
        .map(shared::counted)
        .collect()
    }
}
