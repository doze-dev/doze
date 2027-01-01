//! The words beside a row where a switch stands beside them too: short, and with no command to type. The long form, with
//! every way out, is [`crate::because`]'s: for a page, and for a terminal.

use std::time::SystemTime;

use crate::first_start::{SETS_UP, cut_off, said, waited_for};
use crate::look::{Look, look};
use crate::model::{Instance, Snapshot};
use crate::stays::Stays;

/// What an instance's state is down to, for a row of the app.
#[must_use]
pub fn brief(v: &Instance, snap: &Snapshot, now: SystemTime) -> String {
    if said(v).is_some() {
        return SETS_UP.to_owned();
    }
    let look = look(v);
    if look == Look::Waking
        && let Some(on) = waited_for(v, snap)
    {
        return format!("waits for {on}, which is setting itself up");
    }
    if cut_off(v).is_some() {
        return "no connection wakes it: its first start was cut off".to_owned();
    }
    let long = crate::because(v, snap, now);
    if look == Look::Asleep && long == crate::stays::woken_by(v) {
        return woken_by(v.stays).to_owned();
    }
    without_command(&long, &v.name)
}

fn woken_by(stays: Stays) -> &'static str {
    match stays {
        Stays::NoPort | Stays::OwnPort => "no visit wakes it",
        Stays::Told | Stays::Unsaid => "only a connection to it wakes it",
        Stays::FirstUse => "wakes with the project's first use",
    }
}

/// `said` of `name` without the restart that the daemon names for a terminal: a button stands beside it.
#[must_use]
pub fn without_command(said: &str, name: &str) -> String {
    let command = format!(" (doze restart {name}");
    said.replace(&format!("{command})"), "")
        .replace(&format!("{command} does it now)"), "")
}
