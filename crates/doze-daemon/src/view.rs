//! An instance as the wire carries it (Go's `handler.view` and `snapshot`): what the engine knows (state, pid, conns,
//! holders, times, restarts, a task's last run) with what the config says ([`Labels`]).

use doze_control::{GoDuration, HolderView, InstanceView, PullingView, TaskView, Timestamp};
use doze_engine::applied::TaskRecord;
use doze_engine::{Engine, Holder, Instance, State};
use doze_order::Order;

/// What the config says about one instance, for the view (the engine does not know these).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Labels {
    /// `service`, `task`, or a module kind.
    pub kind: String,
    /// The engine (module) name: `postgres`, `app`, ….
    pub engine: String,
    pub version: String,
    /// The command line an app runs, as words for people: a secret in it as doze.hcl writes it.
    pub run: String,
    pub needs: Vec<String>,
    /// Where clients reach it (`host:port`).
    pub endpoint: String,
    pub domain: String,
    pub url: String,
    /// `url` as it is shown, when it holds a secret ([`InstanceView::url_shown`]).
    pub url_shown: String,
    /// `url` is the instance's own to say (a container's or a service's `url` in doze.hcl): shown as it is, as a
    /// module's is, never replaced by what Open opens.
    pub own_url: bool,
    pub env_var: String,
    /// What a client sets to reach it, as its module answers (additive to Go's view).
    pub env: std::collections::BTreeMap<String, String>,
    /// The client program its module declares (additive).
    pub client: String,
    /// The client command, rendered for this instance at [`Labels::endpoint`] when the view is made (additive): binding
    /// sets the endpoint after the labels are made, and the client dials where the view says it is.
    pub connect: Option<ClientTemplate>,
    /// Where it really listens (its own address, or 127.0.0.1), when doze fronts it.
    pub bind: String,
    /// An app's own domains, and the https URL of the first (names on).
    pub domains: Vec<String>,
    pub https: String,
    /// An app with an address of its own that could not also have 127.0.0.1 at its port.
    pub name_only: bool,
    /// `127.0.0.1:<port>` when doze listens there for it (additive).
    pub localhost: String,
    /// A container's ports beside its main one, finished.
    pub ports: Vec<doze_control::PortView>,
    /// Which of its names another program holds, said for status and doctor.
    pub name_held: String,
    /// The `.doze` names in the environment it is started with.
    pub given_names: Vec<String>,
    /// Where its module serves a web console, its address filled in; the tab the console asks to open on.
    pub web_url: String,
    pub console_front: String,
    /// The module describes a console (its manifest has one).
    pub has_console: bool,
    /// What Open opens ([`InstanceView::open_url`]), as far as the config and the grant say.
    pub open: Open,
    /// `enabled = false` in the config.
    pub paused: bool,
    /// [`doze_config::Instance::is_direct_app`].
    pub direct_app: bool,
    pub group: String,
}

/// What Open opens for an instance, resolved when its view is made (the address after binding, the registry as it is).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Open {
    /// Nothing a browser opens: a task, a TCP port, a socket.
    #[default]
    Nothing,
    /// A URL of its own: its https domain, a module's http URL.
    At(String),
    /// Its main listener speaks http at its address, which nothing fronts.
    Address,
    /// The front door serves its name: the URL the names registry gives the name, else its address.
    Name,
    /// The front door serves its web page (doze.hcl `console`, or a container's `port` block) by its name: that URL with the page's path, else the
    /// page's own URL.
    Page(doze_config::console::Console),
}

/// A module's client for one instance, all but its address: its command, the connection URL (`{url}`, `{password}`)
/// and the module's text attributes (`{region}`). `{host}` and `{port}` are filled from the endpoint the view says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientTemplate {
    pub cmd: doze_module_proto::msg::hints::ClientCommand,
    pub url: String,
    pub extras: std::collections::BTreeMap<String, String>,
    /// For a container: where the client reaches it from inside.
    pub inside: Option<Inside>,
}

/// A container as a program in it reaches what it serves: on 127.0.0.1, at the container's own port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inside {
    /// Its name in the containers engine.
    pub container: String,
    pub port: u16,
}

/// The client `doze connect` runs on `l`'s instance, at the address the view says (`endpoint`), never the one the
/// config declared before binding placed it.
pub(crate) fn connect(l: &Labels) -> Option<doze_control::ClientView> {
    l.connect
        .as_ref()
        .map(|t| crate::client::render(t, &l.endpoint))
}

/// What a view reads besides the engine and the config: the names registry as read now (its URL through the front
/// door), who holds the port each failed start could not have (`held_by`), and what is known of a shared container
/// (`used_by`, `data`, `waits_for`).
#[derive(Debug, Default)]
pub(crate) struct Around {
    pub(crate) names: Option<doze_names::Peek>,
    pub(crate) held: std::sync::Arc<crate::held::Said>,
    /// What this stack uses of containers another daemon runs.
    pub(crate) uses: crate::share::Uses,
    pub(crate) shares: Option<crate::share::Shares>,
    /// What work under way keeps out of the run, though nobody turned it off.
    pub(crate) kept_off: crate::work::KeptOff,
    /// Names lead nowhere on this machine, as far as it was looked at ([`crate::names::Zone::lost`]).
    pub(crate) names_lost: bool,
    /// What of the run before a restart waits for the first use of the project.
    pub(crate) kept: Option<std::sync::Arc<crate::came_back::Kept>>,
}

/// Every declared instance, in the engine's (name) order, and among them the shared containers that cannot be here. A
/// container block's state is its phase in the containers engine (`containers`, as the daemon follows it), never the
/// stack's own copy. That of a shared container this stack uses is another daemon's to say.
pub(crate) fn snapshot(
    e: &Engine,
    labels: &std::collections::BTreeMap<String, Labels>,
    containers: &[std::sync::Arc<crate::container::ContainerPlanner>],
    around: &Around,
) -> Vec<InstanceView> {
    let all = e.snapshot();
    let here = all.iter().map(|i| {
        let mut v = view(e, i, labels.get(&i.name), around);
        if let Some(p) = containers.iter().find(|p| p.want().block == i.name) {
            followed(&mut v, i, &p.said());
            v.pulling = p.pulls();
            v.first_start = p.first_start_word().into();
            // One that is on its way is not cut yet, though the engine shows it down for a moment.
            v.first_start_cut = i.state != State::Booting && p.is_cut_off();
            // One that is late says what is missing itself.
            let first = || p.first_start_said().filter(|_| v.checks.is_empty());
            if let Some((id, name)) = first().filter(|_| p.seen() == crate::container::Seen::Awake)
            {
                v.checks.push(doze_control::CheckView {
                    id: id.into(),
                    name,
                    status: "warn".into(),
                    ..Default::default()
                });
            }
            for shut in p.unopened() {
                let its = v.ports.iter_mut().find(|port| port.name == shut.name);
                its.into_iter().for_each(|port| port.unopened = shut.inside);
            }
        }
        v
    });
    let mut views: Vec<InstanceView> = here.collect();
    let used = around.uses.values();
    views.extend(used.map(|s| s.view(labels.get(s.block()), around.names.as_ref())));
    if let Some(shares) = &around.shares {
        let absent = shares.absent_views(around.names.is_some());
        // One that came back meanwhile is above.
        let come = |v: &InstanceView| all.iter().any(|i| i.name == v.name);
        views.extend(absent.into_iter().filter(|v| !come(v)));
    }
    views.order_by(|a, b| a.name.cmp(&b.name));
    views
}

/// A container block's view said from the engine's phase `seen` (`truth::shown`); its intents (`disabled`, `paused`)
/// travel beside it, as every instance's do. One that is late says so as a condition of a running instance, in the
/// engine's own words, so that every surface that says conditions says what was missing.
pub(crate) fn followed(v: &mut InstanceView, i: &Instance, said: &crate::container::truth::Heard) {
    v.container = said.seen.word().into();
    v.state = crate::container::truth::shown(i.state, said.seen).into();
    if let Some(late) = &said.late {
        v.healthy = Some(false);
        v.checks.push(doze_control::CheckView {
            id: "not_ready".into(),
            name: late.why.clone(),
            status: "warn".into(),
            ..Default::default()
        });
    }
}

/// What the config says of an instance, where it is reached and how a client connects: the part of a view that the
/// engine has no word in, and the same for a container that another daemon runs.
pub(crate) fn declared(
    name: &str,
    l: Option<&Labels>,
    names: Option<&doze_names::Peek>,
) -> InstanceView {
    let mut l = l.cloned().unwrap_or_default();
    let address = doze_control::address::address(&l.domain, &l.endpoint);
    let open_url = crate::address::open_url(&l.open, &l.domain, &address, names);
    let own = l.kind == "module" || l.own_url;
    let url = crate::address::url(own, &l.open, std::mem::take(&mut l.url), &open_url);
    let connect = connect(&l);
    InstanceView {
        name: name.to_owned(),
        kind: l.kind,
        run: l.run,
        needs: l.needs,
        engine: l.engine,
        version: l.version,
        endpoint: l.endpoint,
        address,
        open_url,
        web_url: l.web_url,
        console_front: l.console_front,
        has_console: l.has_console,
        bind: l.bind,
        domain: l.domain,
        domains: l.domains,
        https: l.https,
        name_only: l.name_only,
        localhost: l.localhost,
        ports: l.ports,
        name_held: l.name_held,
        given_names: l.given_names,
        url,
        url_shown: l.url_shown,
        env_var: l.env_var,
        env: l.env,
        client: l.client,
        connect,
        declared: true,
        paused: l.paused,
        group: l.group,
        ..InstanceView::default()
    }
}

/// Why `i` never sleeps, in the wire's word, or that it wakes with the project's first use after a restart; empty when it
/// does sleep.
fn stays(e: &Engine, i: &Instance, around: &Around) -> String {
    if around.kept.as_ref().is_some_and(|k| k.waits(&i.name)) {
        return "first_use".into();
    }
    let stack = e.stack();
    let why = stack
        .service(&i.name)
        .and_then(|svc| doze_engine::process::stays(i, svc));
    why.map(|s| s.as_str().to_owned()).unwrap_or_default()
}

/// One instance, with what is `around` it read for this view.
pub(crate) fn view(e: &Engine, i: &Instance, l: Option<&Labels>, around: &Around) -> InstanceView {
    let shares = around.shares.as_ref();
    let lost = l.filter(|_| around.names_lost);
    let lost = lost.and_then(|l| {
        let shared: Vec<String> = around.uses.values().map(|s| s.host()).collect();
        doze_control::given::said(&l.given_names, &shared)
    });
    let task = e.is_task(&i.name).then(|| e.task_record(&i.name)).flatten();
    let (open_files, open_files_more) = open_files(e, &i.name);
    let mut v = InstanceView {
        task: task.map(|r| task_view(&r)),
        // The engine's phase alone: the intents (`disabled`, `paused`, `tainted`) travel beside it, and
        // `doze_display::look` is the one place they are combined into a word.
        state: i.state.as_str().into(),
        pid: i64::from(i.pid),
        conns: i64::from(i.conns),
        holders: e.holders(&i.name).iter().map(holder_view).collect(),
        started_at: stamp(i.started_at),
        idle_since: stamp(i.idle_since),
        idle_after: i.idle_after.map_or(GoDuration(0), go_duration),
        always_on: i.always_on,
        stays: stays(e, i, around),
        data_dir: e
            .stack()
            .cluster_dir(&i.name)
            .to_string_lossy()
            .into_owned(),
        open_files,
        open_files_more,
        last_error: i.last_error.clone(),
        used_by: shares.map(|s| s.used_by(&i.name)).unwrap_or_default(),
        once_used_by: shares.map(|s| s.once_used(&i.name)).unwrap_or_default(),
        data: shares.map(|s| s.data(&i.name)).unwrap_or_default(),
        waits_for: shares.map(|s| s.waits_for(&i.name)).unwrap_or_default(),
        held_by: around.held.of(&i.last_error),
        tainted: i.tainted,
        disabled: (i.off && !around.kept_off.has(&i.name)) || l.is_some_and(|l| l.paused),
        kept_asleep_by: around.kept_off.by(&i.name),
        kept_asleep_while: around.kept_off.left(&i.name).unwrap_or_default().to_owned(),
        keep_awake: i.keep_awake,
        restart_count: i64::from(i.restart_count),
        restart_max: i64::from(i.restart_max),
        next_restart: stamp(i.next_restart),
        healthy: i.healthy,
        checks: i
            .conditions
            .iter()
            .map(check_view)
            .chain(lost.map(names_off))
            .collect(),
        ..declared(&i.name, l, around.names.as_ref())
    };
    if let Some(doing) = e.doing(&i.name) {
        // Its program runs while `on_ready` does, and its start is not over: who connects waits still.
        if matches!(i.state, State::Active | State::Idle) {
            v.state = State::Booting.as_str().into();
        }
        v.doing = Some(PullingView {
            said: doing.said,
            since: stamp(Some(doing.since)),
        });
    }
    if let Some(why) = e.unreachable(&i.name) {
        v.nowhere(why.lines().next().unwrap_or_default());
    }
    v
}

/// The first few watched files that `name` has open for writing, which is why no change of them restarts it, and how many more.
fn open_files(e: &Engine, name: &str) -> (Vec<String>, u64) {
    let mut files = e.open_files(name);
    let more = files.len().saturating_sub(3);
    files.truncate(3);
    let said = files.iter().map(|f| f.to_string_lossy().into_owned());
    (said.collect(), more as u64)
}

/// The condition of a program whose names lead nowhere: `why`.
fn names_off(why: String) -> doze_control::CheckView {
    doze_control::CheckView {
        id: doze_control::given::NAMES_OFF.into(),
        name: why,
        status: "warn".into(),
        ..Default::default()
    }
}

/// A condition its process reported, as the wire carries it.
pub(crate) fn check_view(c: &doze_module_proto::msg::health::Condition) -> doze_control::CheckView {
    use doze_module_proto::msg::health::Fix;
    doze_control::CheckView {
        id: c.id.clone(),
        name: c.title.clone(),
        status: c.severity().as_str().into(),
        detail: c.detail.clone(),
        fix: match &c.fix {
            Some(Fix::Action(a)) => a.clone(),
            _ => String::new(),
        },
        restart: c.fix == Some(Fix::Restart),
        doc: c.doc.clone().unwrap_or_default(),
    }
}

fn stamp(t: Option<std::time::SystemTime>) -> Timestamp {
    t.map_or_else(Timestamp::zero, Timestamp::from_system_time)
}

pub(crate) fn go_duration(d: std::time::Duration) -> GoDuration {
    GoDuration(i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
}

fn holder_view(h: &Holder) -> HolderView {
    let (name, count) = match h {
        Holder::Dependant(n) => (n.clone(), 0),
        Holder::Pin => (String::new(), 0),
        Holder::Connections(c) => (String::new(), i64::from(*c)),
        Holder::Session(by) | Holder::Work(by) => (by.clone(), 0),
    };
    HolderView {
        kind: h.kind().into(),
        name,
        count,
    }
}

fn task_view(r: &TaskRecord) -> TaskView {
    TaskView {
        result: r.result.clone(),
        exit_code: i64::from(r.exit_code),
        took_ms: r.took_ms,
        ran_at: Timestamp::parse(&r.ran_at).unwrap_or_else(Timestamp::zero),
        why: r.why.clone(),
    }
}

#[cfg(all(test, unix))]
#[path = "view_names_off_tests.rs"]
mod names_off_tests;
