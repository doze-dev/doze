//! Containers in the app (storyboard pages 4 and 5): what the engine says, folded ([`EngineState`]), and the
//! pages' view-models built from it. Every word about a container, an image, a volume or the engine comes from
//! `doze-containers-view`, the one home of them; this module only puts those words into the shapes the app's
//! existing components draw (a Library row, a List row, a page's cards, a Needs you item, a palette row, a menu
//! entry), so that a container and a module read the same.
//!
//! The app never wakes the engine by looking: everything here is read from what the engine keeps
//! (`container.list`, `engine.status`, `image.list`, `volume.list`, `disk.usage`, a dry `disk.reclaim`, and the
//! `events` and `stats` streams), none of which wakes anything.

pub mod about;
pub mod adopt;
mod ask;
mod census;
pub mod clean;
pub mod doors;
pub mod files;
pub mod filter;
pub mod first_run;
pub mod fixtures;
pub mod glance;
mod home;
pub mod live;
pub mod logs;
pub mod moves;
mod needs;
pub mod order;
pub mod palette;
pub mod pending;
pub mod project;
pub mod remove;
pub mod settings;
pub mod sheets;
pub mod shell;
mod state;
pub mod status;
mod tab;
#[cfg(unix)]
pub mod tools;
pub mod tray;
pub mod vitals;
pub mod why;

pub use ask::{Ask, KEY};
pub use census::{Census, Counted};
/// The note that the engine was uninstalled on purpose (`doze containers uninstall`, `dzc uninstall`), read from its
/// install record under a doze home: one file read. `None` on a fresh machine and once `install` (or Set up) ran.
pub use doze_containers_client::uninstalled::{Uninstalled, read as uninstalled};
/// The command the day-one card offers to copy.
pub use doze_containers_view::home::FIRST_COMMAND;
pub(crate) use home::engine_bytes;
pub use home::{EngineLine, Section, fill, made_of};
pub use needs::{DOCKER_ITEM, docker_item, items};
pub use state::{EngineState, Reach};
pub use tab::EngineVerb;
pub use tab::{
    ContainerPage, EnginePage, ImagesPage, ListGroup, ListPage, Pane, SideItem, container_page,
    containers, engine, host_arch, images, side, volumes,
};
