//! A container's Shell tab: a terminal into the container, one session per container while its page is open. This
//! is the session's state and what the tab says, with no UI and no I/O: the hub carries the bytes
//! (`Hub::container_shell`), `doze-term` keeps the screen, the app draws.
//!
//! Opening the tab of a running container opens a shell (`bash` where the image has it, else `sh`). A sleeping one is
//! never woken by looking: the tab says so and waits for Start shell. A stopped one says so and offers Start. A shell
//! that ends leaves its screen and says how it ended, with Start again.

use doze_containers_client::control::ContainerPhase;
use doze_containers_view::shell::tab;

#[path = "shell_fixture.rs"]
pub mod fixture;

/// Where the container is, as a shell sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Room {
    /// Running (or dozing, or waking): a shell opens without waking anything.
    Runs,
    /// Asleep: a shell would wake it.
    Asleep,
    /// Stopped, or made and never started.
    Stopped,
    /// The engine does not have it.
    Gone,
}

impl Room {
    pub const ALL: [Room; 4] = [Room::Runs, Room::Asleep, Room::Stopped, Room::Gone];

    /// The room of a container in `phase` (`None`: no such container).
    #[must_use]
    pub fn of(phase: Option<ContainerPhase>) -> Room {
        match phase {
            Some(ContainerPhase::Running | ContainerPhase::Dozing | ContainerPhase::Waking) => {
                Room::Runs
            }
            Some(ContainerPhase::Asleep) => Room::Asleep,
            Some(ContainerPhase::Created | ContainerPhase::Exited) => Room::Stopped,
            None => Room::Gone,
        }
    }
}

/// The session.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Session {
    /// None yet.
    #[default]
    Idle,
    /// Asked for; the engine has not started it.
    Opening,
    /// A shell runs.
    Live,
    /// It ended: its exit code, when the engine said it.
    Ended(Option<i32>),
    /// It could not be opened: why, in words.
    Failed(String),
}

/// What a person pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// Start shell, Start again.
    Shell,
    /// Start (the container).
    Container,
}

/// What happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ev {
    /// The tab is in view (each time the page is drawn there or the engine's state moves).
    Shown,
    Pressed(Press),
    /// The hub says the shell runs.
    Began,
    /// The hub says it ended.
    Ended(Option<i32>),
    /// The hub says it could not be opened.
    Failed(String),
    /// The page closed (back to the list, another container).
    Closed,
}

/// What the app does about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Do {
    Nothing,
    /// Open a session (a fresh screen, `Hub::container_shell`).
    Open,
    /// End the session (drop its link: the engine hangs up the shell).
    End,
    /// Start the container (`Ask::Start`); the shell opens when it runs.
    StartContainer,
}

impl Session {
    /// Whether a session is under way (its link is held).
    #[must_use]
    pub fn running(&self) -> bool {
        matches!(self, Session::Opening | Session::Live)
    }

    /// The session after `ev`, with the container in `room`, and what to do.
    #[must_use]
    pub fn step(&self, room: Room, ev: &Ev) -> (Session, Do) {
        let keep = (self.clone(), Do::Nothing);
        match ev {
            Ev::Shown if *self == Session::Idle && room == Room::Runs => {
                (Session::Opening, Do::Open)
            }
            Ev::Pressed(Press::Shell)
                if !self.running() && matches!(room, Room::Runs | Room::Asleep) =>
            {
                (Session::Opening, Do::Open)
            }
            // Back to Idle, so the shell opens by itself once the container runs.
            Ev::Pressed(Press::Container) if !self.running() && room == Room::Stopped => {
                (Session::Idle, Do::StartContainer)
            }
            Ev::Began if *self == Session::Opening => (Session::Live, Do::Nothing),
            Ev::Ended(code) if self.running() => (Session::Ended(*code), Do::End),
            Ev::Failed(why) if self.running() => (Session::Failed(why.clone()), Do::End),
            Ev::Closed if self.running() => (Session::Idle, Do::End),
            Ev::Closed => (Session::Idle, Do::Nothing),
            _ => keep,
        }
    }

    /// What the tab shows.
    #[must_use]
    pub fn shown(&self, room: Room) -> Shown {
        let button = |p: Press, label: &'static str| Some((p, label));
        let again = match room {
            Room::Runs | Room::Asleep => button(Press::Shell, tab::START_AGAIN),
            Room::Stopped => button(Press::Container, tab::START),
            Room::Gone => None,
        };
        let (screen, line, button) = match self {
            Session::Idle => match room {
                Room::Runs => (false, tab::OPENING.to_owned(), None),
                Room::Asleep => (
                    false,
                    tab::ASLEEP.to_owned(),
                    button(Press::Shell, tab::START_SHELL),
                ),
                Room::Stopped => (
                    false,
                    tab::STOPPED.to_owned(),
                    button(Press::Container, tab::START),
                ),
                Room::Gone => (false, tab::GONE.to_owned(), None),
            },
            Session::Opening if room == Room::Asleep => (true, tab::WAKING.to_owned(), None),
            Session::Opening => (true, tab::OPENING.to_owned(), None),
            Session::Live => (true, String::new(), None),
            Session::Ended(code) => (true, tab::exited(*code), again),
            Session::Failed(why) => (false, why.clone(), again),
        };
        Shown {
            screen,
            line: Some(line).filter(|l| !l.is_empty()),
            button,
        }
    }
}

/// What the tab shows: the terminal or not, a line, a button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// The terminal's screen is drawn (a live shell, one opening, one that ended and left its output).
    pub screen: bool,
    /// A line over the screen, or in its place.
    pub line: Option<String>,
    /// A button and what it does.
    pub button: Option<(Press, &'static str)>,
}

/// What goes to a shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellIn {
    /// Bytes typed, pasted, or answered by the terminal.
    Keys(Vec<u8>),
    /// The screen's size changed: columns, rows.
    Size(u16, u16),
}

/// What comes from a shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellOut {
    /// It runs: which program.
    Began(String),
    /// What it wrote.
    Bytes(Vec<u8>),
    /// It ended: its exit code, when the engine said it.
    Ended(Option<i32>),
    /// It could not be opened: why.
    Failed(String),
}

/// Work a session needs run on the caller's executor (the scripted shell's echo); a real one's threads are the hub's.
pub type Pump = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>;

/// One session's two ends. Dropping `to` ends the session: the engine hangs up on the shell.
pub struct ShellLink {
    pub to: async_channel::Sender<ShellIn>,
    pub from: async_channel::Receiver<ShellOut>,
    /// Run it (on a background executor) for the session to work; `None` for a real engine's.
    pub pump: Option<Pump>,
}

impl std::fmt::Debug for ShellLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShellLink").finish_non_exhaustive()
    }
}

#[cfg(test)]
#[path = "shell_tests.rs"]
mod tests;
