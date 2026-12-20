//! The edge: the terminal and the engine. Everything here is I/O; what it means is in the core.
//!
//! One channel carries every [`Msg`]: a thread reads keys, one the `events` stream, one the `stats` stream, and a
//! worker answers what the model asks ([`Cmd`]). The loop waits on the channel for as long as the model says
//! nothing would change by time alone, and the key reader sleeps until a key, a resize or its stop ([`keys`]), so an
//! idle view costs a wake-up a minute.

mod clip;
mod engine;
mod keys;
mod logs;
mod shelf;
mod shell;

use crate::model::Model;
use crate::msg::{Cmd, Msg};
use crate::{update, view};
use doze_containers_view::stack::Routed;
use doze_containers_view::{Invocation, Os};
use ratatui_core::layout::Rect;
use ratatui_core::terminal::Terminal;
use ratatui_crossterm::CrosstermBackend;
use ratatui_crossterm::crossterm::terminal::{
    Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui_crossterm::crossterm::{cursor, execute};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{fmt, io};

/// Asks a doze stack's daemon for what is its to do, or says why it was not done. It is called on a thread of its
/// own, so the view keeps drawing while the daemon works.
#[derive(Clone)]
pub struct Stacks(pub Arc<Ask>);

/// What [`Stacks`] holds: the ask, and the words for why it was not done.
pub type Ask = dyn Fn(&Routed) -> Result<(), String> + Send + Sync;

impl fmt::Debug for Stacks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Stacks")
    }
}

/// What the live view is opened with.
#[derive(Debug, Clone)]
pub struct Options {
    /// The engine's control socket.
    pub socket: PathBuf,
    /// The engine's own log (`L`): a file, read as it is.
    pub log: PathBuf,
    /// How the program was typed.
    pub inv: Invocation,
    /// This program's version, for the hello.
    pub version: String,
    /// Whether to colour (a terminal, no `NO_COLOR`, no `--no-color`).
    pub color: bool,
    /// The person's zone in seconds east of UTC, for the times of log lines; `None` says them in UTC.
    pub zone: Option<i32>,
    /// How a doze stack's daemon is asked: `x` and Enter on its containers go there.
    pub stacks: Stacks,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// The terminal in the view's mode; dropping it gives the terminal back as it was.
struct Screen;

impl Screen {
    fn enter() -> io::Result<Screen> {
        enable_raw_mode()?;
        let screen = Screen;
        execute!(io::stdout(), EnterAlternateScreen, cursor::Hide)?;
        Ok(screen)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), cursor::Show, LeaveAlternateScreen);
        let _ = disable_raw_mode();
    }
}

/// Whether the window has room for the panel beside the list.
fn room_beside(terminal: &Terminal<CrosstermBackend<io::Stdout>>) -> bool {
    terminal
        .size()
        .is_ok_and(|s| crate::draw_home::fits(Rect::new(0, 0, s.width, s.height)))
}

/// Runs the live view on this terminal until the person leaves it (`q`, Ctrl-C).
///
/// # Errors
/// The terminal could not be put into, or drawn in, the view's mode.
pub fn run(o: &Options) -> io::Result<()> {
    let (tx, rx) = mpsc::channel();
    let engine = engine::Engine::start(o, tx.clone());
    let read = || keys::Tty::open().and_then(|t| keys::Keys::start(t, tx.clone()));
    let mut keys = Some(read()?);
    let screen = Screen::enter()?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    let mut model = Model::new(o.inv, Os::here(), &o.version, o.color, now_ms());
    model.zone = o.zone;
    model.fronted = clip::front_door_held();
    let mut drawn: Option<Model> = None;
    let result = 'view: loop {
        if drawn.as_ref() != Some(&model) {
            if let Err(e) = terminal.draw(|frame| view(&model, frame)) {
                break Err(e);
            }
            drawn = Some(model.clone());
        }
        model.beside = room_beside(&terminal);
        let wait = Duration::from_millis(model.tick_after_ms());
        let mut next = match rx.recv_timeout(wait) {
            Ok(msg) => Some(msg),
            Err(RecvTimeoutError::Timeout) => Some(Msg::Tick),
            Err(RecvTimeoutError::Disconnected) => break Ok(()),
        };
        // Everything that has arrived is taken in before the one redraw.
        while let Some(msg) = next {
            let (after, cmds) = update(model, msg, now_ms());
            model = after;
            for cmd in cmds {
                if let Cmd::Copy(a) = &cmd {
                    model = copy(model, a);
                    continue;
                }
                let Cmd::Shell(id) = cmd else {
                    engine.ask(cmd);
                    continue;
                };
                // The terminal goes to the shell: the key reader stops, the view leaves its screen (the terminal
                // stays raw), and both come back when the shell ends.
                if let Some(k) = keys.take() {
                    k.stop();
                }
                let _ = execute!(io::stdout(), cursor::Show, LeaveAlternateScreen);
                if let Err(why) = shell::open(&engine, &mut model, &rx, &id) {
                    let (after, _) = update(model, Msg::Refused(why), now_ms());
                    model = after;
                }
                // Cleared here, and a new terminal draws every cell: `Terminal::clear` first asks the terminal
                // where its cursor is, and on one that does not answer it gave up before clearing, leaving the
                // shell's lines under the view.
                let _ = execute!(
                    io::stdout(),
                    EnterAlternateScreen,
                    Clear(ClearType::All),
                    cursor::Hide
                );
                if let Ok(fresh) = Terminal::new(CrosstermBackend::new(io::stdout())) {
                    terminal = fresh;
                }
                keys = match read() {
                    Ok(k) => Some(k),
                    Err(e) => break 'view Err(e),
                };
                drawn = None;
            }
            next = rx.try_recv().ok();
        }
        if model.quit {
            break Ok(());
        }
    };
    if let Some(k) = keys {
        k.stop();
    }
    drop(screen);
    result.map_err(io::Error::other)
}

/// Copies `a`'s address to the terminal's clipboard here, where the terminal is written, and says so.
fn copy(model: Model, a: &crate::msg::Address) -> Model {
    let said = clip::copy(a).map_or_else(Msg::Refused, Msg::Said);
    update(model, said, now_ms()).0
}
