//! The desktop app's brain, without GPUI. This first part is the hub: the app's one
//! view of every stack on this machine, a port of the Go app's `internal/desk/hub`.
//!
//! - Running stacks are found by their control sockets (`doze-projects`), stopped ones by their project records.
//! - Each running stack has one thread that owns a [`doze_control::Follow`]: the long-lived subscription
//!   to `instances` and `journal`, with `stats` and `logs` added while a page [`Hub::watch`]es them. The subscription
//!   is remade on the same connection when a watch count crosses zero. A module console a page shows gets its own
//!   subscription, on that thread too, for as long as it is shown.
//! - Frames are folded into the stack's state on that thread: instances, meters ([`Series`]), the journal, the log
//!   ring ([`LogRing`], 100,000 lines a stack), the consoles. Each fold says what it changed ([`Changed`]); the
//!   changes are coalesced ([`Coalescer`]) and reach the UI as at most one [`Batch`] per frame, none while hidden.
//! - Verbs and module actions go on a second, short-lived connection, so a long verb never blocks the stream.
//! - [`convert`] is the one place the daemon's wire types become `doze-display`'s inputs.
//!
//! What a page reads ([`StackView`], [`ConsoleView`], [`Series`]) is `PartialEq`, and its heavy parts are shared
//! (`Arc`), so a view is cheap to take and a page re-renders only when it changed.

#![cfg_attr(
    test,
    allow(clippy::disallowed_methods, reason = "a test draws for nobody")
)]

pub mod act;
mod apart;
pub mod attention;
mod changed;
mod clock;
mod coalesce;
mod conn;
mod console;
pub mod containers;
pub mod convert;
pub mod copied;
mod desktop_words;
pub mod drawing;
mod error;
mod events;
pub mod favourites;
mod hub;
pub mod library;
pub mod machine_names;
mod name;
pub mod notify;
pub mod on_disk;
pub mod overview;
pub mod page;
pub mod palette;
pub mod ports;
pub mod power_off;
pub mod pulse;
mod ring;
mod select;
mod series;
pub mod settings;
pub mod setup;
pub mod shared;
pub use doze_control::skew;
mod stack;
pub mod still_runs;
pub mod titles;
pub mod tray;
mod view;

pub use changed::{Batch, Changed, Parts};
pub use clock::Clock;
pub use coalesce::{Coalescer, FRAME, Policy};
pub use conn::{Conn, LOST_AFTER, Link, OFFER_AFTER};
pub use console::{ConsoleView, STREAM_KEPT};
pub use error::Error;
pub use events::{EVENTS_KEPT, Journal};
pub use hub::{
    Ahead, BlockAsk, ConsoleWatch, EngineSource, FormOutcome, GLANCE_EVERY, Hub, Options, Spots,
    VERB_TIMEOUT, Watch,
};
pub use hub::{Asked, Keeper, Reader, Recorded};
pub use name::name_from_key;
pub use on_disk::OnDisk;
pub use ring::{BACKLOG, LINES_KEPT, LineRef, LogRing, TEXT_KEPT};
pub use series::{SAMPLES_KEPT, Series};
pub use view::{ALL_ASLEEP, StackView};

pub use doze_projects::StackKey;
