//! A container's Shell tab: a terminal into the container. The session's state and words are
//! `doze_desk::containers::shell`'s, the bytes are carried by the hub (`Hub::container_shell`), the screen is
//! `doze_term`'s; this holds them for the open page and wires keys, the mouse and the clipboard to them. Drawing is
//! `shell_draw`.
//!
//! One session per container while its page is open: kept across tab switches, ended when the page closes. The tab
//! redraws only when the shell writes or the person does something: no timer runs here.

use std::cell::Cell;
use std::rc::Rc;

use doze_desk::containers::shell::{Do, Ev, Press, Room, Session, ShellIn, ShellOut};
use doze_term::{Pick, SCROLLBACK, Screen, Size};
use gpui::{Bounds, Context, FocusHandle, Pixels, Point, Task};

use super::fetch::named;
use super::{ContainersView, PageTab};

#[path = "shell_draw.rs"]
mod draw;
#[path = "shell_input.rs"]
mod input;
pub(super) use draw::tab;

/// Where the grid was last drawn, and a cell's size: what turns a mouse position into a cell.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Grid {
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) cell: gpui::Size<Pixels>,
}

/// The tab's own state.
#[derive(Default)]
pub(crate) struct ShellPane {
    /// Whose shell (empty: none).
    pub(crate) who: String,
    pub(crate) session: Session,
    /// The program that runs (bash, sh), once it does.
    pub(crate) program: Option<String>,
    pub(crate) screen: Option<Screen>,
    /// The way to the shell; dropped, the session ends.
    to: Option<async_channel::Sender<ShellIn>>,
    /// What reads from the shell; dropped with the session.
    reading: Option<Task<()>>,
    /// Which session this is: what an older one still says is dropped.
    round: u64,
    pub(crate) grid: Rc<Cell<Grid>>,
    pub(crate) focus: Option<FocusHandle>,
    /// The terminal takes the keys when next drawn.
    pub(crate) focus_next: bool,
    /// A press is selecting.
    pub(crate) dragging: bool,
    /// Wheel movement not yet a whole line.
    pub(crate) wheel_left: f32,
}

impl std::fmt::Debug for ShellPane {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShellPane")
            .field("who", &self.who)
            .field("session", &self.session)
            .finish_non_exhaustive()
    }
}

/// The size a new screen starts at, before the tab is drawn and measured.
const FIRST: Size = Size {
    cols: 100,
    rows: 30,
    cell_w: 7,
    cell_h: 17,
};

impl ContainersView {
    /// Where the open container is, as a shell sees it: a doze stack's asleep one is its stack's to wake.
    pub(crate) fn shell_room(&self) -> Room {
        let name = self.open.as_deref().unwrap_or_default();
        Room::of_container(self.state.containers.iter().find(|c| c.name == name))
    }

    /// Steps the session and does what it says.
    pub(crate) fn shell_step(&mut self, ev: &Ev, cx: &mut Context<Self>) {
        let (after, what) = self.shell.session.step(self.shell_room(), ev);
        let moved = after != self.shell.session;
        self.shell.session = after;
        match what {
            Do::Nothing => {}
            Do::Open => self.shell_open(cx),
            Do::End => self.shell.to = None,
            // A stopped one started; a doze stack's asleep one woken by its stack (`ask` routes it there).
            Do::StartContainer | Do::WakeContainer => {
                let name = self.shell.who.clone();
                self.ask(doze_desk::containers::Ask::Start, &name, false, cx);
            }
        }
        if moved || what != Do::Nothing {
            cx.notify();
        }
    }

    /// Follows the page: the session ends when its container's page closes; the tab in view opens one for a
    /// running container. Called whenever what the page shows may have moved.
    pub(super) fn shell_follow(&mut self, cx: &mut Context<Self>) {
        let open = self.open.clone().unwrap_or_default();
        if !self.shell.who.is_empty() && self.shell.who != open {
            self.shell_step(&Ev::Closed, cx);
            self.shell = ShellPane::default();
        }
        if open.is_empty() {
            return;
        }
        if self.tab != PageTab::Shell {
            // A shell kept under another tab still ends when its container goes to sleep under it.
            if self.shell.who == open && self.shell.session.running() {
                self.shell_step(&Ev::Shown, cx);
            }
            return;
        }
        self.shell.who = open;
        self.shell_step(&Ev::Shown, cx);
    }

    /// The terminal takes the keys when it was asked to (a session opened, the tab chosen).
    pub(super) fn shell_focus(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if self.tab == PageTab::Shell
            && std::mem::take(&mut self.shell.focus_next)
            && let Some(f) = &self.shell.focus
        {
            window.focus(f, cx);
        }
    }

    /// A button of the tab.
    pub(crate) fn shell_press(&mut self, p: Press, cx: &mut Context<Self>) {
        self.shell_step(&Ev::Pressed(p), cx);
    }

    /// A fresh screen and a session from the hub, read on the UI's executor (no thread of the app's waits on it).
    fn shell_open(&mut self, cx: &mut Context<Self>) {
        let size = self.shell.screen.as_ref().map_or(FIRST, Screen::size);
        let palette = draw::palette(&crate::theme::tokens(cx));
        self.shell.screen = Some(Screen::new(size, SCROLLBACK, palette));
        self.shell.round += 1;
        self.shell.program = None;
        self.shell.focus_next = true;
        if self.shell.focus.is_none() {
            self.shell.focus = Some(cx.focus_handle());
        }
        let (who, name) = (self.held_id(&self.shell.who), self.shell.who.clone());
        let link = self.hub.container_shell(&who, (size.cols, size.rows));
        self.shell.to = Some(link.to);
        if let Some(pump) = link.pump {
            cx.background_executor().spawn(pump).detach();
        }
        let (from, round) = (link.from, self.shell.round);
        self.shell.reading = Some(cx.spawn(async move |this, cx| {
            while let Ok(said) = from.recv().await {
                let said = match said {
                    ShellOut::Failed(why) => ShellOut::Failed(named(&why, &who, &name)),
                    other => other,
                };
                if this
                    .update(cx, |v, cx| v.shell_heard(round, said, cx))
                    .is_err()
                {
                    return;
                }
            }
        }));
    }

    /// What the shell said.
    fn shell_heard(&mut self, round: u64, said: ShellOut, cx: &mut Context<Self>) {
        if round != self.shell.round {
            return;
        }
        match said {
            ShellOut::Began(program) => {
                self.shell.program = Some(program);
                self.shell_step(&Ev::Began, cx);
            }
            ShellOut::Bytes(b) => {
                let answer = self
                    .shell
                    .screen
                    .as_mut()
                    .map(|s| s.feed(&b))
                    .unwrap_or_default();
                self.shell_send(answer);
                // Drawn only while the tab shows; a hidden shell's screen still keeps up.
                if self.tab == PageTab::Shell {
                    cx.notify();
                }
            }
            ShellOut::Ended(code) => self.shell_step(&Ev::Ended(code), cx),
            ShellOut::Failed(why) => self.shell_step(&Ev::Failed(why), cx),
        }
    }

    /// Sends bytes to the shell, when one runs.
    pub(crate) fn shell_send(&self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        if let Some(to) = &self.shell.to {
            let _ = to.try_send(ShellIn::Keys(bytes));
        }
    }

    /// The tab was measured at `cols` by `rows` cells of `cell` pixels: the screen and the shell follow.
    pub(crate) fn shell_measured(
        &mut self,
        cols: u16,
        rows: u16,
        cell: (u16, u16),
        cx: &mut Context<Self>,
    ) {
        let Some(screen) = self.shell.screen.as_mut() else {
            return;
        };
        let size = Size {
            cols,
            rows,
            cell_w: cell.0,
            cell_h: cell.1,
        };
        if screen.resize(size) {
            let now = screen.size();
            if let Some(to) = &self.shell.to {
                let _ = to.try_send(ShellIn::Size(now.cols, now.rows));
            }
            cx.notify();
        }
    }

    /// The cell under `at` (window pixels), and whether on its right half.
    pub(crate) fn shell_cell(&self, at: Point<Pixels>) -> (u16, u16, bool) {
        let g = self.shell.grid.get();
        let (w, h) = (
            f32::from(g.cell.width).max(1.),
            f32::from(g.cell.height).max(1.),
        );
        let x = (f32::from(at.x - g.bounds.origin.x) / w).max(0.);
        let y = (f32::from(at.y - g.bounds.origin.y) / h).max(0.);
        // Whole cells, bounded by the screen (`Screen` holds them to its edge).
        let (col, row) = (
            x.floor().min(f32::from(u16::MAX)),
            y.floor().min(f32::from(u16::MAX)),
        );
        (row as u16, col as u16, x.fract() > 0.5)
    }

    /// A press in the terminal: a selection starts (a double press selects a word, a triple a line).
    pub(crate) fn shell_press_at(
        &mut self,
        at: Point<Pixels>,
        clicks: usize,
        cx: &mut Context<Self>,
    ) {
        let (row, col, right) = self.shell_cell(at);
        let pick = match clicks {
            0 | 1 => Pick::Chars,
            2 => Pick::Word,
            _ => Pick::Line,
        };
        if let Some(s) = self.shell.screen.as_mut() {
            s.select_from(row, col, right, pick);
            self.shell.dragging = true;
            cx.notify();
        }
    }

    /// The press moved, or let go.
    pub(crate) fn shell_drag(&mut self, at: Point<Pixels>, done: bool, cx: &mut Context<Self>) {
        if !self.shell.dragging {
            return;
        }
        let (row, col, right) = self.shell_cell(at);
        if let Some(s) = self.shell.screen.as_mut() {
            s.select_to(row, col, right);
            if done {
                self.shell.dragging = false;
                // A press with no movement selected nothing worth keeping.
                if s.selected().is_none() {
                    s.unselect();
                }
            }
            cx.notify();
        }
    }
}
