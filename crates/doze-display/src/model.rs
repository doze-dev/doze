//! What the words are about: an instance as the daemon reports it, and the stack it belongs to.
//!
//! These carry only what the words read. The daemon's wire names are kept in the docs (`state`, `idle_since`, …) so
//! the protocol crate can fill them directly; a string the daemon sends that has a meaning here is parsed into an
//! enum once, at that boundary, and never compared as text again.

use std::time::{Duration, SystemTime};

/// The daemon's state word for an instance (`state`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum State {
    /// `active`: up, and something holds it.
    Active,
    /// `idle`: up with nobody holding it, counting down to sleep.
    Idle,
    /// `booting`: starting, or (for a task) running.
    Booting,
    /// `crashing`: exited by itself; the restart policy is trying again.
    Crashing,
    /// `failed`: a start did not complete.
    Failed,
    /// `error`.
    Error,
    /// `reaped`, or no state at all: asleep.
    #[default]
    Reaped,
    /// A word this crate does not know, drawn as it came.
    Other(String),
}

impl State {
    /// Reads the daemon's word. An empty word is asleep, as `reaped` is.
    #[must_use]
    pub fn parse(word: &str) -> Self {
        match word {
            "active" => Self::Active,
            "idle" => Self::Idle,
            "booting" => Self::Booting,
            "crashing" => Self::Crashing,
            "failed" => Self::Failed,
            "error" => Self::Error,
            "reaped" | "" => Self::Reaped,
            other => Self::Other(other.to_owned()),
        }
    }

    /// The word a person reads: awake, dozing (awake with nobody holding it, counting down to sleep), waking and
    /// asleep. Any other word is the daemon's own. (Go: `Word`.)
    #[must_use]
    pub fn word(&self) -> &str {
        match self {
            Self::Active => "awake",
            Self::Idle => "dozing",
            Self::Booting => "waking",
            Self::Reaped => "asleep",
            Self::Crashing => "crashing",
            Self::Failed => "failed",
            Self::Error => "error",
            Self::Other(word) => word,
        }
    }

    /// The process is up, counting one that is still booting. (Go: `Awake`.)
    #[must_use]
    pub fn awake(&self) -> bool {
        matches!(self, Self::Active | Self::Idle | Self::Booting)
    }
}

/// The block that declared an instance (`kind`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Kind {
    /// `module`: from the doze registry.
    Module,
    /// `app`: the project's own code.
    App,
    /// `service`: anything else the project runs.
    Service,
    /// `task`: runs once, then gets out of the way.
    Task,
    /// `container`: an image the containers engine runs, declared in the stack.
    Container,
    /// No kind given; listed with the modules.
    #[default]
    Unspecified,
    /// A kind this crate does not know.
    Other,
}

impl Kind {
    /// Reads the daemon's word.
    #[must_use]
    pub fn parse(word: &str) -> Self {
        match word {
            "module" => Self::Module,
            "app" => Self::App,
            "service" => Self::Service,
            "task" => Self::Task,
            "container" => Self::Container,
            "" => Self::Unspecified,
            _ => Self::Other,
        }
    }
}

/// One reason an instance is awake (`holders`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Holder {
    /// A running instance that needs it (`dependant`, with its name).
    Dependant(String),
    /// Open client connections (`connection`, with the count).
    Connections(u32),
    /// Pinned awake (`pin`).
    Pin,
    /// A use inside its container that doze was told of when it wanted to put it to sleep (`session`), in words that
    /// follow its name: `a command run in it has not ended`.
    Session(String),
    /// What it does by itself with nobody connected (`work`): `working (23% CPU) with nobody connected`.
    Work(String),
    /// A holder this crate does not know.
    Other,
}

/// How a task's last run ended (`task.result`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// `done`.
    Done,
    /// `failed`.
    Failed,
    /// Anything else.
    Other,
}

impl Outcome {
    /// Reads the daemon's word.
    #[must_use]
    pub fn parse(word: &str) -> Self {
        match word {
            "done" => Self::Done,
            "failed" => Self::Failed,
            _ => Self::Other,
        }
    }
}

/// How a task last ran (`task`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRecord {
    /// `result`.
    pub outcome: Outcome,
    /// `exit_code`.
    pub exit_code: i64,
    /// `took_ms`: how long the run took.
    pub took: Duration,
    /// `ran_at`; `None` when the daemon sent none.
    pub ran_at: Option<SystemTime>,
    /// `why`: what made it run.
    pub why: String,
}

impl TaskRecord {
    pub(crate) fn failed(&self) -> bool {
        self.outcome == Outcome::Failed
    }
}

/// One instance of a stack, as the daemon reports it (`InstanceView`). Times the daemon leaves out are `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // WHY: each is a flag of the wire format, not a state machine
pub struct Instance {
    /// `name`.
    pub name: String,
    /// `kind`.
    pub kind: Kind,
    /// `task`: how a task last ran; `None` for anything else, and for a task that has not run.
    pub task: Option<TaskRecord>,
    /// `run`: the command line of an app, service or task.
    pub run: String,
    /// `needs`: what it boots first, in the order it declared them.
    pub needs: Vec<String>,
    /// `engine`.
    pub engine: String,
    /// `state`.
    pub state: State,
    /// `version`.
    pub version: String,
    /// `holders`: why it is awake.
    pub holders: Vec<Holder>,
    /// `started_at`.
    pub started_at: Option<SystemTime>,
    /// `idle_since`: when the last hold went; drives the countdown to sleep.
    pub idle_since: Option<SystemTime>,
    /// `idle_after`: its own idle time; zero means the stack's.
    pub idle_after: Duration,
    /// `always_on`: it never sleeps.
    pub always_on: bool,
    /// `stays`: why it never sleeps, with `always_on`.
    pub stays: crate::Stays,
    /// `ram`: resident bytes, 0 asleep.
    pub ram: u64,
    /// `endpoint`: the client-facing address.
    pub endpoint: String,
    /// `address`: where a client connects, finished by the daemon (`doze_control::address`).
    pub address: String,
    /// `open_url`: what Open opens, finished by the daemon; empty when it is no web thing.
    pub open_url: String,
    /// `bind`: the address the backend occupies (`host:port` or `unix:/path`).
    pub bind: String,
    /// `domain`: its name in the local zone.
    pub domain: String,
    /// `name_only`: reachable at its name but not at `127.0.0.1:<port>`.
    pub name_only: bool,
    /// `console`: the URL of its web console, as the config said.
    pub console: String,
    /// `has_console`: the module describes a console of tables and streams.
    pub has_console: bool,
    /// `console_front`: the tab the console asks to open on (`console`, `web` or empty).
    pub console_front: String,
    /// `web_url`: where the module serves a web console.
    pub web_url: String,
    /// `name_held`: a name it wanted belongs to another program, and which.
    pub name_held: String,
    /// `url`: the full connection string.
    pub url: String,
    /// `url_shown`: `url` as it is shown, when it holds a secret; empty when it is shown as it is.
    pub url_shown: String,
    /// `resource`: the directly addressable path behind a shared front door.
    pub resource: String,
    /// `data_dir`: where its data is written.
    pub data_dir: String,
    /// `last_error`.
    pub last_error: String,
    /// `tainted`: its last sync did not finish.
    pub tainted: bool,
    /// `disabled`: not running by choice.
    pub disabled: bool,
    /// `paused`: `enabled = false` in doze.hcl.
    pub paused: bool,
    /// `keep_awake`: pinned.
    pub keep_awake: bool,
    /// `restart_count`: failures in a row (see [`crate::in_streak`]).
    pub restart_count: u32,
    /// `restart_max`: the budget of failures in a row, set while it is failing (past it: [`crate::gave_up`]).
    pub restart_max: u32,
    /// `next_restart`: when the next attempt is due.
    pub next_restart: Option<SystemTime>,
    /// `held_by`: who holds the port its last start could not listen on, as its daemon found it.
    pub held_by: Option<HeldBy>,
    /// `checks`: what its running processes say is wrong with it.
    pub checks: Vec<crate::health::Check>,
    /// `first_start`: whether a stop now cuts its first start.
    pub first_start: crate::FirstStart,
    /// `first_start_cut`: it does not run, and its first start was cut off.
    pub first_start_cut: bool,
    /// `shared`: the name of the shared container this is, which other stacks use too. The rest of the instance says
    /// that container's state.
    pub shared: Option<String>,
    /// `waits_for`: the stacks a shared container whose data is new waits for: each stops the apps that used the old.
    pub waits_for: Vec<String>,
    /// `kept_asleep_by`: who copies or replaces its data, or that of something it uses.
    pub kept_asleep_by: String,
    /// `pulling`: the image its start waits for, while it is on its way.
    pub pulling: Option<crate::Pulling>,
    /// `doing`: what else its start is at.
    pub doing: Option<crate::Pulling>,
    /// `kept_asleep_while`: that one is gone, and what doze does before it wakes again.
    pub kept_asleep_while: String,
    /// `unserved`: no daemon runs this shared container, so nobody listens for a connection to wake it.
    pub unserved: bool,
    /// A shared container that cannot be here at all (its port is another program's, its settings cannot be read): it was
    /// never started, so it has no log that says why; `last_error` does.
    pub absent: bool,
    /// What doze said last of an instance whose daemon does not answer any more: how it was, not how it is. No daemon says
    /// this of itself; who shows it does.
    pub last_word: bool,
}

/// Who holds a port a start could not listen on (`HeldByView`): this stack's own instance (`own`), another stack's
/// instance or daemon, else a process doze does not know (`pid`, `command`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeldBy {
    /// What the failure named: `127.0.0.1:8025`, or `port 3000`.
    pub address: String,
    pub port: u16,
    pub own: bool,
    pub stack: String,
    pub service: String,
    pub pid: i64,
    pub command: String,
}

impl HeldBy {
    /// Who, in words: "market's mail (this stack)", "post's mail", "the daemon of stack post", "nginx (pid 77)". The
    /// daemon writes it first in the failure, and every page says it the same.
    #[must_use]
    pub fn who(&self) -> String {
        match (self.own, self.stack.is_empty(), self.service.is_empty()) {
            (true, ..) => format!("{}'s {} (this stack)", self.stack, self.service),
            (false, false, false) => format!("{}'s {}", self.stack, self.service),
            (false, false, true) => format!("the daemon of stack {}", self.stack),
            (false, true, _) => format!("{} (pid {})", self.command, self.pid),
        }
    }

    /// A process doze did not start, which only asking may stop.
    #[must_use]
    pub fn stranger(&self) -> bool {
        self.stack.is_empty() && self.pid > 0
    }
}

/// `text` as it is shown: `url`, an instance's connection string, in it as `shown` writes it. `shown` is empty for a
/// `url` with no secret in it.
#[must_use]
pub fn url_shown<'t>(text: &'t str, url: &str, shown: &str) -> std::borrow::Cow<'t, str> {
    if shown.is_empty() || url.is_empty() || !text.contains(url) {
        std::borrow::Cow::Borrowed(text)
    } else {
        std::borrow::Cow::Owned(text.replace(url, shown))
    }
}

impl Instance {
    /// `text` as it is shown: this instance's `url` in it as [`Instance::url_shown`] writes it.
    #[must_use]
    pub fn shown<'t>(&self, text: &'t str) -> std::borrow::Cow<'t, str> {
        url_shown(text, &self.url, &self.url_shown)
    }

    /// One of the stack's own services: what every count and sum of a stack counts. A task runs once and is gone, and
    /// a container other stacks use too is not this one's.
    #[must_use]
    pub fn counts(&self) -> bool {
        !self.is_task() && self.shared.is_none()
    }

    pub(crate) fn is_task(&self) -> bool {
        self.kind == Kind::Task
    }

    pub(crate) fn last_run_failed(&self) -> bool {
        self.task.as_ref().is_some_and(TaskRecord::failed)
    }
}

/// What the stack is doing: its instances and the idle time they sleep after.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// The stack's idle time (`idle_timeout`).
    pub idle_timeout: Duration,
    /// Its instances, in the daemon's order.
    pub instances: Vec<Instance>,
}

impl Snapshot {
    /// The instance named `name`. (Go: `Find`.)
    #[must_use]
    pub fn find(&self, name: &str) -> Option<&Instance> {
        self.instances.iter().find(|v| v.name == name)
    }
}
