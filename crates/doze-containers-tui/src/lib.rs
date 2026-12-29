//! The live view of Doze Containers: `dzc top`, and the same view as `doze containers top`.
//!
//! The core is pure: a [`Model`], the [`Msg`]s that reach it, [`update`] (which answers with the next model and
//! the [`Cmd`]s it asks for) and [`view`] (which draws a model into a `ratatui` frame). Time is a number passed
//! in, so every frame of a transition is a test. Every word, mark and figure comes from `doze-containers-view`
//! (its `top` module holds the table, header, counts and legend); this crate lays them out and colours them.
//!
//! The edge ([`run`], Unix) owns the terminal and the engine: one thread reads keys, one the `events` stream, one
//! the `stats` stream, and each sends `Msg`s over one channel; ticks come from the channel's timeout. The screen
//! is redrawn only when the model changed.
//!
//! Beside the table of containers there is one container's details, the images, the volumes, the disk with what a
//! clean-up would remove, and the engine (`:` goes to them). Nothing is removed before its question is answered.
//!
//! Looking never wakes anything: opening reads stored state (`engine.status`, `container.list`, `disk.usage`) and
//! the two streams, none of which wakes the engine or keeps its VM up (an open `events` stream does keep the
//! daemon itself from its idle exit). Only a key the legend names asks for an operation that wakes.

mod actions;
mod draw;
mod draw_files;
mod draw_home;
mod draw_logs;
mod draw_palette;
mod draw_panel;
mod draw_prefs;
mod draw_screens;
mod draw_stack;
mod draw_vitals;
#[cfg(unix)]
mod edge;
mod files;
mod history;
mod leave;
mod logs;
mod model;
mod msg;
mod paint;
mod palette;
mod prefs;
mod screens;
mod selection;
mod sheet;
mod stack;
mod update;

pub use draw::view;
#[cfg(unix)]
pub use edge::{Ask as AskStack, Options, Stacks, Tell, run};
pub use files::{Body, Files, Folder, Preview, Refusal};
pub use history::{History, Spell};
pub use leave::UnderWay;
pub use logs::{Feed, Logs};
pub use model::{Filter, Link, Model};
pub use msg::{Address, Cmd, Key, Msg};
pub use palette::Palette;
pub use screens::{Ask, Screen, Shelf};
pub use stack::{FileBody, Stack};
pub use update::update;
