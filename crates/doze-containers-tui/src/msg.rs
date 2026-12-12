//! What reaches the model, and what the model asks for. Both are plain data: the edge turns keys and the engine's
//! streams into [`Msg`]s and carries [`Cmd`]s out, so the core never touches a terminal or a socket.

use doze_containers_client::control::{
    ContainerView, DiskReclaimView, DiskView, EngineView, Event, ImageView, StatsView, VolumeView,
};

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
    /// Lines of the log being read (of container `id`).
    LogLines {
        /// The container.
        id: String,
        /// The lines, safe to draw.
        lines: Vec<String>,
    },
    /// The last lines of container `id`'s kept log, read once for why it stopped.
    WhyLines {
        /// The container.
        id: String,
        /// The lines, safe to draw.
        lines: Vec<String>,
    },
    /// The log stream of container `id` ended: it sleeps or exited, or the screen was left.
    LogEnded {
        /// The container.
        id: String,
    },
    /// What the engine keeps beside containers, read for the images, volumes and disk screens (`image.list`,
    /// `volume.list`, `disk.usage` and the two dry runs of `disk.reclaim`): none of it wakes anything.
    Shelf {
        /// `image.list`.
        images: Vec<ImageView>,
        /// `volume.list`.
        volumes: Vec<VolumeView>,
        /// `disk.usage`, when it answered.
        disk: Option<DiskView>,
        /// `disk.reclaim` as a dry run, volumes kept.
        would: Option<DiskReclaimView>,
        /// The same with volumes.
        would_all: Option<DiskReclaimView>,
    },
    /// The engine answered a stop of container `id` (it stopped, or was refused): its row no longer says that it
    /// stops, whether or not an event said so first.
    StopAnswered {
        /// The container.
        id: String,
    },
    /// A clean-up was done: what went.
    Cleaned(DiskReclaimView),
    /// Something a key asked for was done: the words to say.
    Said(String),
    /// The engine refused something a key asked for: its words.
    Refused(String),
    /// The connection to the engine ended: why.
    Lost(String),
}

/// A container's address, as opening or copying it needs it (docs/containers/addresses.md).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    /// The container's name.
    pub container: String,
    /// How it is reached: what is shown, what is copied and opened.
    pub at: doze_containers_view::address::Address,
    /// How to connect to it when it is not a web server (`psql -h db.containers.doze -p 5432 -U postgres`).
    pub connect: Option<String>,
}

/// Something the model asks the edge to do. Only the ones [`Cmd::wakes`] names wake anything, and only a key (or
/// an answered question) asks for them.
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
    /// Open a web container's address with the system's opener; for anything else, say how to connect.
    Open(Address),
    /// Put a container's address on the clipboard of the terminal (OSC 52), as it is shown (a web one with its
    /// scheme).
    Copy(Address),
    /// Read container `id`'s kept log and follow it (`container.logs`: wakes nothing). `framed` says its
    /// output comes in frames.
    Logs {
        /// The container.
        id: String,
        /// Its output is framed.
        framed: bool,
    },
    /// Read the last lines of container `id`'s kept log once, for why it stopped (`container.logs`: wakes nothing).
    Why {
        /// The container.
        id: String,
        /// Its output is framed.
        framed: bool,
    },
    /// Hand the terminal to a shell in container `id` (`container.exec` with a terminal; it wakes a sleeper).
    Shell(String),
    /// Stop reading the log.
    LogsStop,
    /// Write `lines` to `file` in the folder the program was started in.
    SaveLog {
        /// The file's name.
        file: String,
        /// The lines.
        lines: Vec<String>,
    },
    /// `container.stop` with the container's own grace: the person pressed `x`. A sleeper is stopped as it is.
    Stop(String),
    /// `container.remove` of a stopped container: the person answered its question.
    Remove {
        /// The container.
        id: String,
        /// Its unnamed volumes go with it.
        volumes: bool,
    },
    /// `engine.stop` without exit: the engine sleeps. `force` is the yes to stopping what is awake.
    SleepEngine {
        /// Containers are awake, and the person said yes.
        force: bool,
    },
    /// Read the engine's own log from its file, and follow it. Wakes nothing: it needs no engine at all.
    EngineLog,
    /// Read what the engine keeps beside containers ([`Msg::Shelf`]): wakes nothing.
    Shelf,
    /// `image.remove`: the person said yes to the question.
    RemoveImage(String),
    /// `volume.remove`: the person typed the volume's name. The engine wakes for a volume its VM holds.
    RemoveVolume(String),
    /// `disk.reclaim`: the person said yes, or typed the word for volumes.
    Clean {
        /// Volumes too.
        volumes: bool,
    },
    /// Connect again and read the stored state: the person pressed `r` while nothing answered.
    Reconnect,
}

impl Cmd {
    /// Whether doing it can wake the engine or a container.
    #[must_use]
    pub fn wakes(&self) -> bool {
        matches!(
            self,
            Cmd::WakeEngine
                | Cmd::Start(_)
                | Cmd::Shell(_)
                | Cmd::RemoveVolume(_)
                | Cmd::Clean { volumes: true }
        )
    }
}
