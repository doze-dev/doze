//! The edge: the terminal and the engine. Everything here is I/O; what it means is in the core.
//!
//! One box takes every [`Msg`] ([`inbox`]): a thread reads keys, one the `events` stream, one the `stats` stream, and a
//! worker answers what the model asks ([`Cmd`]). The loop waits on the box for as long as the model says
//! nothing would change by time alone, and the key reader sleeps until a key, a resize or its stop ([`keys`]), so an
//! idle view costs a wake-up a minute.

mod carry;
mod clip;
mod engine;
mod files;
mod inbox;
mod keys;
mod last_lines;
mod logs;
mod modes;
mod shelf;
mod shell;
mod terminal;

#[cfg(test)]
mod gone_tests;

use crate::model::Model;
use crate::msg::{Cmd, Msg};
use crate::{update, view};
use doze_containers_view::stack::Routed;
use doze_containers_view::{Container, Invocation, Os};
use ratatui_core::terminal::Terminal;
use ratatui_crossterm::CrosstermBackend;

use inbox::{Inbox, Outbox};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{fmt, io};
use terminal::{Screen, writing};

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

/// Runs the live view on this terminal until the person leaves it (`q`, Ctrl-C).
///
/// # Errors
/// The terminal could not be put into, or drawn in, the view's mode.
pub fn run(o: &Options) -> io::Result<()> {
    let done = opened(o);
    if let Err(e) = &done {
        // It may have gone before the view stood.
        terminal::end_if_gone(e);
    }
    done
}

fn opened(o: &Options) -> io::Result<()> {
    let (tx, rx) = inbox::channel();
    let engine = engine::Engine::start(o, tx.clone());
    let screen = Screen::enter()?;
    let mut model = Model::new(o.inv, Os::here(), &o.version, o.color, now_ms());
    model.zone = o.zone;
    model.here = clip::names_here();
    model.home = std::env::var("HOME").ok();
    let mut open = Open {
        keys: Some(read_keys(&screen, &tx)?),
        terminal: Terminal::new(CrosstermBackend::new(io::stdout()))?,
        model,
        drawn: None,
        lent: false,
        screen,
        engine,
        tx,
        rx,
    };
    let result = open.until_left();
    if let Err(e) = &result {
        terminal::end_if_gone(e);
    }
    if let Some(k) = open.keys.take() {
        k.stop();
    }
    // The terminal first: the person has left.
    let Open {
        screen,
        engine,
        terminal,
        ..
    } = open;
    let_go(terminal);
    drop(screen);
    engine.leave();
    result.map_err(io::Error::other)
}

/// Drops `drawn_on`, which shows the cursor again and says on stderr when it cannot: that is the terminal that is gone
/// then, and saying it there is a panic.
fn let_go(mut drawn_on: Terminal<CrosstermBackend<io::Stdout>>) {
    let _writing = writing();
    if let Err(e) = drawn_on.show_cursor() {
        terminal::end_if_gone(&e);
        std::mem::forget(drawn_on);
    }
}

/// Reads keys from now on. Only with the terminal taken, which `_taken` stands for: a key typed before it is raw is held
/// back by it, and a reader that was there by then is told that there is something for ever, and never what.
fn read_keys(_taken: &Screen, tx: &Outbox) -> io::Result<keys::Keys> {
    keys::Tty::open().and_then(|t| keys::Keys::start(t, tx.clone()))
}

/// The view while it is open.
struct Open {
    model: Model,
    /// What is on screen.
    drawn: Option<Model>,
    terminal: Terminal<CrosstermBackend<io::Stdout>>,
    /// The key reader; none while a shell has the terminal.
    keys: Option<keys::Keys>,
    screen: Screen,
    /// A shell has had it since the last wait.
    lent: bool,
    engine: engine::Engine,
    tx: Outbox,
    rx: Inbox,
}

impl Open {
    /// Draws what changed and takes in what happens, until the person leaves.
    fn until_left(&mut self) -> io::Result<()> {
        let mut ticked = Instant::now();
        loop {
            self.draw()?;
            let drawn = Instant::now();
            self.model.size = self.terminal.size().ok().map(|s| (s.width, s.height));
            let wait = Duration::from_millis(self.model.tick_after_ms());
            let mut came = self.rx.wait(wait, drawn);
            // Time passes too while a log never stops.
            if came.is_empty() || ticked.elapsed() >= wait {
                ticked = Instant::now();
                came.push(Msg::Tick);
            }
            if terminal::goes_on() {
                terminal::again();
                self.fresh()?;
            }
            // Everything that has arrived is taken in before the one redraw; what comes meanwhile waits for the next.
            for msg in came {
                // Typed behind the key that opened a shell: for the shell, and it is over.
                if self.lent && matches!(msg, Msg::Key(_) | Msg::Pasted(_)) {
                    continue;
                }
                self.take(msg)?;
                if self.model.quit {
                    return Ok(());
                }
            }
            self.lent = false;
        }
    }

    /// Has every cell drawn again.
    fn fresh(&mut self) -> io::Result<()> {
        let new = Terminal::new(CrosstermBackend::new(io::stdout()))?;
        let_go(std::mem::replace(&mut self.terminal, new));
        self.drawn = None;
        Ok(())
    }

    fn draw(&mut self) -> io::Result<()> {
        if self.drawn.as_ref() != Some(&self.model) {
            let _writing = writing();
            self.terminal.draw(|frame| view(&self.model, frame))?;
            self.drawn = Some(self.model.clone());
        }
        Ok(())
    }

    /// Gives `msg` to the model and does what it asks for.
    fn take(&mut self, msg: Msg) -> io::Result<()> {
        for cmd in self.tell(msg) {
            match cmd {
                Cmd::Copy(a) => {
                    let said = {
                        let _writing = writing();
                        clip::copy(&a).map_or_else(Msg::Refused, Msg::Said)
                    };
                    self.tell(said);
                }
                Cmd::Shell(id) => self.hand_over(&id)?,
                cmd => self.engine.ask(cmd),
            }
        }
        Ok(())
    }

    fn tell(&mut self, msg: Msg) -> Vec<Cmd> {
        let (inv, os) = (self.model.inv, self.model.os);
        // The model is taken in whole and given back whole.
        let model = std::mem::replace(&mut self.model, Model::new(inv, os, "", false, 0));
        let (model, cmds) = update(model, msg, now_ms());
        self.model = model;
        cmds
    }

    /// Hands the terminal to a shell in container `id`: the view leaves its screen (the terminal stays raw) and comes
    /// back when the shell ends, on a new terminal that draws every cell. `Terminal::clear` would first ask the
    /// terminal where its cursor is, and on one that does not answer it gave up before clearing, leaving the shell's
    /// lines under the view.
    fn hand_over(&mut self, id: &str) -> io::Result<()> {
        if let Some(k) = self.keys.take() {
            k.stop();
        }
        let shell = || shell::open(&self.engine, &mut self.model, &self.rx, id);
        if let Err(why) = self.screen.lend(shell) {
            self.tell(Msg::Refused(why));
        }
        self.lent = true;
        self.fresh()?;
        self.keys = Some(read_keys(&self.screen, &self.tx)?);
        Ok(())
    }
}
