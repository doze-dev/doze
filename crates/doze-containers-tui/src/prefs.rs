//! The settings screen: the engine's settings as rows, one selected, stepped with `[` and `]` where a row has
//! a scale or choices and typed with ⏎ anywhere. State and keys only: every word is the view crate's, and the
//! engine keeps and checks every value.

use crate::model::{Link, Model};
use crate::msg::{Cmd, Key};
use crate::screens::Screen;
use doze_containers_client::control::{SettingsView, VmPhase};
use doze_containers_view::settings::{self, Change, Row};

/// Where the person is on the settings screen.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Prefs {
    /// The settings as the engine last said them.
    pub view: Option<Box<SettingsView>>,
    /// The selected row.
    pub row: usize,
    /// What is being typed for the selected row.
    pub edit: Option<String>,
    /// The settings were asked for since the screen was opened.
    asked: bool,
    /// The VM's phase when they were: a sleep or a wake puts a waiting size in force.
    vm: Option<VmPhase>,
}

impl Model {
    /// The settings' rows; none until the engine has said them.
    #[must_use]
    pub fn settings_rows(&self) -> Vec<Row> {
        let warm = self.engine.as_ref().and_then(|e| e.warm_secs);
        self.prefs
            .view
            .as_ref()
            .map(|v| settings::rows(v, warm, &self.inv))
            .unwrap_or_default()
    }

    fn warm_secs(&self) -> Option<u64> {
        self.engine.as_ref().and_then(|e| e.warm_secs)
    }
}

/// Reads the settings when their screen opens and when the VM sleeps or wakes under it; forgets an edit once the
/// screen is left. Reading wakes nothing.
pub(crate) fn beside(m: &mut Model, cmds: &mut Vec<Cmd>) {
    if m.screen != Screen::Settings {
        m.prefs.asked = false;
        m.prefs.edit = None;
        return;
    }
    if m.link != Link::Up {
        // What answers next may be another engine, with settings of its own.
        m.prefs.asked = false;
        return;
    }
    let vm = m.vm();
    if !m.prefs.asked || m.prefs.vm != vm {
        m.prefs.asked = true;
        m.prefs.vm = vm;
        cmds.push(Cmd::ReadSettings);
    }
}

fn ask(change: Change) -> Cmd {
    match change {
        Change::Configure(c) => Cmd::Configure(c),
        Change::Warm(secs) => Cmd::KeepWarm(secs),
    }
}

/// A key while a value is typed: ⏎ asks the engine for it, esc leaves the setting as it is.
pub(crate) fn on_edit(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) {
    let rows = m.settings_rows();
    let warm = m.warm_secs();
    let (Some(typed), Some(row)) = (&mut m.prefs.edit, rows.get(m.prefs.row)) else {
        m.prefs.edit = None;
        return;
    };
    match key {
        Key::Char(c) => typed.push(c),
        Key::Backspace => {
            typed.pop();
        }
        Key::Esc => m.prefs.edit = None,
        Key::Enter => {
            let Some(view) = &m.prefs.view else { return };
            // Unchanged: nothing is asked.
            if *typed == settings::typed_now(row.label, view, warm) {
                m.prefs.edit = None;
                return;
            }
            match settings::typed(row.label, typed, view) {
                Ok(change) => {
                    cmds.push(ask(change));
                    m.prefs.edit = None;
                    m.refused = None;
                }
                Err(why) => {
                    m.said = None;
                    m.refused = Some((why, m.now_ms));
                }
            }
        }
        _ => {}
    }
}

/// A key on the settings screen.
pub(crate) fn on_key(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) {
    let rows = m.settings_rows();
    let last = rows.len().saturating_sub(1);
    let warm = m.warm_secs();
    match key {
        Key::Esc => m.screen = Screen::Containers,
        Key::Down | Key::Char('j') => m.prefs.row = (m.prefs.row + 1).min(last),
        Key::Up | Key::Char('k') => m.prefs.row = m.prefs.row.saturating_sub(1),
        Key::Home | Key::Char('g') => m.prefs.row = 0,
        Key::End | Key::Char('G') => m.prefs.row = last,
        Key::Char(c @ ('[' | ']')) if m.link == Link::Up => {
            let (Some(row), Some(view)) = (rows.get(m.prefs.row), &m.prefs.view) else {
                return;
            };
            if let Some(change) = settings::stepped(row.label, view, warm, c == ']') {
                cmds.push(ask(change));
            }
        }
        Key::Enter | Key::Char('e') if m.link == Link::Up => {
            let (Some(row), Some(view)) = (rows.get(m.prefs.row), &m.prefs.view) else {
                return;
            };
            m.prefs.edit = Some(settings::typed_now(row.label, view, warm));
        }
        _ => {}
    }
}
