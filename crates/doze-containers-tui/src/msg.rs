//! What reaches the model, and what the model asks for. Both are plain data: the edge turns keys and the engine's
//! streams into [`Msg`]s and carries [`Cmd`]s out, so the core never touches a terminal or a socket.

use doze_containers_client::control::{DiskReclaimView, EngineView, Event, StatsView};
use doze_containers_view::Told;
use doze_containers_view::fold::Snapshot;
use doze_containers_view::stack::Routed;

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
    /// A window's height up.
    PageUp,
    /// A window's height down.
    PageDown,
    /// Ctrl-C: leaves, as `q` does.
    Interrupt,
    /// `^k`: the search box.
    Jump,
}

/// Something that happened.
#[derive(Debug, Clone, PartialEq)]
pub enum Msg {
    /// A key was pressed.
    Key(Key),
    /// Text was pasted: typed where something is being typed, ignored anywhere else.
    Pasted(String),
    /// The window changed size.
    Resize,
    /// Time passed (the edge sends one when [`crate::Model::tick_after_ms`] runs out).
    Tick,
    /// The stored state, read whole at opening, and after a reconnect that could not resume: none of it wakes
    /// anything.
    Snapshot(Box<Snapshot>),
    /// A reconnect resumed: the engine answers again, and its events follow from where the model left.
    Resumed,
    /// `engine.status`, asked while the engine wakes to read the step it is at.
    Status(EngineView),
    /// The engine answered a [`Cmd::Knock`].
    Answered,
    /// Something was asked of the engine just now, and whether it answers at all along with it.
    Asked,
    /// An event of the `events` stream.
    Event(Event),
    /// What the doze that runs each container's stack says of it, by the container's id.
    Told(Vec<(String, Told)>),
    /// A sample of the `stats` stream.
    Stats(StatsView),
    /// A sample of the meters, with when the engine took it (milliseconds since the Unix epoch). Rates are measured
    /// between the times samples were taken, not the times the loop got to them: samples that waited while a
    /// shell had the terminal all arrive in one moment.
    Sampled {
        /// When the engine took it.
        at_ms: u64,
        /// The sample.
        sample: StatsView,
    },
    /// Container `id`'s log is read from its kept end from here on: no line of an earlier reading follows.
    LogBegins {
        /// The container.
        id: String,
    },
    /// Lines of the log being read (of container `id`).
    LogLines {
        /// The container.
        id: String,
        /// The lines, safe to draw.
        lines: Vec<String>,
        /// How many lines before these came too fast to be drawn, and were let go.
        skipped: usize,
    },
    /// The last lines of container `id`'s kept log, read once for why it stopped.
    WhyLines {
        /// The container.
        id: String,
        /// The lines, safe to draw; or why they could not be read.
        lines: Result<Vec<String>, String>,
    },
    /// The log stream of container `id` ended: it sleeps or exited, or the screen was left.
    LogEnded {
        /// The container.
        id: String,
    },
    /// The engine answered a stop of container `id` (it stopped, or was refused): its row no longer says that it
    /// stops, whether or not an event said so first.
    StopAnswered {
        /// The container.
        id: String,
    },
    /// What takes more than one request ([`Cmd::Restart`], [`Cmd::Each`], [`Cmd::SaveFile`]) is over, done or refused.
    Done(Box<Cmd>),
    /// The engine found nothing to stop in container `id`: it had ended by itself.
    NothingToStop {
        /// The container.
        id: String,
    },
    /// The volumes, read again with their sizes ([`Cmd::Volumes`]).
    Volumes(Vec<doze_containers_client::control::VolumeView>),
    /// A clean-up was done: what went.
    Cleaned(DiskReclaimView),
    /// The engine's settings, as it said them: read, or just changed.
    Settings(Box<doze_containers_client::control::SettingsView>),
    /// What the engine said of the folder `path` of container `id`.
    Listed {
        /// The container.
        id: String,
        /// The folder asked for.
        path: String,
        /// Its entries, or why there are none.
        answer: Result<doze_containers_client::control::DirListing, crate::files::Refusal>,
    },
    /// What the engine said of the file `path` of container `id`, read for a preview.
    Previewed {
        /// The container.
        id: String,
        /// The file asked for.
        path: String,
        /// Its size, when the engine read it.
        size: Option<u64>,
        /// Its text, why it has none to show, or why it was not read.
        answer: Result<Result<String, doze_containers_view::files::NoText>, crate::files::Refusal>,
    },
    /// What this machine's disk said of the file `path`, read for a group's screen.
    FileRead {
        /// The file.
        path: String,
        /// Its text, or why it was not read.
        answer: Result<String, String>,
    },
    /// Something a key asked for was done: the words to say.
    Said(String),
    /// The engine refused something a key asked for: its words.
    Refused(String),
    /// The connection to the engine ended: why.
    Lost(String),
}

/// A container's address, as opening or copying it needs it (docs/addresses.md).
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
    /// Ask the doze that runs each stack what it says of its containers ([`Msg::Told`]). Wakes nothing.
    Tell,
    /// Ask `engine.status` (never wakes anything).
    Status,
    /// Ask whether the engine answers at all. Wakes nothing.
    Knock,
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
    /// `container.files`: list the folder `path` of container `id`. Without `wake`: a sleeping engine refuses.
    Files {
        /// The container.
        id: String,
        /// The folder, absolute.
        path: String,
    },
    /// `container.read`: the start of the file `path` of container `id`, for a preview. Without `wake`.
    Preview {
        /// The container.
        id: String,
        /// The file, absolute.
        path: String,
    },
    /// Read the file `path` of container `id` in pieces (`container.read`, without `wake`) into a new file in
    /// the folder the program was started in. Nothing there is written over.
    SaveFile {
        /// The container.
        id: String,
        /// Its name, for what is said of the save.
        name: String,
        /// The file, absolute.
        path: String,
    },
    /// Hand the terminal to a shell in container `id` (`container.exec` with a terminal; it wakes a sleeper).
    Shell(String),
    /// Read the kept logs of a group's members and follow them, all at once (`container.logs` of each: wakes
    /// nothing): each member's id, and whether its output is framed.
    GroupLogs(Vec<(String, bool)>),
    /// Follow container `id`'s log beside the ones being read, without closing them: a member of a group that
    /// runs again.
    LogsAlso {
        /// The container.
        id: String,
        /// Its output is framed.
        framed: bool,
    },
    /// Read a file of this machine (a Compose project's file, for its screen). Nothing is asked of the engine.
    ReadFile(String),
    /// These, one after another, each once the one before it was answered: a group's members started in the order
    /// they wait for each other.
    Each(Vec<Cmd>),
    /// These at once: a group's members stopped or put to sleep. None is lost when the view is left meanwhile.
    Together(Vec<Cmd>),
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
    /// Stops a container and starts it again: the person pressed `R`.
    Restart {
        /// The container.
        id: String,
        /// For a doze stack's: what its stack is asked to turn it off, then on.
        stack: Option<(Routed, Routed)>,
    },
    /// `engine.warm`: how long the VM stays up after its last container stops (`None`: always). Wakes nothing.
    KeepWarm(Option<u64>),
    /// `engine.settings`: read the engine's settings (never wakes anything).
    ReadSettings,
    /// `engine.configure`: change the settings it names. Wakes nothing and stops nothing.
    Configure(Box<doze_containers_client::control::Configure>),
    /// Puts a container to sleep.
    Sleep(String),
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
    /// `volume.list`: reading the list is what has the engine measure its volumes, and until then it knows no size of
    /// a new one. Asked when a size is about to be shown. Wakes nothing.
    Volumes,
    /// `image.remove`: the person said yes to the question.
    RemoveImage(String),
    /// `volume.remove`: the person typed the volume's name. The engine wakes for a volume its VM holds.
    RemoveVolume(String),
    /// `disk.reclaim`: the person said yes, or typed the word for volumes.
    Clean {
        /// Volumes too.
        volumes: bool,
    },
    /// `x` on a doze stack's container: its stack turns it off, as `doze off <block>` does. The engine is not asked
    /// behind the stack's back (it refuses).
    TurnOff { id: String, ask: Routed },
    /// Enter on a sleeping one of a stack: turned on if it was off, then woken, by its stack.
    TurnOn { ask: Routed },
    /// Connect again, the person pressed `r` while nothing answered: follow from the event the model expects next
    /// (its `next`), or read the stored state when it has none or the engine no longer holds that far back.
    Reconnect(Option<u64>),
}

impl Cmd {
    /// Whether it is the engine that does it.
    #[must_use]
    pub fn asks_engine(&self) -> bool {
        !matches!(
            self,
            Cmd::Tell
                | Cmd::Status
                | Cmd::Knock
                | Cmd::Open(_)
                | Cmd::Copy(_)
                | Cmd::Shell(_)
                | Cmd::ReadFile(_)
                | Cmd::LogsStop
                | Cmd::SaveLog { .. }
                | Cmd::EngineLog
                | Cmd::Reconnect(_)
        )
    }

    /// Whether doing it can wake the engine or a container.
    #[must_use]
    pub fn wakes(&self) -> bool {
        if let Cmd::Each(cmds) | Cmd::Together(cmds) = self {
            return cmds.iter().any(Cmd::wakes);
        }
        matches!(
            self,
            Cmd::WakeEngine
                | Cmd::Start(_)
                | Cmd::TurnOn { .. }
                | Cmd::Restart { .. }
                | Cmd::Shell(_)
                | Cmd::RemoveVolume(_)
                | Cmd::Clean { volumes: true }
        )
    }
}
