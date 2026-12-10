//! The edge: the terminal and the engine. Everything here is I/O; what it means is in the core.
//!
//! One channel carries every [`Msg`]: a thread reads keys, one the `events` stream, one the `stats` stream, and a
//! worker answers what the model asks ([`Cmd`]). The loop waits on the channel for as long as the model says
//! nothing would change by time alone, so an idle view costs a wake-up a minute and the key reader's polls.

mod clip;
mod engine;
mod logs;
mod shelf;
mod shell;

use crate::model::Model;
use crate::msg::{Cmd, Key, Msg};
use crate::{update, view};
use doze_containers_view::{Invocation, Os};
use ratatui_core::terminal::Terminal;
use ratatui_crossterm::CrosstermBackend;
use ratatui_crossterm::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui_crossterm::crossterm::terminal::{
    Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui_crossterm::crossterm::{cursor, execute};
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How often the key reader looks whether it should stop.
const KEY_POLL: Duration = Duration::from_millis(250);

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

fn key_of(code: KeyCode, mods: KeyModifiers) -> Option<Key> {
    Some(match code {
        KeyCode::Char('c') if mods.contains(KeyModifiers::CONTROL) => Key::Interrupt,
        // Alt with a key is no key of this view (and never a letter typed into the filter).
        KeyCode::Char(_) if mods.contains(KeyModifiers::ALT) => return None,
        KeyCode::Char(c) => Key::Char(c),
        KeyCode::Enter => Key::Enter,
        KeyCode::Esc => Key::Esc,
        KeyCode::Backspace | KeyCode::Delete => Key::Backspace,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        _ => return None,
    })
}

/// Reads keys and window changes until `stop` is set or the loop has gone.
fn read_keys(tx: &Sender<Msg>, stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        match event::poll(KEY_POLL) {
            Ok(false) => continue,
            Ok(true) => {}
            Err(_) => return,
        }
        let msg = match event::read() {
            Ok(Event::Key(k)) if k.kind != KeyEventKind::Release => {
                key_of(k.code, k.modifiers).map(Msg::Key)
            }
            Ok(Event::Resize(..)) => Some(Msg::Resize),
            Ok(_) => None,
            Err(_) => return,
        };
        if msg.is_some_and(|m| tx.send(m).is_err()) {
            return;
        }
    }
}

/// Runs the live view on this terminal until the person leaves it (`q`, Ctrl-C).
///
/// # Errors
/// The terminal could not be put into, or drawn in, the view's mode.
pub fn run(o: &Options) -> io::Result<()> {
    let (tx, rx) = mpsc::channel();
    let engine = engine::Engine::start(o, tx.clone());
    let stop = Arc::new(AtomicBool::new(false));
    let screen = Screen::enter()?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    let read = |stop: &Arc<AtomicBool>| {
        let (tx, stop) = (tx.clone(), Arc::clone(stop));
        std::thread::spawn(move || read_keys(&tx, &stop))
    };
    let mut keys = read(&stop);
    let mut model = Model::new(o.inv, Os::here(), &o.version, o.color, now_ms());
    model.zone = o.zone;
    model.fronted = clip::front_door_held();
    let mut drawn: Option<Model> = None;
    let result = loop {
        if drawn.as_ref() != Some(&model) {
            if let Err(e) = terminal.draw(|frame| view(&model, frame)) {
                break Err(e);
            }
            drawn = Some(model.clone());
        }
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
                stop.store(true, Ordering::Relaxed);
                let _ = keys.join();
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
                stop.store(false, Ordering::Relaxed);
                keys = read(&stop);
                drawn = None;
            }
            next = rx.try_recv().ok();
        }
        if model.quit {
            break Ok(());
        }
    };
    stop.store(true, Ordering::Relaxed);
    let _ = keys.join();
    drop(screen);
    result.map_err(io::Error::other)
}

/// Copies `a`'s address to the terminal's clipboard here, where the terminal is written, and says so.
fn copy(model: Model, a: &crate::msg::Address) -> Model {
    let said = clip::copy(a).map_or_else(Msg::Refused, Msg::Said);
    update(model, said, now_ms()).0
}
