//! Acting: the confirmations and how they are answered, what is
//! said and kept, a whole stack's actions through the CLI, the checks before Up and before a service wakes, the start
//! sheet, and a folder with no doze.hcl yet. All of it plain data and plain functions; the app draws it and runs it
//! off the UI thread. Service verbs themselves go through [`crate::Hub::verb`].

mod asks;
mod choose;
mod detect;
mod dialog;
mod empty;
mod failure;
pub mod first_start;
mod halt;
mod leaves;
mod left;
mod notice;
mod old_folder;
mod preflight;
mod remove;
mod stack;
pub(crate) mod starting;

pub use asks::{action_dialog, forget_dialog, restart_stack_dialog, stop_dialog, stop_now_dialog};
pub use choose::{Choosing, Pressed};
pub use detect::{Detected, Found, detect};
pub use dialog::{Button, Dialog, Fact, Kv, Mark, Span, dialog_of, reset_container_dialog};
/// Where "Add one thing" goes.
pub use doze_config::kinds::RECIPES;
pub use doze_detect::Declared;
pub use empty::{Empty, Way, empty_of, no_config, record, setup, stack_name};
pub use failure::{Advice, Failure, LINES_KEPT, failure_of};
pub use halt::Halt;
pub use leaves::leaves_dialog;
pub use left::{Left, unused_data};
pub use notice::{BAD_FOR, GOOD_FOR, NOTICES_KEPT, Notice, Notices, TOASTS_SHOWN, Toast};
pub use old_folder::{OldFolder, old_folder_dialog};
pub use preflight::{
    Fix, FixKind, Looked, PreCheck, Preflight, Tone, bindable, listening, missing_files,
    parse_lsof_all, parse_ss_all, preflight, preflight_instance,
};
pub use remove::remove;
pub use stack::{Busy, Cli, Ran, StackAction, read_ran};
pub(crate) use stack::{CHANGE_AS, LEAVE_AS};
pub use starting::{Pick, StartSheet, StartWord, Starting, starting_set};
