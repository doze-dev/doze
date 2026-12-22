//! A container's files, on its details: the folder being looked at, the file being read, and their keys. Only
//! reading: a folder is listed, a file is previewed or saved to this machine, and nothing in the container
//! changes. Nothing is asked with `wake`: while the engine sleeps the pane says so and `w` wakes it, as on every
//! screen, and what was asked is then asked again.

use crate::model::Model;
use crate::msg::{Cmd, Key};
use crate::screens::Screen;
use crate::update::PAGE;
use doze_containers_client::control::{DirEntry, DirListing, VmPhase};
use doze_containers_view::files::{NoText, base, child, parent};
use doze_containers_view::top::details::Pane;
use doze_containers_view::top::files as words;

/// Why the engine would not list a folder or read a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Its VM sleeps, and nothing was woken to look.
    Asleep,
    /// It was built before it could list files.
    TooOld,
    /// Anything else, in its own words.
    Said(String),
}

/// What is known of a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Folder {
    /// The engine has been asked.
    Reading,
    /// Its entries.
    Listed(DirListing),
    /// The engine would not list it.
    Refused(Refusal),
}

/// What is known of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    /// The engine has been asked.
    Reading,
    /// Its text, line by line, safe to draw.
    Text(Vec<String>),
    /// Why it has no text to show.
    NoText(NoText),
    /// The engine would not read it.
    Refused(Refusal),
}

/// The file being read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    /// Its path in the container.
    pub path: String,
    /// Its size, as the listing said it and then as the read did.
    pub size: u64,
    /// What it holds.
    pub body: Body,
    /// How many lines down its text stands.
    pub down: usize,
}

/// Where the person is in a container's files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files {
    /// The container's id.
    pub id: String,
    /// The folder asked for.
    pub path: String,
    /// What the engine said of it.
    pub folder: Folder,
    /// The selected entry.
    pub row: usize,
    /// The entry to select once the folder is listed: the one just come up from.
    pub(crate) from: Option<String>,
    /// The file being read, over the folder.
    pub preview: Option<Preview>,
    /// The engine has been asked again since it woke: once, so that a second refusal stands.
    pub(crate) asked_awake: bool,
}

impl Files {
    fn entries(&self) -> &[DirEntry] {
        match &self.folder {
            Folder::Listed(l) => &l.entries,
            _ => &[],
        }
    }

    /// The selected entry.
    #[must_use]
    pub fn selected(&self) -> Option<&DirEntry> {
        self.entries().get(self.row)
    }

    /// The folder as the engine found it (a link followed), else as it was asked for.
    #[must_use]
    pub fn at(&self) -> &str {
        match &self.folder {
            Folder::Listed(l) => &l.path,
            _ => &self.path,
        }
    }

    fn asleep(&self) -> bool {
        let refused = |r: &Refusal| *r == Refusal::Asleep;
        match &self.preview {
            Some(p) => matches!(&p.body, Body::Refused(r) if refused(r)),
            None => matches!(&self.folder, Folder::Refused(r) if refused(r)),
        }
    }
}

/// Opens the files of container `id` at its top folder, on its details.
pub(crate) fn open(m: &mut Model, id: &str, cmds: &mut Vec<Cmd>) {
    m.screen = Screen::Details {
        id: id.to_owned(),
        pane: Pane::Files,
        down: 0,
    };
    go(m, id, "/", None, cmds);
}

/// Asks for the folder `path` of container `id`.
fn go(m: &mut Model, id: &str, path: &str, from: Option<String>, cmds: &mut Vec<Cmd>) {
    m.files = Some(Files {
        id: id.to_owned(),
        path: path.to_owned(),
        folder: Folder::Reading,
        row: 0,
        from,
        preview: None,
        asked_awake: m.vm() == Some(VmPhase::Awake),
    });
    cmds.push(Cmd::Files {
        id: id.to_owned(),
        path: path.to_owned(),
    });
}

/// Asks for the file at `path` again, or for the folder when no file is open.
fn ask_again(f: &mut Files, cmds: &mut Vec<Cmd>) {
    let id = f.id.clone();
    match &mut f.preview {
        Some(p) => {
            p.body = Body::Reading;
            let path = p.path.clone();
            cmds.push(Cmd::Preview { id, path });
        }
        None => {
            f.from = f.selected().map(|e| e.name.clone());
            f.folder = Folder::Reading;
            let path = f.path.clone();
            cmds.push(Cmd::Files { id, path });
        }
    }
}

/// What the engine said of a folder: kept when it is the one being looked at.
pub(crate) fn listed(m: &mut Model, id: &str, path: &str, answer: Result<DirListing, Refusal>) {
    let Some(f) = m.files.as_mut().filter(|f| f.id == id && f.path == path) else {
        return;
    };
    f.folder = match answer {
        Ok(listing) => {
            let from = f.from.take();
            let at = from.and_then(|name| listing.entries.iter().position(|e| e.name == name));
            f.row = at.unwrap_or(0);
            Folder::Listed(listing)
        }
        Err(why) => Folder::Refused(why),
    };
}

/// What the engine said of a file: kept when it is the one being read.
pub(crate) fn previewed(
    m: &mut Model,
    (id, path): (&str, &str),
    size: Option<u64>,
    answer: Result<Result<String, NoText>, Refusal>,
) {
    let files = m.files.as_mut().filter(|f| f.id == id);
    let Some(p) = files
        .and_then(|f| f.preview.as_mut())
        .filter(|p| p.path == path)
    else {
        return;
    };
    p.size = size.unwrap_or(p.size);
    p.down = 0;
    p.body = match answer {
        Ok(Ok(text)) => Body::Text(lines(&text)),
        Ok(Err(why)) => Body::NoText(why),
        Err(why) => Body::Refused(why),
    };
}

/// A file's text as lines safe to draw: no escape sequence or control character reaches the terminal.
fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(doze_containers_view::logs::clean)
        .collect()
}

/// After every message: the pane's state goes when the pane is left, and what the sleeping engine refused is asked
/// again, once, when it has woken (the person woke it to look).
pub(crate) fn beside(m: &mut Model, cmds: &mut Vec<Cmd>) {
    let on = matches!(&m.screen, Screen::Details { pane: Pane::Files, id, .. }
        if m.files.as_ref().is_some_and(|f| f.id == *id));
    if !on {
        m.files = None;
        // The pane without its state (its container went, and came back): the facts stand in for it.
        if let Screen::Details { pane, .. } = &mut m.screen
            && *pane == Pane::Files
        {
            *pane = Pane::Facts;
        }
        return;
    }
    let awake = m.vm() == Some(VmPhase::Awake);
    let Some(f) = &mut m.files else { return };
    if !awake {
        f.asked_awake = false;
    } else if !f.asked_awake {
        f.asked_awake = true;
        if f.asleep() {
            ask_again(f, cmds);
        }
    }
}

/// How far down the text on screen can stand.
fn most_down(m: &Model, lines: usize) -> usize {
    let Some((w, h)) = m.size else {
        return usize::MAX;
    };
    let window = ratatui_core::layout::Rect::new(0, 0, w, h);
    let area = crate::draw_screens::body_area(window);
    lines.saturating_sub(crate::draw_files::text_rows(lines, area.height))
}

/// ⏎ on an entry: a folder is listed, a file is read; what is neither says so without asking.
fn enter(m: &mut Model, cmds: &mut Vec<Cmd>) {
    let Some(f) = &mut m.files else { return };
    let Some(e) = f.selected().cloned() else {
        return;
    };
    let path = child(f.at(), &e.name);
    let id = f.id.clone();
    if e.opens() {
        go(m, &id, &path, None, cmds);
        return;
    }
    let reads = words::previews(&e);
    f.preview = Some(Preview {
        path: path.clone(),
        size: e.size,
        body: if reads {
            Body::Reading
        } else {
            Body::NoText(NoText::NotAFile)
        },
        down: 0,
    });
    if reads {
        cmds.push(Cmd::Preview { id, path });
    }
}

/// `s`: a copy of the file being read, or of the selected one, to the folder the program was started in.
fn save(m: &mut Model, cmds: &mut Vec<Cmd>) {
    let Some(f) = &m.files else { return };
    let path = match (&f.preview, f.selected()) {
        (Some(p), _) if !matches!(p.body, Body::NoText(NoText::NotAFile)) => p.path.clone(),
        (Some(_), _) => return,
        (None, Some(e)) if words::previews(e) => child(f.at(), &e.name),
        (None, Some(e)) => {
            m.said = None;
            m.refused = Some((words::not_saved(e), m.now_ms));
            return;
        }
        (None, None) => return,
    };
    let id = f.id.clone();
    let name = m.containers.iter().find(|c| c.id == id);
    let name = name.map_or_else(|| id.clone(), |c| c.name.clone());
    m.refused = None;
    m.said = Some((words::saving(base(&path)), m.now_ms));
    cmds.push(Cmd::SaveFile { id, name, path });
}

/// ⌫: the folder above, with the one come from selected.
fn up(m: &mut Model, cmds: &mut Vec<Cmd>) {
    let Some(f) = &m.files else { return };
    let at = f.at().to_owned();
    if at == "/" {
        m.said = None;
        m.refused = Some((words::AT_ROOT.to_owned(), m.now_ms));
        return;
    }
    let id = f.id.clone();
    go(m, &id, &parent(&at), Some(base(&at).to_owned()), cmds);
}

/// A key while a file is read. Whether it was the pane's.
fn on_preview(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) -> bool {
    let lines = match m.files.as_ref().and_then(|f| f.preview.as_ref()) {
        Some(Preview {
            body: Body::Text(lines),
            ..
        }) => lines.len(),
        _ => 0,
    };
    let most = most_down(m, lines);
    let page = PAGE.unsigned_abs();
    let Some(f) = &mut m.files else { return false };
    let Some(p) = &mut f.preview else {
        return false;
    };
    match key {
        Key::Esc | Key::Char('q') | Key::Backspace => f.preview = None,
        Key::Down | Key::Char('j') => p.down = p.down.saturating_add(1).min(most),
        Key::Up | Key::Char('k') => p.down = p.down.min(most).saturating_sub(1),
        Key::PageDown => p.down = p.down.saturating_add(page).min(most),
        Key::PageUp => p.down = p.down.min(most).saturating_sub(page),
        Key::Home | Key::Char('g') => p.down = 0,
        Key::End | Key::Char('G') => p.down = most,
        Key::Char('r') => ask_again(f, cmds),
        Key::Char('s') => save(m, cmds),
        _ => return taken(key),
    }
    true
}

/// Whether a key the pane has no use for is still the pane's, and does nothing: all but the ones left to the
/// screen under it, which are the way out, the `:` line, the sheet of keys, and what is done to the engine.
fn taken(key: Key) -> bool {
    !matches!(key, Key::Esc | Key::Char('q' | ':' | '?' | 'w' | 'Z' | 'L'))
}

/// A key on the files pane. Whether it was the pane's: one that was not goes on to the details screen.
pub(crate) fn on_key(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) -> bool {
    let Some(f) = &mut m.files else { return false };
    if f.preview.is_some() {
        return on_preview(m, key, cmds);
    }
    let last = f.entries().len().saturating_sub(1);
    let page = PAGE.unsigned_abs();
    match key {
        Key::Down | Key::Char('j') => f.row = (f.row + 1).min(last),
        Key::Up | Key::Char('k') => f.row = f.row.saturating_sub(1),
        Key::PageDown => f.row = (f.row + page).min(last),
        Key::PageUp => f.row = f.row.saturating_sub(page),
        Key::Home | Key::Char('g') => f.row = 0,
        Key::End | Key::Char('G') => f.row = last,
        Key::Enter => enter(m, cmds),
        Key::Backspace => up(m, cmds),
        Key::Char('r') => ask_again(f, cmds),
        Key::Char('s') => save(m, cmds),
        _ => return taken(key),
    }
    true
}
