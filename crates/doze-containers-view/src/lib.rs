//! What Doze Containers says, once (briefs: "every behaviour has one home"; this is the home of the words).
//!
//! The CLI (`doze-containers-cli`, behind `dzc` and `doze containers`), the terminal UI and the app each draw in
//! their own way; what they draw comes from here, so no two of them can disagree about a container's state word,
//! how a wake reads or what a refusal says. Everything is a pure function of the control protocol's views and
//! events (`doze-containers-proto`) and of plain facts the caller gathered (who holds the default socket, which
//! `docker` is on the PATH): no I/O, no terminal codes, no clap, no GPUI.
//!
//! - [`text`]: a [`Line`] is spans of text, each with a [`Tone`] (doze-display's classes, not colours).
//! - [`container`]: the list's rows (mark, state word, memory with the `[64 MB]` bracket, address, age, project),
//!   its summary lines and its groups.
//! - [`engine`]: the engine line, `status`'s lines, what a verb did; [`wake`]: `woke in 431 ms for docker run`.
//! - [`disk`]: `disk`'s lines, `clean`'s preview, question and result; [`stock`]: image and volume rows.
//! - [`docker`]: the Docker pointers (env line, shell-init per shell, the context, the default socket and its
//!   refusals); [`doctor`]: the checks and their fixes.
//! - [`top`]: the live view's header, counts, table (columns, their order of leaving a narrow window, sort, filter)
//!   and legend.
//! - [`logs`]: a container's log in the live view: its first line, its keys, and output made safe to draw.
//! - [`shell`]: a shell opened in a container from the live view: the wait named, how to leave.
//! - [`loopback`]: a server on a container's loopback alone, and the switch that starts a well-known one on every
//!   address.
//! - [`who`]: who asked, who stopped a container, what a wake is for, why the engine slept early.
//! - [`why`]: why a container stopped (its cause, the log line that shows it, the fix to copy), read from its
//!   last log lines by [`why_read`].
//! - [`needs`]: the engine's notices ("Needs you") as items with what a person can do.
//! - [`problem`]: every refusal, with its code and exit class; [`Invocation`]: how the program was typed (`dzc` or
//!   `doze containers`), so each "fix:" and "Next:" names the command the person can run.

pub mod activation;
pub mod address;
mod asked;
pub mod commands;
pub mod compose;
pub mod container;
pub mod context;
pub mod default;
pub mod details;
pub mod disk;
pub mod docker;
pub mod doctor;
pub mod document;
pub mod elsewhere;
pub mod ending;
pub mod engine;
pub mod files;
pub mod fold;
/// The labels doze and Compose put on containers, and what each means: the protocol's, for a crate that reads them
/// through this one.
pub use doze_containers_proto::labels;
pub mod card;
pub mod format;
pub mod held;
pub mod help;
pub mod home;
pub mod install;
mod invocation;
pub mod left_volumes;
pub mod list;
pub mod listening;
pub mod logs;
pub mod loopback;
pub mod machine;
pub mod matrix;
pub mod names;
pub mod names_setup;
pub mod needs;
mod overlap;
pub mod page;
pub mod platform;
pub mod problem;
pub mod pull;
pub mod registry_said;
pub mod restarting;
pub mod root;
pub mod secrets;
pub mod settings;
pub mod settings_form;
pub mod settings_scale;
pub mod shared;
pub mod shared_folders;
pub mod shelf;
pub mod shell;
pub mod stack;
pub mod stack_remove;
pub mod stock;
pub mod text;
/// How far a `.doze` name gets on this machine (doze-names'): what every address here follows. Off: a name reaches
/// nothing, so `localhost:PORT` is said instead.
pub use doze_names::Here;
mod told;
pub use told::{Container, Told, addresses};
pub mod top;
pub mod verbs;
pub mod volumes;
pub mod wake;
pub mod who;
pub mod why;
mod why_fix;
pub mod why_read;
pub mod worth;

pub use doze_display::{Look, Tone, usage_said, usage_tips};
pub use invocation::{Invocation, Os};
pub use problem::{Code, Exit, Problem};
pub use text::{Line, Span};
