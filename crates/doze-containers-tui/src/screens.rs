//! The screens beside the table of containers (storyboard tui-07 to tui-11): one container's details, the images,
//! the volumes, the disk and the engine; the `:` line that goes to them; the question before something is
//! removed; and a pull seen on the stream. State and keys only: every word is the view crate's.

use crate::model::{Filter, Model};
use crate::msg::{Cmd, Key};
use doze_containers_client::control::{
    ContainerView, DiskReclaimView, ImageView, VmPhase, VolumeView,
};
use doze_containers_view::pull::Pull;
use doze_containers_view::shelf::{self, ImageLine, VolumeLine};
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
}

/// What the engine keeps beside containers, as last read (`image.list`, `volume.list` and the dry runs of
/// `disk.reclaim`: none wakes anything), and where the person is in it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Shelf {
    /// It has been read at least once.
    pub read: bool,
    /// Every image.
    pub images: Vec<ImageView>,
    /// Every volume.
    pub volumes: Vec<VolumeView>,
    /// What a clean-up would remove, volumes kept.
    pub would: Option<DiskReclaimView>,
    /// What a clean-up with volumes would remove.
    pub would_all: Option<DiskReclaimView>,
    /// The selected row of the table on screen.
    pub row: usize,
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
    /// Remove these exited containers (their ids, as they were when asked)? A yes is enough.
    ClearExited {
        /// Their ids.
        ids: Vec<String>,
    },
    /// Put the engine to sleep while containers are awake? A yes is enough.
    SleepEngine,
    /// Clean the images no container uses? A yes is enough.
    Clean,
    /// Clean with volumes? Their word, typed.
    CleanVolumes {
        /// What has been typed.
        typed: String,
    },
}

/// A pull seen on the `events` stream, whoever started it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pulling {
    /// The pull, folded from its events.
    pub pull: Pull,
    /// When the image was ready, once it is: the line stays a moment and goes.
    pub ready_ms: Option<u64>,
    /// Its layers are listed in place of the table (`p`).
    pub open: bool,
}

impl Model {
    /// The images' lines, the filter applied.
    #[must_use]
    pub fn image_lines(&self) -> Vec<ImageLine> {
        let all = shelf::images(
            &self.shelf.images,
            &self.containers,
            &self.arch,
            self.now_ms,
        );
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
        shelf::volumes(&self.shelf.volumes, &self.containers)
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
    pub fn detailed(&self) -> Option<&ContainerView> {
        match &self.screen {
            Screen::Details { id, .. } => self.containers.iter().find(|c| c.id == *id),
            _ => None,
        }
    }

    /// The dry run the disk screen shows: with volumes when `v` asked for them.
    #[must_use]
    pub fn would(&self) -> Option<&DiskReclaimView> {
        if self.shelf.with_volumes {
            self.shelf.would_all.as_ref()
        } else {
            self.shelf.would.as_ref()
        }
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

/// Goes to `view`, reading what it shows.
pub(crate) fn go(m: &mut Model, view: View, cmds: &mut Vec<Cmd>) {
    m.screen = match view {
        View::Containers => Screen::Containers,
        View::Images => Screen::Images,
        View::Volumes => Screen::Volumes,
        View::Disk => Screen::Disk,
        View::Engine => Screen::Engine,
    };
    m.shelf.row = 0;
    m.shelf.filter = Filter::default();
    if matches!(view, View::Images | View::Volumes | View::Disk) {
        cmds.push(Cmd::Shelf);
    }
}

/// A key while the `:` line is typed.
pub(crate) fn on_go_to(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) {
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
            if let Some(view) = view {
                go(m, view, cmds);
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
        Some(Ask::Container { .. } | Ask::ClearExited { .. } | Ask::SleepEngine)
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
        | Ask::ClearExited { .. }
        | Ask::SleepEngine => None,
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
        m.ask = None;
    } else if key == Key::Esc || !typing || key == Key::Enter {
        // Any other key takes a yes-or-no question back; a typed one goes on esc, or on ⏎ with the wrong word.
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
                let why = doze_containers_view::top::shelf_view::image_in_use(&i.name, &i.used_by);
                m.refused = Some((why, m.now_ms));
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
    let vm = m.vm();
    let Screen::Details { pane, down, .. } = &mut m.screen else {
        return;
    };
    let flip = |pane: &mut Pane, to: Pane| *pane = if *pane == to { Pane::Facts } else { to };
    match key {
        Key::Esc if *pane != Pane::Facts => *pane = Pane::Facts,
        Key::Esc => m.screen = Screen::Containers,
        Key::Char('e') => {
            flip(pane, Pane::Env);
            *down = 0;
        }
        Key::Char('i') => {
            flip(pane, Pane::Inspect);
            *down = 0;
        }
        Key::Down | Key::Char('j') => *down = down.saturating_add(1),
        Key::Up | Key::Char('k') => *down = down.saturating_sub(1),
        Key::Home | Key::Char('g') => *down = 0,
        Key::Char('l') => {
            cmds.push(crate::logs::read(m, &c.id));
            m.logs = Some(crate::logs::Logs::new(&c.id));
        }
        Key::Char('s') if doze_containers_view::top::shell_key(&c, vm).is_some() => {
            cmds.push(Cmd::Shell(c.id.clone()));
        }
        _ => {}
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

fn on_table(m: &mut Model, key: Key) {
    let last = m.rows_shown().saturating_sub(1);
    if m.shelf.filter.typing {
        crate::update::typing(&mut m.shelf.filter, key);
        m.shelf.row = 0;
        return;
    }
    match key {
        Key::Char('/') => m.shelf.filter.typing = true,
        Key::Down | Key::Char('j') => m.shelf.row = (m.shelf.row + 1).min(last),
        Key::Up | Key::Char('k') => m.shelf.row = m.shelf.row.saturating_sub(1),
        Key::Home | Key::Char('g') => m.shelf.row = 0,
        Key::End | Key::Char('G') => m.shelf.row = last,
        Key::Backspace => remove_selected(m),
        _ => {}
    }
}

/// A key on a screen that is not the table of containers.
pub(crate) fn on_key(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) {
    let filtering = m.shelf.filter.typing;
    match key {
        Key::Char('q') if !filtering => {
            m.quit = true;
            return;
        }
        Key::Char(':') if !filtering => {
            m.go_to = Some(String::new());
            return;
        }
        Key::Char('?') if !filtering => {
            m.sheet = true;
            return;
        }
        _ => {}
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
            } else {
                on_table(m, key);
            }
        }
        Screen::Disk | Screen::Engine => {
            if key == Key::Esc {
                m.screen = Screen::Containers;
            } else if m.screen == Screen::Disk {
                on_disk(m, key);
            }
        }
    }
}
