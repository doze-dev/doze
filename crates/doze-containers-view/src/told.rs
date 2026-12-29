//! A container as doze's surfaces hold it: the engine's view of it, and beside that what the doze that runs its stack says
//! of it, which the engine cannot know. The view alone goes over the wire.

use doze_containers_proto::control::ContainerView;
use doze_names::peek::Peek;
use std::ops::{Deref, DerefMut};

/// What the doze that runs a container's stack says of it. Empty where no doze was asked (`dzc`), or none answered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Told {
    /// The port of this machine that its stack serves it on, with the stack's names off.
    pub port: Option<u16>,
    /// It is stopped, because doze put it down when nobody used it any more: it reads as asleep.
    pub rests: bool,
    /// Its name has no address of its own and no front door answers it: it was given before names worked on this machine,
    /// by an engine that gives a running container no other. It is reached at `localhost` until it is started again.
    pub at_localhost: bool,
}

/// Says of each of `all` whether its name has an address of its own, as the registry `names` has it.
pub fn addresses(all: &mut [Container], names: &Peek, net: doze_names::Net) {
    for c in all {
        c.told.at_localhost =
            crate::names::name_of(c).is_some_and(|host| names.at_localhost(net, host));
    }
}

/// A container, with what was told of it. It reads as the engine's view.
#[derive(Debug, Clone, PartialEq)]
pub struct Container {
    /// The engine's.
    pub view: ContainerView,
    /// doze's.
    pub told: Told,
    /// How often it failed lately and was started again, as the engine's notice says ([`crate::restarting::tell`]).
    pub failures: u32,
}

impl Container {
    /// The engine's list, before any doze was asked.
    #[must_use]
    pub fn all(views: Vec<ContainerView>) -> Vec<Container> {
        views.into_iter().map(Container::from).collect()
    }
}

impl From<ContainerView> for Container {
    fn from(view: ContainerView) -> Container {
        Container {
            view,
            told: Told::default(),
            failures: 0,
        }
    }
}

impl Deref for Container {
    type Target = ContainerView;
    fn deref(&self) -> &ContainerView {
        &self.view
    }
}

impl DerefMut for Container {
    fn deref_mut(&mut self) -> &mut ContainerView {
        &mut self.view
    }
}
