//! What the daemon says about one instance: its view, its processes, why it is awake, how its task last ran, and its
//! meters. Field order and `omitempty` follow Go's `internal/control/types.go` exactly, so a view re-encodes byte for
//! byte.

use crate::json::{is_false, is_zero_f64, is_zero_i64, is_zero_u16, is_zero_u64};
use crate::time::{GoDuration, Timestamp};
use serde::{Deserialize, Serialize};

/// A serialisable snapshot of one backend's state (Go `InstanceView`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstanceView {
    pub name: String,
    /// The block that declared it: `module`, `app`, `service` or `task`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// How a task last ran; `None` for anything else, and for a task that has not run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskView>,
    /// The command line of an app, service or task.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub run: String,
    /// The instances this one boots first, in the order it declared them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<String>,
    pub engine: String,
    /// The engine's phase (`reaped`, `booting`, `active`, `idle`, `crashing`, `failed`, `done`), never blended with the
    /// intents below: `doze_display::look` (via `words::look`) is the one place a word is made from them.
    pub state: String,
    pub version: String,
    pub pid: i64,
    pub conns: i64,
    /// Why the instance is awake.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub holders: Vec<HolderView>,
    pub started_at: Timestamp,
    /// When `conns` hit 0; drives the reap countdown. Go's `omitempty` never omits a time.
    pub idle_since: Timestamp,
    /// This instance's own idle time; zero means the stack's (`Response::idle_timeout`).
    #[serde(skip_serializing_if = "GoDuration::is_zero")]
    pub idle_after: GoDuration,
    /// Never sleeps: a portless app, or a block with `sleep = "never"`.
    #[serde(skip_serializing_if = "is_false")]
    pub always_on: bool,
    /// Rust daemon, additive: why it never sleeps: `told` (`sleep = "never"`), `no_port` or `own_port` (it holds its
    /// port itself). `first_use`: it is one of the last two, ran before a restart of the computer, and wakes with the first
    /// use of the project. Empty when it does sleep, and from a daemon that does not say.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stays: String,
    /// Resident bytes of the backend, 0 when reaped.
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub ram: i64,
    /// CPU usage percent (one core = 100), 0 when reaped.
    #[serde(skip_serializing_if = "is_zero_f64")]
    pub cpu: f64,
    /// The client-facing address.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub endpoint: String,
    /// The address the backend actually occupies (`host:port` or `unix:/path`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bind: String,
    /// Rust daemon, additive: where a client connects, finished: the name and port where it has a name (an IPv6
    /// endpoint keeps its brackets out of it), else the endpoint itself. Made once, by [`crate::address::address`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub address: String,
    /// Rust daemon, additive: what Open opens, finished: an https domain, else the URL the names registry gives a
    /// name the front door serves (port-less while a doze program holds :80), else a web URL of its own. Empty when
    /// it is not something a browser opens.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub open_url: String,
    /// The local DNS name, e.g. `orders-pg.<stack>.doze`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub domain: String,
    /// An app's own names outside the zone.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub domains: Vec<String>,
    /// The first of `domains` as the URL the front door serves over TLS.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub https: String,
    /// Reachable at its name but not at `127.0.0.1:<port>`, which something else holds.
    #[serde(skip_serializing_if = "is_false")]
    pub name_only: bool,
    /// Rust daemon, additive: `127.0.0.1:<port>` when doze listens there for it (its address with names off; its fixed
    /// port beside its own address with names on), so another stack whose start finds that port taken can say who has it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub localhost: String,
    /// The URL of the instance's web console, when it has one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub console: String,
    /// The module describes a console of tables and streams.
    #[serde(skip_serializing_if = "is_false")]
    pub has_console: bool,
    /// The tab the console asks to open on (`console`, `web` or empty).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub console_front: String,
    /// Where the module serves a web console, its address filled in.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub web_url: String,
    /// A name this instance wanted that another program holds, and which.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name_held: String,
    /// Rust daemon, additive: the `.doze` names in the environment it is started with ([`crate::given`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub given_names: Vec<String>,
    /// The full connection string.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// Rust daemon, additive: `url` as it is shown, when it holds a secret (a `sensitive` variable, or a password doze
    /// made): the secret as doze.hcl writes it, `postgres://shop:${var.password}@db.shop.doze:5432/shop`.
    /// Empty when `url` is shown as it is. [`InstanceView::shown`] says a text with it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url_shown: String,
    /// The directly addressable path behind a shared front door (a bucket URL, a queue URL, a topic ARN).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub resource: String,
    /// Rust daemon, additive: a container's ports beside its main one, in doze.hcl's order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<PortView>,
    /// The conventional env var (`DATABASE_URL`, …).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub env_var: String,
    /// Rust daemon, additive (not in Go's protocol 2; Go clients ignore it): the variables a client sets to reach this
    /// instance, as its module answers them (`DATABASE_URL` and the rest).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub env: std::collections::BTreeMap<String, String>,
    /// Rust daemon, additive: the client program the module declares (`psql`, `redis-cli`), for `doze connect`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client: String,
    /// Rust daemon, additive: the client command `doze connect` runs, resolved for this instance by its module's
    /// declaration ({host}, {port}, {url}, {password} filled in). `None` when its module declares no client.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect: Option<ClientView>,
    /// Where this instance's data is written.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub data_dir: String,
    /// The most recent boot or crash failure.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub last_error: String,
    /// Rust daemon, additive: watched files that changed and restart nothing, because its own programs have them open for
    /// writing: three at most, for `doze why`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub open_files: Vec<String>,
    /// How many more of them there are.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub open_files_more: u64,
    /// The last convergence failed or did not finish.
    #[serde(skip_serializing_if = "is_false")]
    pub tainted: bool,
    pub declared: bool,
    /// Not running by choice: `enabled = false` in the config, or `doze off`.
    #[serde(skip_serializing_if = "is_false")]
    pub disabled: bool,
    /// The config's half of `disabled`: only an edit to the file brings it back.
    #[serde(skip_serializing_if = "is_false")]
    pub paused: bool,
    /// Pinned: exempt from the idle reaper.
    #[serde(skip_serializing_if = "is_false")]
    pub keep_awake: bool,
    /// The display heading; empty means "infer from the engine".
    #[serde(skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// Failures in a row: crashes and failed starts close together, since it last stayed up or was stopped on purpose.
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub restart_count: i64,
    /// The budget of failures in a row, set while it is failing (`crashing`, or `failed` after a failed start or once
    /// doze gave up: `restart_count` past it).
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub restart_max: i64,
    /// When the next restart is due (`crashing`), or when an automatic wake may try again after a failed start.
    pub next_restart: Timestamp,
    /// The instance's descendant processes, each with its own meters.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<ProcView>,
    /// The latest liveness probe: `None` = not probed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub healthy: Option<bool>,
    /// Rust daemon, additive: what its running processes say is wrong with it (module protocol minor 6), worst first:
    /// `bad` and `warn`, for the note, the map, Needs you, the instance page and `doze doctor`. Empty while it is not
    /// running. Not a state: `state` is unchanged by it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<super::blocks::CheckView>,
    /// Rust daemon, additive: the image that a container's start waits for, while it is on its way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pulling: Option<PullingView>,
    /// Rust daemon, additive: what else its start is at: a `setup` or `on_ready` command that runs, a download, an
    /// `env_file` that is a named pipe nobody has written to yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doing: Option<PullingView>,
    /// Rust daemon, additive: its first start is not known to be finished, so a stop now cuts it, and the next start asks what
    /// becomes of its data: `at_work` (nothing yet says that it is ready for others), or `unfinished` (it is awake, and doze
    /// has not seen it finish). Said in every state while it runs. Empty for any other, and from a daemon that does not say.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub first_start: String,
    /// Rust daemon, additive: it does not run, and its first start was cut off: no connection wakes it before a person has
    /// said what becomes of its data.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub first_start_cut: bool,
    /// Rust daemon, additive: a container block's phase in the containers engine, as the daemon follows it (`starting`,
    /// `awake`, `not-ready`, `asleep`, `stopped`, `gone`, `unknown`); `state` is said from it. Empty for anything else, and from a daemon
    /// that does not follow the engine (one from before doze did): what the app and the CLI tell that daemon by.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub container: String,
    /// Rust daemon, additive: for a shared container, the projects that use it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub used_by: Vec<super::share::ShareProject>,
    /// Rust daemon, additive: for a shared container, the projects that used it and whose folder is gone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub once_used_by: Vec<super::share::ShareProject>,
    /// Rust daemon, additive: for a shared container, which data is in it: another word whenever it starts empty, sent
    /// before anything can connect to it. Empty until it was first made.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub data: String,
    /// Rust daemon, additive: for a shared container whose data is new, the connected projects that did not yet say
    /// that their apps are stopped (`share.quiet`). While there are any, no connection goes through to it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waits_for: Vec<super::share::ShareProject>,
    /// Rust daemon, additive: who keeps it asleep while its data, or that of something it uses, is copied or replaced:
    /// `doze backup, pid 123`. Nothing wakes it until that ends.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kept_asleep_by: String,
    /// Rust daemon, additive: what doze does before it wakes again, once who kept it asleep is gone: `putting back what a
    /// stopped restore left`. Empty while that one is there.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kept_asleep_while: String,
    /// Rust daemon, additive: for a shared container, no daemon runs it now, so nobody listens where it is reached: a
    /// connection is refused, and wakes nothing. Said from the record that the last daemon left.
    #[serde(default, skip_serializing_if = "is_false")]
    pub unserved: bool,
    /// Rust daemon, additive: for a container a block shares with other stacks (`shared = true`), the shared
    /// container's name (`shared_name`, or the one made from the image): which one it is. Its state is that
    /// container's, which this daemon does not know and does not say: `state` is the word `shared` until
    /// [`crate::shared::said`] folds the owner's view in.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub shared: String,
    /// Rust daemon, additive: with `shared`, the address that every project can reach the container at, when `address` is at
    /// this stack's own name for it: `postgres-18.shared.doze:5432`, beside `db.shop.doze:5432`. One container, one address.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub shared_address: String,
    /// Rust daemon, additive: who holds the port its last start could not listen on, as the daemon that saw the
    /// failure found it (`held.rs`). The failure's first line says the same in words ("127.0.0.1:8025 is held by
    /// post's mail"); this is for a page to act on, so nothing reads those words back. `None` once another failure,
    /// or none, is its last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_by: Option<HeldByView>,
    /// Rust daemon, additive: why its address is not its own now, in a line: `127.0.0.1:5432 is held by notes's db`. The
    /// view then says no address at all ([`InstanceView::nowhere`]): whoever used it would reach somebody else.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unreachable: String,
}

impl InstanceView {
    /// Takes every way to reach it out of the view, for `why`: another program answers there, or may. What nobody is told
    /// nobody uses, so this is done where the view is made, once for every command, the app, and an older doze that reads it.
    pub fn nowhere(&mut self, why: &str) {
        why.clone_into(&mut self.unreachable);
        for said in [
            &mut self.endpoint,
            &mut self.bind,
            &mut self.address,
            &mut self.domain,
            &mut self.open_url,
            &mut self.https,
            &mut self.localhost,
            &mut self.console,
            &mut self.web_url,
            &mut self.url,
            &mut self.url_shown,
            &mut self.resource,
            &mut self.shared_address,
        ] {
            said.clear();
        }
        self.env.clear();
        self.connect = None;
        for p in &mut self.ports {
            *p = PortView {
                name: std::mem::take(&mut p.name),
                ..PortView::default()
            };
        }
    }

    /// `text` as it is shown: this instance's `url` in it (`open_url`, `DB_URL=…`) as [`InstanceView::url_shown`]
    /// writes it.
    #[must_use]
    pub fn shown<'t>(&self, text: &'t str) -> std::borrow::Cow<'t, str> {
        doze_display::url_shown(text, &self.url, &self.url_shown)
    }

    /// The view with nothing secret in it, for a place that prints all of it (`doze status --json`). Without the
    /// client `doze connect` runs, and the variables that are not the `url`: they may hold the password alone.
    #[must_use]
    pub fn to_show(&self) -> InstanceView {
        let mut v = self.clone();
        for p in &mut v.ports {
            v.open_url = doze_display::url_shown(&v.open_url, &p.url, &p.url_shown).into_owned();
            p.url = p.shown().to_owned();
        }
        if self.url_shown.is_empty() {
            return v;
        }
        v.url = self.url_shown.clone();
        v.open_url = self.shown(&self.open_url).into_owned();
        v.env.retain(|_, value| value.contains(&self.url));
        for value in v.env.values_mut() {
            *value = self.shown(value).into_owned();
        }
        v.connect = None;
        v
    }
}

/// An image on its way, or what else a start is at (Rust daemon, additive).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PullingView {
    /// How far it is, in words: `pulling redis:8 · 2 of 6 layers`.
    pub said: String,
    pub since: Timestamp,
}

/// A port of a container beside its main one: `port "web" { … }` (Rust daemon, additive).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PortView {
    pub name: String,
    /// Where a client connects, finished, as [`InstanceView::address`].
    pub address: String,
    /// How: the port's own `url`, else http; empty for a UDP port with none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// As [`InstanceView::url_shown`].
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url_shown: String,
    /// As [`InstanceView::localhost`].
    #[serde(skip_serializing_if = "String::is_empty")]
    pub localhost: String,
    /// Its number in the container, when the container is up, this port had its time and nothing listens on it; else 0.
    /// A remark ([`PortView::remark`]) and no failure: the container serves its main port.
    #[serde(skip_serializing_if = "is_zero_u16")]
    pub unopened: u16,
}

/// What is said of port `name` of the container `block`, number `port` in it, that nothing there listens on.
#[must_use]
pub fn unopened(block: &str, name: &str, port: u16) -> String {
    format!(
        "{block} is up, but nothing listens on its port {port}: take port \"{name}\" out of doze.hcl, or use an image that opens it"
    )
}

impl PortView {
    /// That nothing listens on it, as every surface says it, when that is so; `block`: the container's name there.
    #[must_use]
    pub fn remark(&self, block: &str) -> Option<String> {
        (self.unopened != 0).then(|| unopened(block, &self.name, self.unopened))
    }

    /// `url` with nothing secret in it.
    #[must_use]
    pub fn shown(&self) -> &str {
        match self.url_shown.as_str() {
            "" => &self.url,
            shown => shown,
        }
    }

    /// What is said of where it is: its URL, else its address.
    #[must_use]
    pub fn place(&self) -> &str {
        match self.shown() {
            "" => &self.address,
            url => url,
        }
    }
}

/// Who holds a port a start could not listen on (Rust daemon, additive): this stack's own instance (`own`), another
/// stack's instance (`stack` and `service`) or its daemon (`stack` alone), else a process doze does not know (`pid`
/// and `command`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HeldByView {
    /// What the failure named: `127.0.0.1:8025`, or `port 3000` for every address.
    pub address: String,
    pub port: u16,
    #[serde(skip_serializing_if = "is_false")]
    pub own: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub stack: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub service: String,
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub pid: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub command: String,
}

impl HeldByView {
    /// The same, for the words (`doze_display::HeldBy`, whose `who` says it).
    #[must_use]
    pub fn words(&self) -> doze_display::HeldBy {
        doze_display::HeldBy {
            address: self.address.clone(),
            port: self.port,
            own: self.own,
            stack: self.stack.clone(),
            service: self.service.clone(),
            pid: self.pid,
            command: self.command.clone(),
        }
    }
}

/// How a task last ran (Go `TaskView`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskView {
    /// `done` or `failed`.
    pub result: String,
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub exit_code: i64,
    pub took_ms: i64,
    pub ran_at: Timestamp,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub why: String,
}

/// One reason an instance is awake (Go `HolderView`): a `dependant` (with `name`), a `pin`, open client
/// `connection`s (with `count`), or a `session` in its container (Rust daemon, additive: `name` says what uses it).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HolderView {
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub count: i64,
}

/// The client command for an instance (Rust daemon, additive): run `path` when it is set (the program in the engine's
/// own build), else `program` on `PATH`, else each of `fallbacks` on `PATH`, with `args` and `env` added to the
/// caller's environment.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClientView {
    pub program: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub env: std::collections::BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fallbacks: Vec<String>,
    /// For a container: the same client in it, for a machine that has none of the programs. Its image may have none
    /// either: only looking says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inside: Option<InsideView>,
}

/// A client command as it is run inside its container: `program` or a fallback of the [`ClientView`], with these.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InsideView {
    /// The container, as the containers engine names it.
    pub container: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// The password is here, never among the arguments.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub env: std::collections::BTreeMap<String, String>,
}

/// One descendant process of a supervised instance (Go `ProcView`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProcView {
    pub pid: i64,
    pub rss: i64,
    pub cpu: f64,
    pub cmd: String,
    pub depth: i64,
}

/// One running instance's meters, sampled for the `stats` topic (Go `StatView`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StatView {
    pub name: String,
    pub pid: i64,
    pub ram: i64,
    pub cpu: f64,
    pub conns: i64,
    /// An app's own subprocesses, each with its meters.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<ProcView>,
}
