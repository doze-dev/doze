//! What reaches the model, and what the model asks for. Both are plain data: the edge turns keys and the engine's
//! streams into [`Msg`]s and carries [`Cmd`]s out, so the core never touches a terminal or a socket.

use doze_containers_client::control::{ContainerView, DiskView, EngineView, Event, StatsView};

/// A key, as the model knows it (the edge maps the terminal's own).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// A character typed.
    Char(char),
    /// ⏎.
    Enter,
    /// esc.
    Esc,
    /// ⌫.
    Backspace,
    /// ↑.
    Up,
    /// ↓.
    Down,
    /// The first row.
    Home,
    /// The last row.
    End,
    /// Ctrl-C: leaves, as `q` does.
    Interrupt,
}

/// Something that happened.
#[derive(Debug, Clone, PartialEq)]
pub enum Msg {
    /// A key was pressed.
    Key(Key),
    /// The window changed size.
    Resize,
    /// Time passed (the edge sends one when [`crate::Model::tick_after_ms`] runs out).
    Tick,
    /// The stored state, read once at opening and after a reconnect: none of it wakes anything.
    Loaded {
        /// `engine.status`.
        engine: EngineView,
        /// `container.list`.
        containers: Vec<ContainerView>,
        /// `disk.usage`, when it answered.
        disk: Option<DiskView>,
    },
    /// `engine.status`, asked while the engine wakes to read the step it is at.
    Status(EngineView),
    /// An event of the `events` stream.
    Event(Event),
    /// A sample of the `stats` stream.
    Stats(StatsView),
    /// The engine refused something a key asked for: its words.
    Refused(String),
    /// The connection to the engine ended: why.
    Lost(String),
}

/// Something the model asks the edge to do. Only [`Cmd::WakeEngine`] and [`Cmd::Start`] wake anything, and only
/// a key asks for them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cmd {
    /// Read the stored state: `engine.status`, `container.list`, `disk.usage`.
    Load,
    /// Ask `engine.status` (never wakes anything).
    Status,
    /// `engine.wake`: the person pressed `w`, or `r` after a failed wake.
    WakeEngine,
    /// `container.start` of a sleeping container (its id): the person pressed ⏎ on it.
    Start(String),
    /// Open `http://localhost:<port>` with the system's opener.
    OpenPort(u16),
    /// Connect again and read the stored state: the person pressed `r` while nothing answered.
    Reconnect,
}

impl Cmd {
    /// Whether doing it can wake the engine or a container.
    #[must_use]
    pub fn wakes(&self) -> bool {
        matches!(self, Cmd::WakeEngine | Cmd::Start(_))
    }
}
