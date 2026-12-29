//! The engine's settings on the Engine page: what the hub last read of them ([`Kept`]), the cards the page draws
//! from that ([`Cards`]), when they are read again ([`stale`]), and a typed setting's sheet as the app's form.
//! Every word and every rule is `doze-containers-view`'s (`settings`, `settings_form`): the same the commands and
//! the terminal view say.
//!
//! The settings are never polled. They are read when the Engine page opens, they come back with each change (the
//! engine answers a change with the settings after it), and they are read again when the engine's VM changes phase
//! (a size that waited for a sleep is in force then) or a new engine answers.

use std::collections::BTreeMap;

use doze_containers_client::control::SettingsView;
use doze_containers_view::settings::{self, Change, Note};
use doze_containers_view::settings_form::{self as sheets, Kind};
use doze_containers_view::settings_scale::{self, Scale};
use doze_containers_view::{Invocation, Tone};

use super::state::{EngineState, Reach};
use crate::hub::{FormOutcome, Hub};
use crate::page::console::Action;
use crate::page::form::kind;

/// What the hub knows of the engine's settings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Kept {
    /// Not read yet, or nothing answered: the page shows no settings.
    #[default]
    Unread,
    /// As the engine last said them.
    Known(Box<SettingsView>),
    /// The engine is from before it had settings: said once, with no controls.
    TooOld,
}

/// A size's row: moved along its scale, not typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Size {
    /// `Memory`.
    pub label: &'static str,
    /// `up to 12 GB (sized for this machine)`.
    pub value: String,
    /// The stops it moves through; none where sizes cannot be set (a Linux host).
    pub scale: Option<Scale>,
}

/// A typed setting's row: changed in its sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Typed {
    /// `Proxy`.
    pub label: &'static str,
    /// What is in force.
    pub value: String,
    /// What is said quietly after it (`the engine's own`).
    pub aside: String,
    /// What a person should know now; a warning says so.
    pub notes: Vec<Note>,
}

/// The settings' cards, when the engine said its settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    /// The Limits card: memory and CPUs.
    pub sizes: Vec<Size>,
    /// Under them: a size that is kept and waits for the VM to sleep.
    pub waits: Vec<Note>,
    /// The Network card: proxy, mirrors, insecure registries, the address range.
    pub network: Vec<Typed>,
}

/// What the Engine page shows of the settings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Cards {
    /// Nothing: not read yet.
    #[default]
    Unread,
    /// The engine has none: what to say, and what puts a newer engine in.
    TooOld {
        /// The sentence.
        what: String,
        /// The command and what it does.
        fix: String,
    },
    /// The cards.
    Known(Box<Known>),
}

/// A sentence's first letter as a capital.
pub(crate) fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// The cards for what is kept in `e`.
#[must_use]
pub fn cards(e: &EngineState) -> Cards {
    let v = match &e.settings {
        Kept::Unread => return Cards::Unread,
        Kept::TooOld => {
            let (what, fix) = settings::too_old(&Invocation::DOZE);
            return Cards::TooOld {
                what: format!("{}.", capital(&what)),
                fix,
            };
        }
        Kept::Known(v) => v,
    };
    let warm = e.engine.as_ref().and_then(|v| v.warm_secs);
    let rows = settings::rows(v, warm, &Invocation::DOZE);
    let of = |label: &str| rows.iter().find(|r| r.label == label);
    let sizes: Vec<&settings::Row> = sheets::SIZES.iter().filter_map(|l| of(l)).collect();
    // Memory and CPUs wait for the same sleep: said once for both.
    let mut waits: Vec<Note> = Vec::new();
    for n in sizes.iter().flat_map(|r| &r.notes) {
        if !waits.contains(n) {
            waits.push(n.clone());
        }
    }
    Cards::Known(Box::new(Known {
        waits,
        sizes: sizes
            .iter()
            .map(|r| Size {
                label: r.label,
                value: r.value.plain(),
                scale: settings_scale::scale(r.label, v),
            })
            .collect(),
        network: sheets::TYPED
            .iter()
            .filter_map(|l| of(l))
            .map(|r| {
                let said = |dim: bool| -> String {
                    let spans = r.value.0.iter();
                    spans
                        .filter(|s| (s.tone == Tone::Dim) == dim)
                        .map(|s| s.text.trim())
                        .collect::<Vec<_>>()
                        .join(" ")
                };
                Typed {
                    label: r.label,
                    value: said(false),
                    aside: said(true),
                    notes: r.notes.clone(),
                }
            })
            .collect(),
    }))
}

/// Whether the settings read while the engine was as in `before` may no longer hold now that it is as in `after`:
/// its VM changed phase (a size that waited is in force once it has slept and woken), it answers again, or it was read
/// again on a new connection (another may answer there). The engine tells no event for its settings, and nothing here is a timer.
#[must_use]
pub fn stale(before: &EngineState, after: &EngineState) -> bool {
    let of = |e: &EngineState| e.engine.as_ref().map(|v| (v.vm, v.version.clone()));
    if after.readings != before.readings {
        return true;
    }
    let answers_again = after.reach == Reach::Connected && before.reach != Reach::Connected;
    answers_again || (of(after).is_some() && of(before) != of(after))
}

/// The sheet that changes the typed setting `label`, as the app's form: what the setting does, and the action
/// whose fields hold what is kept. Nothing when the settings are not known or `label` has no sheet.
#[must_use]
pub fn sheet(kept: &Kept, label: &str) -> Option<(String, Action)> {
    let Kept::Known(v) = kept else {
        return None;
    };
    let s = sheets::sheet(label, v)?;
    let fields = s
        .fields
        .into_iter()
        .map(|f| doze_control::FieldView {
            id: f.id.to_owned(),
            label: f.label.to_owned(),
            kind: match f.kind {
                Kind::Text => kind::TEXT,
                Kind::Choice => kind::CHOICE,
                Kind::Switch => kind::BOOL,
            }
            .to_owned(),
            default: f.value,
            choices: f.choices.into_iter().map(str::to_owned).collect(),
            help: f.help.to_owned(),
            ..doze_control::FieldView::default()
        })
        .collect();
    Some((
        s.about.to_owned(),
        Action {
            id: s.label.to_owned(),
            label: s.title.to_owned(),
            key: ' ',
            destructive: false,
            hint: String::new(),
            resource: String::new(),
            row: String::new(),
            fields,
        },
    ))
}

/// Whether the sheet of `label` shows its field `id` while its fields hold `values`.
#[must_use]
pub fn shows(label: &str, id: &str, values: &BTreeMap<String, String>) -> bool {
    sheets::shows(label, id, values)
}

/// What is said once the setting `label` changed: its row, as `settings` prints the one that changed.
fn said(label: &str, e: &EngineState) -> String {
    let Kept::Known(v) = &e.settings else {
        return String::new();
    };
    let warm = e.engine.as_ref().and_then(|v| v.warm_secs);
    settings::rows(v, warm, &Invocation::DOZE)
        .iter()
        .find(|r| r.label == label)
        .map(|r| format!("{}: {}", r.label, r.value.plain()))
        .unwrap_or_default()
}

/// Sends the filled sheet of `label`: read as typing is read (a field that does not hold what it takes is said
/// under it and nothing is sent), then asked of the engine, whose refusal is said in its own words while the
/// sheet stays. `readings` is the reading the sheet was filled from: another engine is not sent it. Call it off the UI
/// thread.
#[must_use]
pub fn send(
    hub: &Hub,
    readings: u64,
    label: &str,
    values: &BTreeMap<String, String>,
) -> FormOutcome {
    let refused = |message: String, field: &str| FormOutcome::Refused {
        message,
        field: field.to_owned(),
    };
    let engine = hub.engine();
    if let Err(why) = engine.still(readings) {
        return refused(why.to_owned(), "");
    }
    let Kept::Known(kept) = engine.settings else {
        return refused("the engine's settings are not known".to_owned(), "");
    };
    let change = match sheets::filled(label, values, &kept) {
        Ok(c) => c,
        Err(w) => return refused(w.text, w.field),
    };
    // A sheet with one field is about that field; the proxy's refusal may be about any of its fields.
    let about = if values.contains_key(sheets::VALUE) {
        sheets::VALUE
    } else {
        ""
    };
    match hub.engine_change(change) {
        Ok(()) => FormOutcome::Done(said(label, &hub.engine())),
        Err(why) => refused(why, about),
    }
}

impl Hub {
    /// One change of a setting, as a pressed choice or a filled sheet asks it: of the kept settings
    /// ([`Hub::engine_configure`]) or of the warm time ([`Hub::engine_keep_warm`]). Call it off the UI thread.
    ///
    /// # Errors
    /// The engine's refusal in its own words, or that nothing answers.
    pub fn engine_change(&self, change: Change) -> Result<(), String> {
        match change {
            Change::Configure(c) => self.engine_configure(*c),
            Change::Warm(secs) => self.engine_keep_warm(secs),
        }
    }
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
