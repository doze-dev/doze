//! The screens beside the table of containers: one container's details, the images,
//! the volumes, the disk and the engine; the `:` line that goes to them; the question before something is
//! removed; and a pull seen on the stream. State and keys only: every word is the view crate's.

use crate::model::{Filter, Link, Model};
use crate::msg::{Cmd, Key};
use crate::update::PAGE;
use doze_containers_client::control::{DiskReclaimView, VmPhase, VolumeView};
use doze_containers_view::Container;
use doze_containers_view::machine;

use doze_containers_view::shelf::{self, ImageLine, VolumeLine};
use doze_containers_view::top::actions::own_volumes;
use doze_containers_view::top::details::Pane;
use doze_containers_view::top::shelf_view::View;

/// Where the person is.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Screen {
    /// The table of containers.
    #[default]
    Containers,
    /// One container.
    Details {
        /// Its id.
        id: String,
        /// The facts, its environment, or everything as JSON.
        pane: Pane,
        /// How many rows down the pane stands.
        down: usize,
    },
    /// The images.
    Images,
    /// The volumes.
    Volumes,
    /// The disk, and cleaning.
    Disk,
    /// The engine.
    Engine,
    /// The engine's settings.
    Settings,
    /// A Compose project or a doze stack: its services, its file and their logs.
    Stack(doze_containers_view::container::GroupKind),
}

/// Where the person is on the screens of what the engine keeps beside containers (the images, the volumes and the
/// disk; the lists themselves are the shared model's, `doze_containers_view::fold`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Shelf {
    /// The selected row of the table on screen.
    pub row: usize,
    /// What that row holds, so it stays selected when others come and go; `None` once a key moves.
    pub(crate) on: Option<String>,
    /// The table's filter.
    pub filter: Filter,
    /// The disk screen's clean-up takes volumes too (`v`).
    pub with_volumes: bool,
    /// The last clean-up done here, with what the engine held before it.
    pub cleaned: Option<(DiskReclaimView, Option<u64>)>,
}

/// A question on screen: nothing is removed before it is answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// Remove an image? A yes is enough.
    Image {
        /// What the removal names.
        id: String,
        /// Its name as shown.
        name: String,
    },
    /// Remove a volume? Its name, typed.
    Volume {
        /// Its whole name.
        full: String,
        /// The word to type.
        word: String,
        /// What has been typed.
        typed: String,
    },
    /// Remove a stopped container? A yes, or `v` to take its unnamed volume with it.
    Container {
        /// Its id.
        id: String,
    },
    /// Do to a container what a row of the search said, when the row alone did not make sure of it?
    Sure {
        /// The container's id.
        id: String,
        /// The key that does it.
        key: Key,
        /// The row's words: `Stop shop-web-1`.
        title: String,
    },
    /// Remove these exited containers (their ids, as they were when asked)? A yes is enough.
    ClearExited {
        /// Their ids.
        ids: Vec<String>,
    },
    /// Put the engine to sleep while containers are awake? A yes is enough.
    SleepEngine,
    /// Stop every member of a group? A yes is enough.
    StopAll {
        /// The group.
        kind: doze_containers_view::container::GroupKind,
    },
    /// Clean the images no container uses? A yes is enough.
    Clean,
    /// Clean with volumes? Their word, typed.
    CleanVolumes {
        /// What has been typed.
        typed: String,
    },
}

impl Model {
    /// The images' lines, the filter applied.
    #[must_use]
    pub fn image_lines(&self) -> Vec<ImageLine> {
        let all = shelf::images(&self.images, &self.containers, &self.arch, self.now_ms);
        let want = self.shelf.filter.text.to_lowercase();
        all.into_iter()
            .filter(|i| {
                let hay = format!("{} {} {}", i.name, i.built_for, i.used_by.join(" "));
                want.split_whitespace()
                    .all(|w| hay.to_lowercase().contains(w))
            })
            .collect()
    }

    /// The volumes' lines, the filter applied.
    #[must_use]
    pub fn volume_lines(&self) -> Vec<VolumeLine> {
        let want = self.shelf.filter.text.to_lowercase();
        shelf::volumes(&self.volumes, &self.containers)
            .into_iter()
            .filter(|v| {
                let hay = format!("{} {}", v.name, v.used_by.join(" "));
                want.split_whitespace()
                    .all(|w| hay.to_lowercase().contains(w))
            })
            .collect()
    }

    /// The container the details screen is about.
    #[must_use]
    pub fn detailed(&self) -> Option<&Container> {
        match &self.screen {
            Screen::Details { id, .. } => self.containers.iter().find(|c| c.id == *id),
            _ => None,
        }
    }

    /// The dry run the disk screen shows: with volumes when `v` asked for them.
    #[must_use]
    pub fn would(&self) -> Option<DiskReclaimView> {
        let all = self.reclaimable.as_ref()?;
        Some(if self.shelf.with_volumes {
            all.clone()
        } else {
            doze_containers_view::fold::images_only(all)
        })
    }

    /// Whether the engine sleeps: a removal that needs the VM says that it wakes it.
    #[must_use]
    pub fn engine_sleeps(&self) -> bool {
        self.vm() == Some(VmPhase::Asleep)
    }

    fn rows_shown(&self) -> usize {
        match self.screen {
            Screen::Images => self.image_lines().len(),
            Screen::Volumes => self.volume_lines().len(),
            _ => 0,
        }
    }
}

/// Whose sizes are about to be read: those of the screen, and of the question, each while it is there.
pub(crate) type Sizes = (Option<View>, Option<String>);

/// What on screen says the size of a volume.
pub(crate) fn sizes(m: &Model) -> Sizes {
    let screen = match m.screen {
        Screen::Volumes => Some(View::Volumes),
        Screen::Disk => Some(View::Disk),
        _ => None,
    };
    let own = |id: &String| {
        let c = m.containers.iter().find(|c| c.id == *id);
        c.is_some_and(|c| !own_volumes(c, &m.volumes).is_empty())
    };
    let question = match &m.ask {
        Some(Ask::Container { id }) if own(id) => Some(id.clone()),
        Some(Ask::Volume { full, .. }) => Some(full.clone()),
        Some(Ask::CleanVolumes { .. }) => Some(String::new()),
        _ => None,
    };
    (screen, question)
}

/// Has the volumes measured when a screen or a question that says their sizes has just opened, `before` being what did
/// so far.
pub(crate) fn measure(m: &Model, before: &Sizes, cmds: &mut Vec<Cmd>) {
    let (screen, question) = sizes(m);
    let new =
        (screen.is_some() && screen != before.0) || (question.is_some() && question != before.1);
    if new && m.link == Link::Up {
        cmds.push(Cmd::Volumes);
    }
}

/// The sizes of the volumes, as the engine measured them just now. What there is comes with the events: a list that was
/// on its way brings none back that has gone since.
pub(crate) fn measured(m: &mut Model, all: &[VolumeView]) {
    for v in &mut m.known.volumes {
        if let Some(now) = all.iter().find(|now| now.name == v.name) {
            v.bytes = now.bytes;
        }
    }
}

/// Goes to `view`: what it shows is kept already (nothing is read for it).
pub(crate) fn go(m: &mut Model, view: View) {
    m.screen = match view {
        View::Containers => Screen::Containers,
        View::Images => Screen::Images,
        View::Volumes => Screen::Volumes,
        View::Disk => Screen::Disk,
        View::Engine => Screen::Engine,
        View::Settings => Screen::Settings,
    };
    m.prefs.row = 0;
    m.shelf.row = 0;
    m.shelf.on = None;
    m.shelf.filter = Filter::default();
}

/// A key while the `:` line is typed.
pub(crate) fn on_go_to(m: &mut Model, key: Key) {
    let Some(typed) = &mut m.go_to else { return };
    match key {
        Key::Char(c) => typed.push(c),
        Key::Backspace => {
            if typed.pop().is_none() {
                m.go_to = None;
            }
        }
        Key::Enter => {
            let view = View::typed(typed);
            m.go_to = None;
            match view {
                Some(view) => go(m, view),
                None => {
                    let names: Vec<&str> = View::ALL.iter().map(|v| v.name()).collect();
                    let why = format!("there is no view of that name: {}", names.join(", "));
                    m.refused = Some((why, m.now_ms));
                }
            }
        }
        Key::Esc => m.go_to = None,
        _ => {}
    }
}

fn typed_word(typed: &mut String, key: Key) {
    match key {
        Key::Char(c) => typed.push(c),
        Key::Backspace => {
            typed.pop();
        }
        _ => {}
    }
}

/// A key while a question stands: it is answered or taken back, and nothing else happens.
pub(crate) fn on_ask(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) {
    if matches!(
        m.ask,
        Some(
            Ask::Container { .. }
                | Ask::Sure { .. }
                | Ask::ClearExited { .. }
                | Ask::SleepEngine
                | Ask::StopAll { .. }
        )
    ) {
        crate::actions::on_ask(m, key, cmds);
        return;
    }
    let Some(ask) = &mut m.ask else { return };
    let yes = matches!(key, Key::Char('y' | 'Y'));
    let done = match ask {
        Ask::Image { id, .. } if yes => Some(Cmd::RemoveImage(id.clone())),
        Ask::Clean if yes => Some(Cmd::Clean { volumes: false }),
        Ask::Image { .. }
        | Ask::Clean
        | Ask::Container { .. }
        | Ask::Sure { .. }
        | Ask::ClearExited { .. }
        | Ask::SleepEngine
        | Ask::StopAll { .. } => None,
        Ask::Volume { full, word, typed } => {
            if key == Key::Enter && typed == word {
                Some(Cmd::RemoveVolume(full.clone()))
            } else {
                typed_word(typed, key);
                None
            }
        }
        Ask::CleanVolumes { typed } => {
            if key == Key::Enter && typed == doze_containers_view::disk::VOLUMES_WORD {
                Some(Cmd::Clean { volumes: true })
            } else {
                typed_word(typed, key);
                None
            }
        }
    };
    let typing = matches!(ask, Ask::Volume { .. } | Ask::CleanVolumes { .. });
    if let Some(cmd) = done {
        if matches!(cmd, Cmd::Clean { .. }) {
            let before = m.disk.as_ref().map(doze_containers_view::disk::total);
            m.shelf.cleaned = None;
            m.cleaning_from = before;
        }
        cmds.push(cmd);
        m.said = None;
        m.ask = None;
    } else if key == Key::Esc || !typing || key == Key::Enter {
        // Any other key takes a yes-or-no question back; a typed one goes on esc, or on ⏎ with the wrong word, which
        // may be a slip: that nothing went is said.
        if typing && key == Key::Enter {
            m.said = Some((
                doze_containers_view::disk::NOTHING_REMOVED.to_owned(),
                m.now_ms,
            ));
        }
        m.ask = None;
    }
}

fn remove_selected(m: &mut Model) {
    let row = m.shelf.row;
    match m.screen {
        Screen::Images => {
            let Some(i) = m.image_lines().get(row).cloned() else {
                return;
            };
            if i.used_by.is_empty() {
                m.ask = Some(Ask::Image {
                    id: i.id,
                    name: i.name,
                });
            } else {
                // The engine would refuse, in Docker's words: said at once in the command's.
                let why = doze_containers_view::stock::image_in_use(&i.name, &i.used_by, &m.inv);
                m.refused = why.map(|p| (p.message, m.now_ms));
            }
        }
        Screen::Volumes => {
            let Some(v) = m.volume_lines().get(row).cloned() else {
                return;
            };
            if v.used_by.is_empty() {
                // An unnamed volume's name is 64 digits: its first twelve, as shown, are the word.
                let word = if v.name == v.full {
                    v.full.clone()
                } else {
                    v.full.chars().take(12).collect()
                };
                m.ask = Some(Ask::Volume {
                    full: v.full,
                    word,
                    typed: String::new(),
                });
            } else {
                let why = doze_containers_view::top::shelf_view::volume_in_use(&v.name, &v.used_by);
                m.refused = Some((why, m.now_ms));
            }
        }
        _ => {}
    }
}

fn on_details(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) {
    let Some(c) = m.detailed().cloned() else {
        m.screen = Screen::Containers;
        return;
    };
    // The files pane has taken its keys already; the rest are not the container's there.
    if matches!(
        m.screen,
        Screen::Details {
            pane: Pane::Files,
            ..
        }
    ) {
        if key == Key::Esc {
            m.screen = Screen::Details {
                id: c.id.clone(),
                pane: Pane::Facts,
                down: 0,
            };
        }
        return;
    }
    if key == Key::Char('f') {
        crate::files::open(m, &c.id, cmds);
        return;
    }
    if key == Key::Char('v') {
        // Only where values are on screen.
        if matches!(m.screen, Screen::Details { pane, .. } if pane != Pane::Facts) {
            m.reveal = !m.reveal;
        }
        return;
    }
    let most = crate::draw_screens::most_down(m);
    let Screen::Details { pane, down, .. } = &mut m.screen else {
        return;
    };
    let flip = |pane: &mut Pane, to: Pane| *pane = if *pane == to { Pane::Facts } else { to };
    match key {
        Key::Esc if *pane != Pane::Facts => {
            *pane = Pane::Facts;
            *down = 0;
        }
        Key::PageUp => *down = (*down).min(most).saturating_sub(PAGE.unsigned_abs()),
        Key::PageDown => *down = down.saturating_add(PAGE.unsigned_abs()).min(most),
        Key::Esc => leave(m),
        Key::Char('e') => {
            flip(pane, Pane::Env);
            *down = 0;
        }
        Key::Char('i') => {
            flip(pane, Pane::Inspect);
            *down = 0;
        }
        Key::Down | Key::Char('j') => *down = down.saturating_add(1).min(most),
        Key::Up | Key::Char('k') => *down = (*down).min(most).saturating_sub(1),
        Key::Home | Key::Char('g') => *down = 0,
        Key::End | Key::Char('G') => *down = most,
        Key::Char('l') => {
            cmds.push(crate::logs::read(m, &c.id));
            m.logs = Some(crate::logs::Logs::new(&c.id));
        }
        Key::Char('s') => crate::actions::shell(m, &c, cmds),
        // What is done to a container from the list is done to it from here: the keys are the same.
        Key::Char('x' | 'R' | 'z' | 'c' | 'C') | Key::Backspace => {
            m.selected = Some(c.id.clone());
            crate::actions::on_key(m, key, cmds);
        }
        _ => {}
    }
}

/// `[` and `]` on the engine: a shorter or longer warm window, asked of an engine that answers.
fn keep_warm(m: &mut Model, longer: bool, cmds: &mut Vec<Cmd>) {
    let Some(engine) = &m.engine else { return };
    if m.link != crate::model::Link::Up {
        return;
    }
    if let Some(secs) = machine::warm_step(engine.warm_secs, longer) {
        cmds.push(Cmd::KeepWarm(secs));
    }
}

fn on_disk(m: &mut Model, key: Key) {
    match key {
        Key::Char('v') => m.shelf.with_volumes = !m.shelf.with_volumes,
        Key::Char('c') => {
            let takes_volumes =
                m.shelf.with_volumes && m.would().is_some_and(|r| !r.volumes.is_empty());
            let anything = m.would().is_some_and(|r| !r.images.is_empty()) || takes_volumes;
            if takes_volumes {
                m.ask = Some(Ask::CleanVolumes {
                    typed: String::new(),
                });
            } else if anything {
                m.ask = Some(Ask::Clean);
            }
        }
        _ => {}
    }
}

/// Leaves the screen: to the shelf a container's details were opened from, else to the containers.
fn leave(m: &mut Model) {
    m.screen = m.back.take().unwrap_or_default();
}

/// The container the selected image or volume is used by, when one of the list's is.
pub(crate) fn user_of(m: &Model) -> Option<String> {
    let row = m.shelf.row;
    let users = match m.screen {
        Screen::Images => m.image_lines().into_iter().nth(row).map(|i| i.used_by),
        Screen::Volumes => m.volume_lines().into_iter().nth(row).map(|v| v.used_by),
        _ => None,
    }?;
    users.iter().find_map(|said| {
        // A stack's is said with its stack (`search · market`).
        let name = said.split(" · ").next().unwrap_or(said);
        let found = m.containers.iter().find(|c| c.name == name);
        found.map(|c| c.id.clone())
    })
}

/// ⏎ on an image or a volume: the details of a container that uses it.
fn open_user(m: &mut Model, cmds: &mut Vec<Cmd>) {
    let Some(id) = user_of(m) else { return };
    m.on_group = None;
    m.back = Some(m.screen.clone());
    m.selected = Some(id.clone());
    m.reveal = false;
    m.screen = Screen::Details {
        id,
        pane: Pane::Facts,
        down: 0,
    };
    crate::logs::why(m, cmds);
}

/// What each row of the shelf table on screen holds; none off those screens.
pub(crate) fn shelf_names(m: &Model) -> Vec<String> {
    match m.screen {
        Screen::Images => m.image_lines().into_iter().map(|i| i.name).collect(),
        Screen::Volumes => m.volume_lines().into_iter().map(|v| v.full).collect(),
        _ => Vec::new(),
    }
}

fn on_table(m: &mut Model, key: Key) {
    let last = m.rows_shown().saturating_sub(1);
    if m.shelf.filter.typing {
        match key {
            Key::Up => m.shelf.row = m.shelf.row.saturating_sub(1),
            Key::Down => m.shelf.row = (m.shelf.row + 1).min(last),
            _ => {
                crate::update::typing(&mut m.shelf.filter, key);
                m.shelf.row = 0;
            }
        }
        return;
    }
    match key {
        Key::Char('/') => m.shelf.filter.typing = true,
        Key::PageUp => m.shelf.row = m.shelf.row.saturating_sub(PAGE.unsigned_abs()),
        Key::PageDown => m.shelf.row = (m.shelf.row + PAGE.unsigned_abs()).min(last),
        Key::Down | Key::Char('j') => m.shelf.row = (m.shelf.row + 1).min(last),
        Key::Up | Key::Char('k') => m.shelf.row = m.shelf.row.saturating_sub(1),
        Key::Home | Key::Char('g') => m.shelf.row = 0,
        Key::End | Key::Char('G') => m.shelf.row = last,
        Key::Backspace => remove_selected(m),
        _ => {}
    }
}

/// A key that does the same on every screen beside the table: back a level, the `:` line, the sheet of keys, and
/// what is done to the engine. Whether `key` was one.
fn everywhere(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) -> bool {
    match key {
        // Back a level: a text pane to the facts, anything else to where it was opened from.
        Key::Char('q') => match &mut m.screen {
            Screen::Details { pane, down, .. } if *pane != Pane::Facts => {
                *pane = Pane::Facts;
                *down = 0;
            }
            _ => leave(m),
        },
        Key::Char(':') => m.go_to = Some(String::new()),
        Key::Char('?') => m.sheet = Some(0),
        Key::Char('w') if m.vm() == Some(VmPhase::Asleep) => cmds.push(Cmd::WakeEngine),
        Key::Char('Z' | 'L') => {
            crate::actions::on_key(m, key, cmds);
        }
        _ => return false,
    }
    true
}

/// A key on a screen that is not the table of containers.
pub(crate) fn on_key(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) {
    let in_files = matches!(
        m.screen,
        Screen::Details {
            pane: Pane::Files,
            ..
        }
    );
    if in_files && crate::files::on_key(m, key, cmds) {
        return;
    }
    if matches!(m.screen, Screen::Stack(_)) && crate::stack::on_key(m, key, cmds) {
        return;
    }
    let filtering = m.shelf.filter.typing;
    if !filtering && everywhere(m, key, cmds) {
        return;
    }
    match m.screen {
        Screen::Containers => {}
        Screen::Details { .. } => on_details(m, key, cmds),
        Screen::Images | Screen::Volumes => {
            if key == Key::Esc && !filtering {
                if m.shelf.filter.text.is_empty() {
                    m.screen = Screen::Containers;
                } else {
                    m.shelf.filter = Filter::default();
                }
            } else if key == Key::Enter && !filtering {
                open_user(m, cmds);
            } else {
                let was = m.shelf.row;
                on_table(m, key);
                if m.shelf.filter.typing || !m.shelf.filter.text.is_empty() {
                    m.shelf.on = None;
                } else if m.shelf.row != was {
                    m.shelf.on = shelf_names(m).into_iter().nth(m.shelf.row);
                }
            }
        }
        Screen::Settings => crate::prefs::on_key(m, key, cmds),
        // Its keys were taken above.
        Screen::Stack(_) => {}
        Screen::Disk | Screen::Engine => {
            if key == Key::Esc {
                m.screen = Screen::Containers;
            } else if m.screen == Screen::Disk {
                on_disk(m, key);
            } else if let Key::Char(c @ ('[' | ']')) = key {
                keep_warm(m, c == ']', cmds);
            }
        }
    }
}
