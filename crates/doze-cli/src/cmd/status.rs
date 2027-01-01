//! `doze status` (aliases `tree`, `ls`, `ps`): every service, its state, where to reach it and what it uses, as Go's
//! table draws it (cmd/doze/tree_render.go; `tests/transcripts/status*.txt` hold the Go goldens). One model,
//! [`Report`], drawn as the grouped table, as the dependency tree (`--graph`) and as Go's `status --json` shape.
//!
//! With the daemon up everything comes from its snapshot: each declared instance with its kind, needs and endpoint.
//! With the daemon down, from doze.hcl's shape (read offline, [`crate::config`]): every declared service, stopped (nothing
//! listens for it, so a connection does not wake it), at the address it will answer on. What a daemon that died left
//! running is `running`, with its pid or its container ([`stopped`](crate::cmd::stopped)).
//!
//! Two differences from Go with the daemon down, both deliberate for now: a config with a mistake gets the error alone
//! (Go's `degradedStatus` also draws a shallow table above it), and a module block with no `port` shows "its module's
//! port" where Go's full load knows the number (the CLI reads doze.hcl without modules). A stack that declares
//! nothing prints "doze is not running" without an empty table.

use crate::cli::args::Status;
use crate::cmd::crashed::{self, Crashed};
use crate::cmd::{declared, stopped, unapplied, watch};
use crate::ctx::Ctx;
use crate::notice::Notices;
use crate::output::{Done, Mode, Outcome};
use crate::paint::Paint;
use crate::shared;
use crate::stack::{self, Stack};
use crate::table::Table;
use crate::view::View;
use doze_control::{InstanceView, Snapshot, words};
use doze_display::{Look, Tone};
use doze_order::Order;
use serde::Serialize;
use std::borrow::Cow;
use std::time::{Duration, SystemTime};

/// `doze status`.
pub(crate) fn run(ctx: &mut Ctx<'_>, mode: &Mode, a: &Status, notices: &mut Notices) -> Outcome {
    crate::cmd::folder_away::answers(ctx, mode)?;
    let stack = Stack::find(ctx, mode)?;
    if a.watch {
        return watch::run(ctx, mode, &stack, a.graph);
    }
    let (mut report, cfg) = match stack.read()? {
        Some(c) => {
            let mut r = Report::of(&stack::snapshot(&c)?, ctx.now);
            let silent = shared::fold(&ctx.home, &mut r.views, true);
            silent.into_iter().for_each(|why| notices.add(why));
            r.daemon = Some(c.daemon().cloned().unwrap_or_default());
            r.crashed = crashes(ctx, &stack, &r.views);
            engine_silent(ctx, &r.views, notices);
            // The graph has no line for it. A file that does not load now is said, and what runs is shown all the same.
            let read = mode.json || !a.graph;
            let cfg = read.then(|| crate::config::shape_of(ctx, mode, &stack.project).ok());
            r.unapplied = cfg
                .as_ref()
                .and_then(|cfg| unapplied::of(&stack, cfg.as_ref(), &c));
            let cfg = cfg.flatten();
            if mode.json {
                // What the file writes, for the app.
                r.written = cfg.as_ref().map(declared::written).unwrap_or_default();
            }
            (r, cfg)
        }
        None => {
            let cfg = crate::config::shape_of(ctx, mode, &stack.project)?;
            let mut r = Report::declared(declared::views(&cfg), ctx.now);
            let silent = shared::fold(&ctx.home, &mut r.views, false);
            silent.into_iter().for_each(|why| notices.add(why));
            let left = stopped::left(&stack, &cfg);
            r.nobody_runs(&left);
            left.unknown.into_iter().for_each(|why| notices.add(why));
            r.strangers(ctx.host, &cfg.stack());
            r.module_ports = declared::module_ports(&cfg);
            r.written = declared::written(&cfg);
            let had = doze_projects::load(stack.key.dir()).ok().flatten();
            r.not_back = had.and_then(|p| {
                let why = crate::after_restart::missed(ctx, &p);
                why.or_else(|| p.not_back().map(str::to_owned))
            });
            (r, Some(cfg))
        }
    };
    if let Some(cfg) = &cfg {
        report.first_starts(cfg);
    }
    if !mode.json && !a.graph {
        // One line when names, or https:// for them, are not set up here: a refused https says nothing at the client.
        report.hint =
            cfg.and_then(|cfg| crate::cmd::trust_hint::status_line(&cfg, &ctx.home, mode.out()));
        if let Some(why) = crate::after_restart::without_shell(&ctx.home, stack.key.dir()) {
            let line = mode.out().warn(&format!("it {why}")).into_owned();
            report.hint = Some(match report.hint.take() {
                Some(hint) => format!("{line}\n{hint}"),
                None => line,
            });
        }
    }
    Ok(Done::ok(if a.graph {
        View::Graph(Box::new(report))
    } else {
        View::Status(Box::new(report))
    }))
}

/// Says that the containers engine does not answer, when one of `views` is a container: nothing about it works then.
pub(crate) fn engine_silent(ctx: &Ctx<'_>, views: &[InstanceView], notices: &mut Notices) {
    if views.iter().any(|v| v.kind == "container")
        && let Some(why) = doze_daemon::container::silent_engine(&ctx.home)
    {
        notices.add(why);
    }
}

/// Those that run, after a run that crashed.
fn crashes(ctx: &Ctx<'_>, stack: &Stack, views: &[InstanceView]) -> Vec<Crashed> {
    let up = views
        .iter()
        .filter(|v| awake(&v.state) && v.shared.is_empty());
    let up: Vec<String> = up.map(|v| v.name.clone()).collect();
    crashed::before(stack, &up, &crate::cmd::logs::zone(ctx))
}

/// The stack, as status draws it.
#[derive(Debug, Clone)]
pub struct Report {
    pub(crate) running: bool,
    /// The stack's idle time, for "sleeps in".
    pub(crate) idle: Duration,
    pub(crate) now: SystemTime,
    /// The declared instances, in the daemon's order.
    pub(crate) views: Vec<InstanceView>,
    /// With the daemon down, the module blocks whose port is their module's default (unknown to the CLI).
    pub(crate) module_ports: Vec<String>,
    /// A line under the table about this machine (https:// for the names not set up), when there is one.
    pub(crate) hint: Option<String>,
    /// What of doze.hcl the running stack does not have yet ([`unapplied`]).
    pub(crate) unapplied: Option<unapplied::Unapplied>,
    /// The doze the daemon said it runs in its hello (an empty version: it predates saying it); `None` when stopped.
    pub(crate) daemon: Option<doze_control::Build>,
    /// What doze.hcl writes of each instance (`--json` only), by name.
    pub(crate) written: std::collections::BTreeMap<String, declared::Written>,
    /// Those that run, after a run that crashed.
    pub(crate) crashed: Vec<Crashed>,
    /// What a first start that was not finished says, by block.
    pub(crate) unfinished: std::collections::BTreeMap<String, String>,
    /// What a daemon that died left running, by block.
    pub(crate) left: std::collections::BTreeMap<String, String>,
    pub(crate) gone: stopped::Gone,
    /// Why it did not come back after the computer restarted, though it ran before.
    pub(crate) not_back: Option<String>,
}

impl Report {
    pub(crate) fn of(snap: &Snapshot, now: SystemTime) -> Report {
        Report {
            running: true,
            idle: snap.idle_timeout.to_std(),
            now,
            views: go_order(stack::declared(snap).cloned().collect()),
            module_ports: Vec::new(),
            hint: None,
            unapplied: None,
            daemon: None,
            written: std::collections::BTreeMap::new(),
            crashed: Vec::new(),
            unfinished: std::collections::BTreeMap::new(),
            left: std::collections::BTreeMap::new(),
            gone: stopped::Gone::default(),
            not_back: None,
        }
    }

    /// The stack as doze.hcl declares it, with no daemon running it.
    pub(crate) fn declared(views: Vec<InstanceView>, now: SystemTime) -> Report {
        Report {
            running: false,
            idle: Duration::ZERO,
            now,
            views,
            module_ports: Vec::new(),
            hint: None,
            unapplied: None,
            daemon: None,
            written: std::collections::BTreeMap::new(),
            crashed: Vec::new(),
            unfinished: std::collections::BTreeMap::new(),
            left: std::collections::BTreeMap::new(),
            gone: stopped::Gone::default(),
            not_back: None,
        }
    }

    /// Says of each whose first start was not finished what doze knows of that.
    pub(crate) fn first_starts(&mut self, cfg: &doze_config::Config) {
        let cut = crate::cmd::unfinished::cut_off(cfg, &self.views).into_iter();
        // What still runs of it is said, and is not cut yet.
        let cut = cut.filter(|name| !self.left.contains_key(name));
        let cut = cut.map(|name| (name, doze_daemon::container::CUT_OFF.to_owned()));
        let half = doze_daemon::container::unfinished_noted(cfg).into_iter();
        let half = half.map(|u| (u.block().to_owned(), u.happened()));
        self.unfinished = cut.chain(half).collect();
    }

    /// The grouped table and the line under it (Go `renderTable`).
    pub(crate) fn human(&self, p: Paint) -> String {
        let mut out = String::new();
        if !self.running {
            if self.views.is_empty() && self.left.is_empty() {
                return format!("{}\n", p.dim("doze is not running"));
            }
            out.push_str(&self.not_running(p));
        }
        let mut t = Table::new(&[
            "", "NAME", "ENGINE", "STATE", "ENDPOINT", "CONNS", "MEM", "CPU", "NOTE",
        ]);
        for (cat, label) in CATEGORIES {
            let mut rows: Vec<&InstanceView> =
                self.views.iter().filter(|v| category(v) == cat).collect();
            if rows.is_empty() {
                continue;
            }
            rows.order_by(|a, b| a.name.cmp(&b.name));
            t.label(label);
            for v in rows {
                t.row(self.cells(v, p));
                for port in &v.ports {
                    t.row(port_cells(&v.name, port, p));
                }
            }
        }
        out.push_str(&t.draw(p));
        out.push('\n');
        if self.running {
            out.push('\n');
            out.push_str(&p.dim(&self.summary(" · connect to any endpoint to wake it")));
            out.push('\n');
            if let Some(line) = self.left_asleep() {
                out.push_str(&line);
                out.push('\n');
            }
        }
        for line in self.left_of_others() {
            out.push_str(&p.warn(&line));
            out.push('\n');
        }
        if let Some(sk) = self.skew() {
            out.push_str(&p.warn(&sk.text));
            out.push('\n');
            out.push_str(&p.dim(&sk.detail));
            out.push('\n');
        }
        if let Some(h) = &self.hint {
            out.push_str(h);
            out.push('\n');
        }
        if let Some(it) = &self.unapplied {
            out.push_str(&it.line(p));
        }
        out
    }

    /// The daemon runs an older doze than this one: the same verdict, from the same field, as the app's banner.
    pub(crate) fn skew(&self) -> Option<doze_control::skew::Skew> {
        let said = self.daemon.as_ref()?;
        doze_control::skew::daemon_skew(Some(said), &crate::ctx::build(), "this doze's")
    }

    /// "4 awake · 81M resident", and what follows it. A container that projects share is not this stack's to count.
    pub(crate) fn summary(&self, tail: &str) -> String {
        let awake: Vec<&InstanceView> = self
            .views
            .iter()
            .filter(|v| awake(&v.state) && v.shared.is_empty())
            .collect();
        let ram: i64 = awake.iter().map(|v| v.ram).sum();
        match human_bytes(ram) {
            // Go prints "0 awake ·  resident" here; with nothing resident there is nothing to say about memory.
            b if b.is_empty() => format!("{} awake{tail}", awake.len()),
            b => format!("{} awake · {b} resident{tail}", awake.len()),
        }
    }

    /// Those asleep that do not wake with the others, and how they are woken.
    fn left_asleep(&self) -> Option<String> {
        let snap = words::snapshot(self.idle, &self.views);
        let names: Vec<&str> = (snap.instances.iter())
            .filter(|v| v.state == doze_display::State::Reaped)
            .map(|v| v.name.as_str())
            .collect();
        let mut hand = doze_display::by_hand(&snap);
        hand.retain(|n| names.contains(n));
        let lines = [
            doze_display::at_first_use(&snap),
            doze_display::wake_by_hand(&hand),
        ];
        let lines: Vec<String> = lines.into_iter().flatten().collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    fn cells(&self, v: &InstanceView, p: Paint) -> Vec<String> {
        let up = awake(&v.state);
        let dash = || p.dim("-").into_owned();
        let words = doze_control::words::instance(v);
        let mut note = doze_display::note(&words, self.idle, self.now);
        if !self.running {
            // As declared: nothing says yet when it would wake.
            let left = self.left.get(&v.name);
            note.text = left.unwrap_or(&v.unreachable).clone();
            note.bad = !note.text.is_empty();
        }
        if let Some(why) = self.unfinished.get(&v.name).filter(|_| !up)
            && !doze_daemon::container::unfinished::is_refusal(&note.text)
        {
            // What still runs of it comes first: that is ended, or looked at, before anything else is done.
            note.text = match self.left.get(&v.name) {
                Some(left) => format!("{left} · {why}"),
                None => why.clone(),
            };
            note.bad = true;
        }
        if let Some(c) = self.crashed.iter().find(|c| c.instance == v.name) {
            note.text = match note.text.as_str() {
                "" => c.note(),
                text => format!("{text} · {}", c.note()),
            };
        }
        if let Some(which) = doze_display::shared_as(&words) {
            note.text = match note.text.as_str() {
                "" => which,
                // What is wrong comes first: a narrow window cuts the end.
                text if note.bad => format!("{text} · {which}"),
                text => format!("{which} · {text}"),
            };
        }
        vec![
            glyph(v, p),
            p.bold(&v.name).into_owned(),
            p.dim(&engine_cell(v)).into_owned(),
            state_cell(v, p),
            endpoint_text(v).unwrap_or_else(|| {
                if self.module_ports.contains(&v.name) {
                    p.dim("its module's port").into_owned()
                } else {
                    dash()
                }
            }),
            if up && v.conns > 0 {
                format!("{}c", v.conns)
            } else {
                dash()
            },
            if v.ram > 0 {
                human_bytes(v.ram)
            } else {
                dash()
            },
            if up && v.cpu >= 0.5 {
                format!("{:.0}%", v.cpu)
            } else {
                dash()
            },
            if note.bad {
                p.fail(&note.text)
            } else {
                p.dim(&note.text)
            }
            .into_owned(),
        ]
    }

    /// Go's `status --json` result.
    pub(crate) fn json(&self) -> Json<'_> {
        Json {
            daemon: Daemon {
                running: self.running,
                skew: self.skew(),
                unapplied: self.unapplied.as_ref().map(unapplied::Unapplied::why),
                not_back: self.not_back.as_deref(),
            },
            services: self
                .views
                .iter()
                .map(|v| Service {
                    left: self.left.get(&v.name).map_or("", String::as_str),
                    crashed_at: (self.crashed.iter())
                        .find(|c| c.instance == v.name)
                        .map_or("", |c| &c.at),
                    ..service(v, self.running, self.written.get(&v.name))
                })
                .collect(),
        }
    }
}

/// A port of the container `block` beside its main one, in the row under the container's: its name, where it is, and
/// that nothing listens there.
fn port_cells(block: &str, port: &doze_control::PortView, p: Paint) -> Vec<String> {
    let mut cells = vec![String::new(); 9];
    if let [_, name, _, _, endpoint, .., note] = cells.as_mut_slice() {
        *name = p.dim(&format!("  {}", port.name)).into_owned();
        endpoint.clone_from(&port.address);
        if let Some(said) = port.remark(block) {
            *note = p.dim(&said).into_owned();
        }
    }
    cells
}

/// The groups, in the order the table shows them.
const CATEGORIES: [(Category, &str); 5] = [
    (Category::Module, "Modules"),
    (Category::Service, "Services"),
    (Category::App, "Apps"),
    (Category::Container, "Containers"),
    (Category::Task, "Tasks"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Category {
    Module,
    Service,
    App,
    Task,
    Container,
}

/// A `service` is a service, a `task` a task, a `container` a container, an `app` (the process engine) an app, everything
/// else a module.
fn category(v: &InstanceView) -> Category {
    match v.kind.as_str() {
        "service" => Category::Service,
        "task" => Category::Task,
        "container" => Category::Container,
        _ if v.kind == "app" || v.engine == "process" => Category::App,
        _ => Category::Module,
    }
}

/// Up, booting or dozing: a process is there.
pub(crate) fn awake(state: &str) -> bool {
    doze_display::State::parse(state).awake()
}

/// The state's glyph (`doze_display::look`), in its look's tone.
pub(crate) fn glyph(v: &InstanceView, p: Paint) -> String {
    let look = words::look(v);
    toned(p, look, look.glyph())
}

/// The state word (`doze_display::look`), with the restarts so far while it is crashing: "crashing 2/5".
pub(crate) fn state_cell(v: &InstanceView, p: Paint) -> String {
    let look = words::look(v);
    let word = toned(p, look, look.word());
    if look == Look::Crashing {
        format!("{word} {}/{}", v.restart_count, v.restart_max)
    } else {
        word
    }
}

/// `text` in the tone of `look`, as the terminal draws each tone.
fn toned(p: Paint, look: Look, text: &str) -> String {
    match look.tone() {
        Tone::Good => p.ok(text),
        Tone::Warn => p.warn(text),
        Tone::Cool => p.cmd(text),
        Tone::Bad => p.fail(text),
        Tone::Dim => p.dim(text),
        Tone::Text | Tone::Bright => text.into(),
    }
    .into_owned()
}

/// What the engine column says: `service`, `task`, `app`, or the module and its version.
pub(crate) fn engine_cell(v: &InstanceView) -> String {
    match category(v) {
        Category::Service => "service".into(),
        Category::Task => "task".into(),
        Category::App => "app".into(),
        // Its image: what it is, as a module's engine and version are.
        Category::Container => v.run.clone(),
        Category::Module if matches!(v.version.as_str(), "" | "builtin" | "0") => v.engine.clone(),
        Category::Module => format!("{} {}", v.engine, v.version),
    }
}

/// Where a client connects, as the table and the tree print it: the address the daemon (or, stopped, its rules) made
/// ([`doze_control::address::of`]), never split here; the app's Address row shows the same.
pub(crate) fn endpoint_text(v: &InstanceView) -> Option<String> {
    let a = doze_control::address::of(v);
    (!a.is_empty()).then_some(a)
}

/// Bytes as Go's `ui.HumanBytes`: `512K`, `43M`, `1.5G`; empty for none.
pub(crate) fn human_bytes(b: i64) -> String {
    const K: i64 = 1024;
    match b {
        ..=0 => String::new(),
        b if b < K * K => format!("{}K", b / K),
        b if b < K * K * K => format!("{}M", b / (K * K)),
        #[allow(clippy::cast_precision_loss)] // WHY: a size to one decimal place
        b => format!("{:.1}G", b as f64 / (K * K * K) as f64),
    }
}

/// Go's `statusJSON`: field names are a published contract.
#[derive(Debug, Serialize)]
pub(crate) struct Json<'a> {
    daemon: Daemon<'a>,
    services: Vec<Service<'a>>,
}

#[derive(Debug, Serialize)]
struct Daemon<'a> {
    running: bool,
    /// Why it did not come back after a restart of the computer; absent when it was not to, or did.
    #[serde(skip_serializing_if = "Option::is_none")]
    not_back: Option<&'a str>,
    /// Set when it runs an older doze than this one (its hello said which), with the fix.
    #[serde(skip_serializing_if = "Option::is_none")]
    skew: Option<doze_control::skew::Skew>,
    /// What of doze.hcl changed since it started, in words: `doze up` applies it.
    #[serde(skip_serializing_if = "Option::is_none")]
    unapplied: Option<&'a str>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Service<'a> {
    name: &'a str,
    engine: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    version: &'a str,
    group: &'static str,
    /// The shared container it is (`doze containers` acts on it by this name); absent for the stack's own.
    #[serde(skip_serializing_if = "str::is_empty")]
    shared: &'a str,
    /// The address every project has for that container, when `address` is this stack's own name for it.
    #[serde(skip_serializing_if = "str::is_empty")]
    shared_address: &'a str,
    /// The engine's phase, for scripts: `reaped`, `booting`, `active`, `idle`, `crashing`, `failed`, `done`; with no daemon
    /// `stopped`, or `running` for what one that died left.
    state: &'a str,
    /// What of it a daemon that died left running.
    #[serde(skip_serializing_if = "str::is_empty")]
    left: &'a str,
    /// When the run before this one crashed, on this machine's clock.
    #[serde(skip_serializing_if = "str::is_empty")]
    crashed_at: &'a str,
    /// The state as every surface says it (`doze_display::look`): `awake`, `dozing`, `off`, `paused`, `tainted`, …
    word: &'static str,
    enabled: bool,
    #[serde(skip_serializing_if = "str::is_empty")]
    endpoint: &'a str,
    /// Where a client connects, finished (`db.shop.doze:5432`).
    #[serde(skip_serializing_if = "str::is_empty")]
    address: &'a str,
    /// What Open opens, finished: port-less behind a doze front door.
    #[serde(skip_serializing_if = "blank")]
    open_url: Cow<'a, str>,
    #[serde(skip_serializing_if = "str::is_empty")]
    bind: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    domain: &'a str,
    /// Its connection string, a secret in it as doze.hcl writes it (`doze url` gives it whole).
    #[serde(skip_serializing_if = "blank")]
    url: Cow<'a, str>,
    /// A container's ports beside its main one, each with its name, its address and its URL.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    ports: Vec<doze_control::PortView>,
    /// Why no address is said: another program answers there.
    #[serde(skip_serializing_if = "str::is_empty")]
    unreachable: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    resource: &'a str,
    conns: i64,
    mem_bytes: i64,
    cpu_percent: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    depends_on: Vec<&'a str>,
    /// What the daemon knows of it; absent when no daemon runs the stack.
    #[serde(skip_serializing_if = "Option::is_none")]
    live: Option<InstanceView>,
    /// What doze.hcl writes of it: `run`, `port`, `domains`, `needs` (the file's order), `refs` (its words).
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    written: Option<&'a declared::Written>,
}

#[allow(clippy::ptr_arg)] // WHY: serde's skip_serializing_if passes the field itself
fn blank(s: &Cow<'_, str>) -> bool {
    s.is_empty()
}

fn service<'a>(
    v: &'a InstanceView,
    running: bool,
    written: Option<&'a declared::Written>,
) -> Service<'a> {
    let mut deps: Vec<&str> = v.needs.iter().map(String::as_str).collect();
    deps.order();
    Service {
        name: &v.name,
        engine: &v.engine,
        version: &v.version,
        group: match category(v) {
            Category::Module => "module",
            Category::Service => "service",
            Category::App => "app",
            Category::Task => "task",
            Category::Container => "container",
        },
        shared: &v.shared,
        shared_address: &v.shared_address,
        state: phase(v),
        left: "",
        crashed_at: "",
        word: words::look(v).word(),
        enabled: !v.paused,
        endpoint: &v.endpoint,
        address: &v.address,
        open_url: v.shown(&v.open_url),
        bind: &v.bind,
        domain: &v.domain,
        url: v.shown(&v.url),
        ports: v.to_show().ports,
        unreachable: &v.unreachable,
        resource: &v.resource,
        conns: v.conns,
        mem_bytes: v.ram,
        cpu_percent: v.cpu,
        depends_on: deps,
        live: running.then(|| v.to_show()),
        written,
    }
}

/// The phase a script reads: the daemon's own word, `reaped` when it sent none (or no daemon runs the stack).
fn phase(v: &InstanceView) -> &str {
    if v.state.is_empty() {
        "reaped"
    } else {
        &v.state
    }
}

/// The order Go's `status --json` lists services in: doze.hcl's modules and apps, then its services, then its tasks.
/// Within each the daemon's order stands (it is doze.hcl's declaration order).
pub(crate) fn go_order(mut views: Vec<InstanceView>) -> Vec<InstanceView> {
    views.order_by_key(|v| match v.kind.as_str() {
        "service" => 1,
        "task" => 2,
        _ => 0,
    });
    views
}

#[cfg(test)]
#[path = "look_tests.rs"]
mod look_tests;

#[cfg(test)]
#[path = "unopened_tests.rs"]
mod unopened_tests;
