//! A container's Files tab: its folders and files as the engine reads them from the container itself, a preview of a
//! file's text, and Save to Downloads. View-only: nothing here edits, uploads, deletes or renames. Looking never wakes
//! the VM; while it sleeps the tab says so and offers Wake, which wakes the VM only. Every word is
//! `doze_containers_view::files`; the answers are read as `doze_desk::containers::files` says, off the UI thread.

use std::path::PathBuf;
use std::rc::Rc;

use doze_containers_view::files::saved;
use doze_desk::containers::files::{Listed, Preview, VmPhase, base, child};
use gpui::{Context, SharedString, Task, UniformListScrollHandle};

use super::ContainersView;
use super::fetch::named;
use crate::aside::Aside as _;
use crate::held;

#[path = "files_draw.rs"]
mod draw;
pub(super) use draw::tab;

/// The tab's own state: whose files, the folder shown, the file picked, and what each read said.
pub(crate) struct FilesPane {
    /// Whose files and the folder shown.
    pub(crate) at: (String, String),
    /// What the folder showed (`None` while it is read and nothing stands in for it).
    pub(crate) listed: Option<Listed>,
    /// The folder asked for and the file asked for, until they are read. The page stays as it was meanwhile, for a
    /// moment ([`held::HELD`]); after it, it says that it reads.
    going: Option<Reading>,
    picking: Option<Reading>,
    /// That moment is over and the folder is not read.
    pub(crate) slow: bool,
    /// The file picked, and its preview (`None` while it is read).
    pub(crate) picked: Option<(String, Option<Preview>)>,
    /// The preview's lines, split once, and the longest one (the list is as wide as it).
    pub(crate) lines: Rc<[SharedString]>,
    pub(crate) widest: Option<usize>,
    /// A save is under way.
    pub(crate) saving: bool,
    pub(crate) rows: UniformListScrollHandle,
    pub(crate) text: UniformListScrollHandle,
}

/// A path on its way: let go of, its answer is dropped.
struct Reading {
    path: String,
    /// The moment the page stays as it was (none for a Wake, which says at once that it reads).
    _held: Option<Task<()>>,
    _read: Task<()>,
}

fn is_for(reading: &Option<Reading>, path: &str) -> bool {
    reading.as_ref().is_some_and(|r| r.path == path)
}

/// Whether `path` is right in `folder`.
fn is_in(folder: &str, path: &str) -> bool {
    child(folder, base(path)) == path
}

impl FilesPane {
    /// The page leaves for the folder `path`, which shows `listed`; the preview stays if its file is there.
    fn show(&mut self, path: &str, listed: Option<Listed>) {
        if self.picked.as_ref().is_some_and(|(p, _)| !is_in(path, p)) {
            self.picked = None;
        }
        self.at.1 = path.to_owned();
        self.slow = listed.is_none();
        self.listed = listed;
        self.rows = UniformListScrollHandle::new();
    }

    /// The file `path` is the one picked, and `preview` what it shows.
    fn preview(&mut self, path: &str, preview: Option<Preview>) {
        (self.lines, self.widest) = match &preview {
            Some(Preview::Text(t)) => split(t),
            _ => (Rc::from(Vec::new()), None),
        };
        self.picked = Some((path.to_owned(), preview));
        self.text = UniformListScrollHandle::new();
    }
}

impl Default for FilesPane {
    fn default() -> Self {
        FilesPane {
            at: (String::new(), "/".to_owned()),
            listed: None,
            going: None,
            picking: None,
            slow: false,
            picked: None,
            lines: Rc::from(Vec::new()),
            widest: None,
            saving: false,
            rows: UniformListScrollHandle::new(),
            text: UniformListScrollHandle::new(),
        }
    }
}

/// A preview's text as lines that draw: tabs to four spaces, no carriage returns.
fn split(text: &str) -> (Rc<[SharedString]>, Option<usize>) {
    let lines: Vec<SharedString> = text
        .lines()
        .map(|l| SharedString::from(l.replace('\t', "    ").replace('\r', "")))
        .collect();
    let widest = lines
        .iter()
        .enumerate()
        .max_by_key(|(_, l)| l.chars().count())
        .map(|(i, _)| i);
    (Rc::from(lines), widest)
}

/// Where Save to Downloads writes: the person's Downloads folder. The app writes into it and never reads it.
fn downloads() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads"))
}

impl ContainersView {
    /// The tab shows: the open container's root the first time, its folder as left after.
    pub(super) fn files_fetch(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.open.clone() else {
            return;
        };
        if self.files.at.0 != name {
            self.files = FilesPane {
                at: (name, "/".to_owned()),
                ..FilesPane::default()
            };
        } else if self.files.listed.is_some() || self.files.going.is_some() {
            return;
        }
        let path = self.files.at.1.clone();
        self.files_go(&path, false, cx);
    }

    /// Shows the folder `path` once it is read (`wake`: the person pressed Wake).
    pub(crate) fn files_go(&mut self, path: &str, wake: bool, cx: &mut Context<Self>) {
        if !wake && is_for(&self.files.going, path) {
            return;
        }
        let name = self.files.at.0.clone();
        let (hub, id, asked) = (self.hub.clone(), self.held_id(&name), path.to_owned());
        let read = cx.spawn(async move |this, cx| {
            let (who, at) = (id.clone(), asked.clone());
            let listed = cx
                .background_executor()
                .aside(move || hub.container_files(&who, &at, wake))
                .await;
            let listed = match listed {
                Listed::Failed(why) => Listed::Failed(named(&why, &id, &name)),
                other => other,
            };
            let _ = this.update(cx, |v, cx| {
                v.files.going = None;
                v.files.show(&asked, Some(listed));
                cx.notify();
            });
        });
        self.files.picking = None;
        let to = path.to_owned();
        let held = (!wake).then(|| held::after(cx, move |v: &mut Self| v.files.show(&to, None)));
        if wake {
            self.files.picked = None;
            self.files.show(path, None);
        }
        self.files.going = Some(Reading {
            path: path.to_owned(),
            _held: held,
            _read: read,
        });
        cx.notify();
    }

    /// Opens what the row `entry` names: a folder (or a link to one) is shown, a file previewed.
    pub(crate) fn files_open(&mut self, entry: &str, opens: bool, cx: &mut Context<Self>) {
        let path = child(&self.files.at.1, entry);
        if opens {
            self.files_go(&path, false, cx);
        } else {
            self.files_pick(&path, cx);
        }
    }

    /// Previews the file `path` once it is read. The last press wins: another folder on its way is let go of.
    pub(crate) fn files_pick(&mut self, path: &str, cx: &mut Context<Self>) {
        let (going, at) = (&self.files.going, &self.files.at.1);
        if going
            .as_ref()
            .is_some_and(|g| g.path != *at && !is_in(&g.path, path))
        {
            self.files.going = None;
        }
        if is_for(&self.files.picking, path) {
            return;
        }
        let name = self.files.at.0.clone();
        let (hub, id, asked) = (self.hub.clone(), self.held_id(&name), path.to_owned());
        let read = cx.spawn(async move |this, cx| {
            let (who, at) = (id.clone(), asked.clone());
            let preview = cx
                .background_executor()
                .aside(move || hub.container_preview(&who, &at, false))
                .await;
            let preview = match preview {
                Preview::Failed(why) => Preview::Failed(named(&why, &id, &name)),
                other => other,
            };
            let _ = this.update(cx, |v, cx| {
                v.files.picking = None;
                v.files.preview(&asked, Some(preview));
                cx.notify();
            });
        });
        let to = path.to_owned();
        self.files.picking = Some(Reading {
            path: path.to_owned(),
            _held: Some(held::after(cx, move |v: &mut Self| {
                v.files.preview(&to, None)
            })),
            _read: read,
        });
        cx.notify();
    }

    /// Closes the preview.
    pub(crate) fn files_unpick(&mut self, cx: &mut Context<Self>) {
        self.files.picking = None;
        self.files.picked = None;
        cx.notify();
    }

    /// Wake: the folder again, asked to wake the VM (the container stays as it is).
    pub(crate) fn files_wake(&mut self, cx: &mut Context<Self>) {
        let path = self.files.at.1.clone();
        self.files_go(&path, true, cx);
    }

    /// The VM woke (a person, a hint, a connection): a folder or preview refused while it slept is asked again.
    pub(super) fn files_woke(&mut self, cx: &mut Context<Self>) {
        let awake = self
            .state
            .engine
            .as_ref()
            .is_some_and(|e| e.vm == VmPhase::Awake);
        if !awake || self.open.as_deref() != Some(self.files.at.0.as_str()) {
            return;
        }
        let picked = match &self.files.picked {
            Some((p, Some(Preview::Asleep))) => Some(p.clone()),
            _ => None,
        };
        if self.files.listed == Some(Listed::Asleep) {
            let path = self.files.at.1.clone();
            self.files_go(&path, false, cx);
        }
        if let Some(p) = picked {
            self.files_pick(&p, cx);
        }
    }

    /// Save to Downloads: the picked file, part by part, under its own name (a number added when taken).
    pub(crate) fn files_save(&mut self, cx: &mut Context<Self>) {
        let (Some((path, _)), Some(into)) = (self.files.picked.clone(), downloads()) else {
            return;
        };
        if self.files.saving {
            return;
        }
        self.files.saving = true;
        let (hub, name) = (self.hub.clone(), self.files.at.0.clone());
        let (who, id) = (self.held_id(&name), self.held_id(&name));
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_executor()
                .aside(move || hub.container_save(&who, &path, &into))
                .await;
            let _ = this.update(cx, |v, cx| {
                v.files.saving = false;
                match done {
                    Ok((shown, size)) => v.say(saved(&shown, size), cx),
                    Err(why) => v.say(named(&why, &id, &name), cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// A shot's place in the tab: a folder (`/etc/`), or a file previewed beside its folder (`/etc/hosts`).
    #[cfg(feature = "capture")]
    pub(crate) fn files_shot(&mut self, path: &str, cx: &mut Context<Self>) {
        match path.rsplit_once('/') {
            Some((dir, "")) => self.files_go(if dir.is_empty() { "/" } else { dir }, false, cx),
            Some((dir, _)) => {
                self.files_go(if dir.is_empty() { "/" } else { dir }, false, cx);
                self.files_pick(path, cx);
            }
            None => {}
        }
    }

    /// The name of the picked file, as its preview's head says it.
    pub(crate) fn files_picked_name(&self) -> Option<&str> {
        self.files.picked.as_ref().map(|(p, _)| base(p))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_preview_splits_into_lines_that_draw() {
        let (lines, widest) = super::split("a\tb\r\nlonger line\n\nx");
        let shown: Vec<&str> = lines.iter().map(AsRef::as_ref).collect();
        assert_eq!(shown, ["a    b", "longer line", "", "x"]);
        assert_eq!(widest, Some(1));
        assert_eq!(super::split("").1, None);
    }
}
