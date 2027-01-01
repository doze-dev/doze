//! The Setup tab: the stack's config files as written, read-only, in colour (doze-desk `setup`). Each file under its
//! name; line numbers in a gutter; the loader's mistake over the file and its line marked; a block that declares an
//! instance opens that instance's page. While the tab shows, the files are stamped every second and read again when
//! one changes. Editing stays in the person's editor (Edit in your editor, ⌘E).

mod draw;
#[cfg(all(test, feature = "capture"))]
mod tests;

use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use doze_desk::overview::ConfigError;
use doze_desk::setup::{Setup, SetupFile};
use gpui::{AsyncApp, Context, KeyDownEvent, UniformListScrollHandle, WeakEntity, Window};

pub(super) use draw::{keys, view};

use super::{OverviewView, View};
use crate::aside::Aside as _;

/// How often the files are stamped while the tab shows.
const LOOK: Duration = Duration::from_secs(1);

/// One row of the list: a file's name, one of its lines, or the space before the next file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Row {
    Head(usize),
    Code(usize, usize),
    Gap,
}

/// What the tab holds.
#[derive(Debug, Default)]
pub(crate) struct State {
    /// The folder read, and its files as read.
    dir: String,
    pub(crate) read: Option<Setup>,
    pub(crate) rows: Rc<Vec<Row>>,
    pub(crate) scroll: UniformListScrollHandle,
    /// The rows picked (first, last), for ⌘C.
    pub(crate) picked: Option<(usize, usize)>,
    /// The second-by-second look is running.
    looking: bool,
    /// The mistake last scrolled to (file, line), so a re-read does not scroll again.
    went_to: Option<(String, usize)>,
}

/// The rows of `s`: each file's name, then its lines, a gap between files.
fn rows(s: &Setup) -> Vec<Row> {
    let mut out = Vec::new();
    for (f, file) in s.files.iter().enumerate() {
        if f > 0 {
            out.push(Row::Gap);
        }
        out.push(Row::Head(f));
        out.extend((0..file.lines.len()).map(|l| Row::Code(f, l)));
    }
    out
}

impl OverviewView {
    /// The page shows (or turned to) a view: on Setup, the files are read if they are not yet, and watched.
    pub(super) fn setup_shown(&mut self, cx: &mut Context<Self>) {
        if self.view != View::Setup {
            return;
        }
        let dir = self.stack_dir();
        if self.setup.dir != dir {
            self.setup.picked = None;
            self.setup.went_to = None;
            self.setup.scroll = UniformListScrollHandle::new();
            (self.setup.read, self.setup.rows) = (None, Rc::default());
            self.setup.dir = dir;
            self.read_setup(cx);
        }
        self.look_setup(cx);
    }

    /// The folder of the stack shown.
    fn stack_dir(&self) -> String {
        self.key
            .as_ref()
            .and_then(|k| self.hub.stack(k))
            .map(|s| s.dir)
            .unwrap_or_default()
    }

    /// Reads the files, on another thread.
    fn read_setup(&mut self, cx: &mut Context<Self>) {
        let dir = self.setup.dir.clone();
        let of = dir.clone();
        let job = cx
            .background_executor()
            .aside(move || doze_desk::setup::read(Path::new(&of)));
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let read = job.await;
            let _ = this.update(cx, |v, cx| v.took_setup(&dir, read, cx));
        })
        .detach();
    }

    /// The files of `dir` as read, unless another stack shows by now.
    fn took_setup(&mut self, dir: &str, read: Setup, cx: &mut Context<Self>) {
        if self.setup.dir != dir {
            return;
        }
        let rows = rows(&read);
        if self
            .setup
            .picked
            .is_some_and(|(a, b)| a.max(b) >= rows.len())
        {
            self.setup.picked = None;
        }
        self.setup.rows = Rc::new(rows);
        self.setup.read = Some(read);
        self.go_to_mistake();
        cx.notify();
    }

    /// Every second while the tab shows (and the page does): a file changed, added or gone is read again.
    fn look_setup(&mut self, cx: &mut Context<Self>) {
        if self.setup.looking {
            return;
        }
        self.setup.looking = true;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            loop {
                cx.background_executor().timer(LOOK).await;
                let looked = this.update(cx, |v, _| {
                    if v.view != View::Setup || v.watch.is_none() {
                        v.setup.looking = false;
                        return None;
                    }
                    let was = v.setup.read.as_ref().map(|r| r.stamp.clone());
                    was.map(|was| (v.setup.dir.clone(), was))
                });
                let (dir, was) = match looked {
                    Ok(Some(of)) => of,
                    // It shows, and its first read is not over.
                    Ok(None) if this.read_with(cx, |v, _| v.setup.looking).is_ok_and(|l| l) => {
                        continue;
                    }
                    _ => break,
                };
                let of = dir.clone();
                let read = cx.background_executor().aside(move || {
                    let dir = Path::new(&of);
                    (doze_desk::setup::stamp(dir) != was).then(|| doze_desk::setup::read(dir))
                });
                if let Some(read) = read.await {
                    let _ = this.update(cx, |v, cx| v.took_setup(&dir, read, cx));
                }
            }
        })
        .detach();
    }

    /// The loader's mistake, for a running or a stopped stack.
    pub(crate) fn setup_error(&self) -> Option<&ConfigError> {
        self.home
            .config
            .as_ref()
            .or_else(|| self.home.stopped.as_ref().and_then(|s| s.config.as_ref()))
    }

    /// The row of the mistake's line, if it is in a file shown.
    pub(crate) fn mistake_row(&self) -> Option<usize> {
        let ce = self.setup_error().filter(|c| c.line > 0)?;
        let files = &self.setup.read.as_ref()?.files;
        let f = files.iter().position(|f| same_file(f, &ce.file))?;
        self.setup
            .rows
            .iter()
            .position(|r| *r == Row::Code(f, ce.line - 1))
    }

    /// Scrolls the mistake's line into view, once for each mistake.
    pub(crate) fn go_to_mistake(&mut self) {
        let Some(row) = self.mistake_row() else {
            return;
        };
        let at = self.setup_error().map(|c| (c.file.clone(), c.line));
        if at != self.setup.went_to {
            self.setup.went_to = at;
            self.setup
                .scroll
                .scroll_to_item(row, gpui::ScrollStrategy::Center);
        }
    }

    /// A click picks a row; a shift-click picks the rows from the last one picked.
    pub(crate) fn pick_setup(&mut self, row: usize, extend: bool, cx: &mut Context<Self>) {
        self.setup.picked = match (self.setup.picked, extend) {
            (Some((a, _)), true) => Some((a, row)),
            _ => Some((row, row)),
        };
        cx.notify();
    }

    /// The file `f` whole, on the clipboard.
    pub(crate) fn copy_setup_file(&mut self, f: usize, cx: &mut Context<Self>) {
        let Some(file) = self.setup_file(f) else {
            return;
        };
        let (text, name) = (file.text.clone(), file.name.clone());
        self.copy_text(&text, &name, cx);
    }

    /// The lines picked, as written (tabs and all), on the clipboard.
    fn copy_picked(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((a, b)) = self.setup.picked else {
            return false;
        };
        let mut lines = Vec::new();
        for r in self
            .setup
            .rows
            .iter()
            .skip(a.min(b))
            .take(a.abs_diff(b) + 1)
        {
            if let Row::Code(f, l) = r
                && let Some(line) = self.setup_file(*f).and_then(|x| x.text.lines().nth(*l))
            {
                lines.push(line.to_owned());
            }
        }
        let what = match lines.len() {
            1 => "1 line".to_owned(),
            n => format!("{n} lines"),
        };
        self.copy_text(&lines.join("\n"), &what, cx);
        true
    }

    pub(crate) fn setup_file(&self, f: usize) -> Option<&SetupFile> {
        self.setup.read.as_ref().and_then(|r| r.files.get(f))
    }

    /// Shows the file `f` in Finder.
    pub(crate) fn reveal_setup(&mut self, f: usize, cx: &mut Context<Self>) {
        match self.setup_file(f) {
            Some(file) => crate::outward::reveal(cx, &file.path),
            None => crate::outward::reveal(cx, Path::new(&self.setup.dir)),
        }
    }

    /// The instance a block names, if the stack has it now.
    pub(crate) fn has_instance(&self, name: &str) -> bool {
        self.stack
            .as_ref()
            .is_some_and(|s| s.running && s.instances.iter().any(|i| i.name == name))
    }
}

/// The loader names a file as it was given it; the tab's files are named in the folder.
fn same_file(f: &SetupFile, named: &str) -> bool {
    let named = Path::new(named);
    f.path == named
        || named
            .file_name()
            .is_some_and(|n| n.to_string_lossy() == f.name)
}

/// ⌘C on the Setup tab: the lines picked.
pub(super) fn key(
    this: &mut OverviewView,
    ev: &KeyDownEvent,
    _: &mut Window,
    cx: &mut Context<OverviewView>,
) {
    let k = &ev.keystroke;
    if this.view == View::Setup
        && k.modifiers.platform
        && !k.modifiers.shift
        && k.key == "c"
        && this.copy_picked(cx)
    {
        cx.stop_propagation();
    }
}
