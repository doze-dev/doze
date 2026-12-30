//! The protocol's names: every op the daemon dispatches (Go `server.go`), the topics, the verbs, the fault kinds, and
//! the shapes a client asks with (Go `Subscription`, `LogQuery`, `Snapshot`), which are not sent as they are.

use super::frame::Response;
use super::instance::InstanceView;
use crate::time::{GoDuration, Timestamp};
use std::time::Duration;

macro_rules! names {
    ($(#[$meta:meta])* $name:ident { $($(#[$vm:meta])* $variant:ident = $text:literal,)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name {
            $($(#[$vm])* $variant,)*
        }

        impl $name {
            /// Every one, in Go's order.
            pub const ALL: &'static [$name] = &[$($name::$variant,)*];

            /// The name on the wire.
            pub fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $text,)*
                }
            }

            /// The one with this wire name.
            pub fn parse(s: &str) -> Option<$name> {
                match s {
                    $($text => Some($name::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

names! {
    /// Every op of protocol 2. Each answers with one response frame, except the streams: `subscribe`, `events`,
    /// and `logs` with `follow`. `cancel` is never answered: it ends the stream with its id.
    Op {
        Status = "status",
        Up = "up",
        Apply = "apply",
        Destroy = "destroy",
        Down = "down",
        Sleep = "sleep",
        Boot = "boot",
        Wake = "wake",
        Restart = "restart",
        Reset = "reset",
        Task = "task",
        Logs = "logs",
        Remove = "remove",
        KeepAwake = "keepawake",
        Pin = "pin",
        Off = "off",
        On = "on",
        Resources = "resources",
        Admin = "admin",
        /// Rust daemon, additive: what `apply` would change, changing nothing (`Response::changes`). A Go daemon
        /// answers "unknown op", so a client never applies by mistake when it asked for a plan.
        Plan = "plan",
        /// Rust daemon, additive: what `reset` of an instance would delete and leave, deleting nothing
        /// (`Response::reset`). An older daemon answers "unknown op", and its `reset` leaves a container's volumes.
        ResetPlan = "resetplan",
        /// Rust daemon, additive: where the data of each of `Request::names` is, and what sleeps while it is copied
        /// (`Response::data`). It changes nothing.
        Data = "data",
        /// Rust daemon, additive: `Request::names` and what uses them, stopped and kept so for as long as this stream is
        /// open, for who copies their data; with `wipe`, for who replaces it. A frame with a `Response` says that it is
        /// so: `lines` has what was awake, `result` a word for `release`. When the stream ends, whatever the reason,
        /// what was awake is woken. `Request::input` says who asks, for a person. Who copies says `holding` now and then:
        /// one that is silent for long is stopped itself, and the daemon ends its stream.
        Hold = "hold",
        /// Rust daemon, additive: who has the `hold` with the word `Request::input` is still at it.
        Holding = "holding",
        /// Rust daemon, additive: the `hold` with the word `Request::input` ends; answered once what was awake is again
        /// (`Response::lines`), or cannot be (`Response::error`).
        Release = "release",
        /// Rust daemon, additive: the project's record of its tasks is what a restore that is in place left for it.
        Restored = "restored",
        /// Rust daemon, additive: a person says that what the unfinished first start of a container left in its volumes is
        /// good. It is remembered for them until they are deleted. Starts nothing; of any other container it changes nothing.
        AsItIs = "asitis",
        /// Rust daemon, additive: the first start of a container that runs is asked what its block in doze.hcl asks by now, where only
        /// `ready`, `ready_timeout` or `port` differ from what the daemon runs with (`Response::result`, one of
        /// `crate::judged`). Stops and starts nothing.
        Judge = "judge",
        /// Rust daemon, additive: the stack's doze.hcl loaded through its module catalog, each module checking its own
        /// block (lint's second pass): its warnings as `lines`, unchecked module types as `unchecked`.
        Lint = "lint",
        /// Rust daemon, additive: part of one value in full (`Response::value`); wakes only with `wake`.
        Value = "value",
        /// Rust daemon, additive: one page of a console tree folder's children (`Response::children`). Never wakes.
        Children = "children",
        /// Rust daemon, additive: the stack's `output` blocks as the daemon's config evaluated them
        /// (`Response::outputs`), values and `sensitive` flags both. Wakes nothing.
        Outputs = "outputs",
        /// Rust daemon, additive: `status`, asked by who is about to use an address. What could not be listened for when the
        /// stack came up is tried again first, and what doze does not listen for itself is looked at: an address where
        /// another program answers is not said, with why (`InstanceView::unreachable`). Wakes nothing.
        Reach = "reach",
        /// Rust daemon, additive: doze.hcl read again for what needs no restart, today each block's `url` (and the
        /// `output`s that read one): what every reader is shown follows, and no instance is stopped or started.
        /// Refused when anything else that the daemon runs with changed, a block's or the stack's.
        Reread = "reread",
        /// Rust daemon, additive, the daemon of the shared containers alone, as all `share.` ops: a project uses one,
        /// by name and settings (`Request::share`). It is told where it is (`Response::share`), or refused with the
        /// code `differs`. Wakes nothing.
        ShareJoin = "share.join",
        /// The same, with the container awake and its data known: it answers when connections go through to it.
        ShareReady = "share.ready",
        /// Every shared container the project's doze.hcl has now (`ShareAsk::names`); it uses no other from here on.
        /// Nothing is stopped or deleted. Said at each start of a project, and again when the daemon is back.
        ShareKeep = "share.keep",
        /// The project stopped every app and task that uses the container, because its data is new (`ShareAsk::data`).
        /// Said twice, or of data that is not the newest, it changes nothing.
        ShareQuiet = "share.quiet",
        /// A newer doze (`Request::build`) asks the daemon of the shared containers to end, so its own can take its
        /// place. It decides under the lock that lets connections in: nobody is connected and nothing is being done for
        /// a project, and it ends; or it says why not, and nothing changes.
        ShareStop = "share.stop",
        /// Rust daemon, additive: a daemon that brought its project back after a restart ends, so that a person's `doze up`
        /// can start one with their environment. It decides under the lock that lets connections in: nothing is awake and
        /// nobody is being served, and it ends; or it says `in_use`, and nothing changes.
        GiveWay = "give_way",
        Subscribe = "subscribe",
        Events = "events",
        Cancel = "cancel",
    }
}

names! {
    /// What a subscription can follow.
    Topic {
        /// A full snapshot, then each instance as it changes.
        Instances = "instances",
        /// CPU and memory per running instance, on an interval.
        Stats = "stats",
        /// Journal events, from a sequence number on.
        Journal = "journal",
        /// Log lines for chosen instances.
        Logs = "logs",
        /// A module's console: its spec, its tables, a stream.
        Console = "console",
    }
}

names! {
    /// The things one can do to an instance (Go `Verb*`); each is also the name of its op.
    Verb {
        /// Converge and wake; an empty target is the whole stack.
        Up = "up",
        /// Start now, with dependencies.
        Wake = "wake",
        /// Stop, keeping data; an empty target is everything awake.
        Sleep = "sleep",
        /// Stop and start.
        Restart = "restart",
        /// Stop, wipe the data, provision fresh on the next wake.
        Reset = "reset",
        /// Run a task now, whatever its state.
        Task = "task",
        /// Toggle: keep awake past the idle timeout.
        Pin = "pin",
        /// Take out of this run: stop it, and nothing wakes it until `on`.
        Off = "off",
        /// Put back into this run; it wakes on the next connection.
        On = "on",
        /// Reconcile declared structure (Go `VerbSync`).
        Sync = "apply",
    }
}

impl Verb {
    /// The op that carries it.
    pub fn op(self) -> Op {
        match self {
            Verb::Up => Op::Up,
            Verb::Wake => Op::Wake,
            Verb::Sleep => Op::Sleep,
            Verb::Restart => Op::Restart,
            Verb::Reset => Op::Reset,
            Verb::Task => Op::Task,
            Verb::Pin => Op::Pin,
            Verb::Off => Op::Off,
            Verb::On => Op::On,
            Verb::Sync => Op::Apply,
        }
    }
}

/// The control protocol this crate speaks.
pub const PROTO_VERSION: i64 = 2;

/// As [`Subscription::since`], asks for every journal event kept.
pub const JOURNAL_FROM_START: u64 = u64::MAX;

/// The kinds of error a response's `code` names (Go `internal/fault`). `failed` and `interrupted` are never sent.
pub mod fault {
    pub const FAILED: &str = "failed";
    pub const USAGE: &str = "usage";
    pub const NOT_FOUND: &str = "not_found";
    pub const CONFIG_INVALID: &str = "config_invalid";
    pub const NO_CONFIG: &str = "no_config";
    pub const DAEMON_DOWN: &str = "daemon_down";
    pub const TIMEOUT: &str = "timeout";
    pub const NEEDS_CONFIRMATION: &str = "needs_confirmation";
    pub const INTERRUPTED: &str = "interrupted";
    /// Rust daemon, additive: the instance sleeps and the request did not ask to wake it.
    pub const ASLEEP: &str = "asleep";
    /// Rust daemon, additive: the instance is starting; asked again in a moment, it answers.
    pub const STARTING: &str = "starting";
    /// Rust daemon, additive: the instance is off (`doze off`, or `enabled = false`); nothing wakes it until it is on.
    pub const OFF: &str = "off";
    /// Rust daemon, additive: `share.stop` found somebody connected, or something under way for a project; or projects use
    /// the shared container that was to be removed.
    pub const IN_USE: &str = "in_use";
    /// Rust daemon, additive: `share.stop` came from a doze that is not newer than the daemon's.
    pub const NOT_NEWER: &str = "not_newer";
    /// Rust daemon, additive: the daemon is ending, to make room for a newer doze's. Once its lock is free, that one is
    /// to be started, and asked.
    pub const LEAVING: &str = "leaving";
    /// Rust daemon, additive: other projects use the shared container with other settings (`ShareView::differs`), and
    /// nobody said that it is to be changed for them too.
    pub const DIFFERS: &str = "differs";
    /// Rust daemon, additive: a project asked for a shared container without its settings, and is not on the record as one
    /// that uses it, or there is no such container.
    pub const NOT_A_USER: &str = "not_a_user";
}

/// What a subscribe request asks for (Go `Subscription`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Subscription {
    pub topics: Vec<Topic>,
    /// Scopes the `logs` and `console` topics (empty = every declared instance).
    pub names: Vec<String>,
    /// The journal sequence number to resume after: zero sends only events from now on, [`JOURNAL_FROM_START`]
    /// everything kept.
    pub since: u64,
    /// The stats sampling period (`None` = one second).
    pub interval: Option<Duration>,
    /// Recent log lines of each instance to send before following (zero = the default, negative = none).
    pub backlog: i64,
    /// The console stream panel to run; without one only tables are sent.
    pub panel: String,
    /// The row of the panel's table the stream follows.
    pub selector: String,
    /// Whose stream it is, told to the daemon of the shared containers: when the data of one is new, it is opened again
    /// once each connected project that uses it said `share.quiet`. A stream without one is not waited for.
    pub project: Option<super::share::ShareProject>,
}

impl Subscription {
    /// A subscription to these topics, with every other choice the daemon's default.
    pub fn to(topics: &[Topic]) -> Subscription {
        Subscription {
            topics: topics.to_vec(),
            ..Subscription::default()
        }
    }

    /// Whether it follows the topic.
    pub fn wants(&self, topic: Topic) -> bool {
        self.topics.contains(&topic)
    }
}

/// Which lines to read (Go `LogQuery`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogQuery {
    pub instance: String,
    /// 0 is the newest run, -1 the one before, a positive number a run by its id.
    pub run: i64,
    /// How many lines from the end (zero = the default).
    pub tail: i64,
    /// Drops lines older than this (zero = keep all).
    pub since: Timestamp,
}

/// The answer to "what is the stack doing" (Go `Snapshot`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub listen: String,
    pub idle_timeout: GoDuration,
    pub stack: String,
    pub dir: String,
    /// When the daemon read doze.hcl; zero from an older daemon.
    pub loaded: Timestamp,
    /// When it last read it again without a restart (`reread`); zero when it has not.
    pub reread: Timestamp,
    pub instances: Vec<InstanceView>,
}

impl From<Response> for Snapshot {
    fn from(r: Response) -> Snapshot {
        Snapshot {
            listen: r.listen,
            idle_timeout: r.idle_timeout,
            stack: r.stack,
            dir: r.dir,
            loaded: r.loaded,
            reread: r.reread,
            instances: r.instances,
        }
    }
}
