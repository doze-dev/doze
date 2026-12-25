//! The edge: the terminal and the engine. Everything here is I/O; what it means is in the core.
//!
//! One channel carries every [`Msg`]: a thread reads keys, one the `events` stream, one the `stats` stream, and a
//! worker answers what the model asks ([`Cmd`]). The loop waits on the channel for as long as the model says
//! nothing would change by time alone, and the key reader sleeps until a key, a resize or its stop ([`keys`]), so an
//! idle view costs a wake-up a minute.

mod clip;
mod engine;
mod files;
mod keys;
mod logs;
mod shelf;
mod shell;

use crate::model::Model;
use crate::msg::{Cmd, Msg};
use crate::{update, view};
use doze_containers_view::stack::Routed;
use doze_containers_view::{Container, Invocation, Os};
use ratatui_core::terminal::Terminal;
use ratatui_crossterm::CrosstermBackend;
use ratatui_crossterm::crossterm::event::{DisableBracketedPaste, EnableBracketedPaste};
use ratatui_crossterm::crossterm::terminal::{
    Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui_crossterm::crossterm::{cursor, execute};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{fmt, io};

/// The way to the doze stacks' daemons. Both are called on a thread of their own, so the view keeps drawing while a
/// daemon works.
#[derive(Clone)]
pub struct Stacks {
    /// Asks a stack's daemon for what is its to do, or says why it was not done.
    pub ask: Arc<Ask>,
    /// Fills in what the daemons say of their containers.
    pub tell: Arc<Tell>,
}

/// What [`Stacks::tell`] holds.
pub type Tell = dyn Fn(&mut [Container]) + Send + Sync;

/// What [`Stacks::ask`] holds: the ask, and the words for why it was not done.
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
        execute!(
            io::stdout(),
            EnterAlternateScreen,
            EnableBracketedPaste,
            cursor::Hide
        )?;
        Ok(screen)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(
            io::stdout(),
            DisableBracketedPaste,
            cursor::Show,
            LeaveAlternateScreen
        );
        let _ = disable_raw_mode();
    }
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
    model.home = std::env::var("HOME").ok();
    let mut drawn: Option<Model> = None;
    let result = 'view: loop {
        if drawn.as_ref() != Some(&model) {
            if let Err(e) = terminal.draw(|frame| view(&model, frame)) {
                break Err(e);
            }
            drawn = Some(model.clone());
        }
        model.size = terminal.size().ok().map(|s| (s.width, s.height));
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
                if let Some(k) = keys.take() {
                    k.stop();
                }
                terminal = match hand_over(&engine, &mut model, &rx, &id) {
                    Some(fresh) => fresh,
                    None => terminal,
                };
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

/// Hands the terminal to a shell in container `id` (the key reader has stopped): the view leaves its screen (the
/// terminal stays raw) and comes back when the shell ends, on a new terminal that draws every cell.
/// `Terminal::clear` would first ask the terminal where its cursor is, and on one that does not answer it gave up
/// before clearing, leaving the shell's lines under the view.
fn hand_over(
    engine: &engine::Engine,
    model: &mut Model,
    rx: &mpsc::Receiver<Msg>,
    id: &str,
) -> Option<Terminal<CrosstermBackend<io::Stdout>>> {
    let _ = execute!(
        io::stdout(),
        DisableBracketedPaste,
        cursor::Show,
        LeaveAlternateScreen
    );
    if let Err(why) = shell::open(engine, model, rx, id) {
        *model = update(model.clone(), Msg::Refused(why), now_ms()).0;
    }
    let _ = execute!(
        io::stdout(),
        EnterAlternateScreen,
        EnableBracketedPaste,
        Clear(ClearType::All),
        cursor::Hide
    );
    Terminal::new(CrosstermBackend::new(io::stdout())).ok()
}

/// Copies `a`'s address to the terminal's clipboard here, where the terminal is written, and says so.
fn copy(model: Model, a: &crate::msg::Address) -> Model {
    let said = clip::copy(a).map_or_else(Msg::Refused, Msg::Said);
    update(model, said, now_ms()).0
}
