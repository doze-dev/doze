//! A stack for development and screenshots: doze-control's fixture daemon playing a Go fixture hub's script (or a
//! synthetic stack) on a real socket, under a throwaway doze home laid out the way the hub finds stacks. Nothing here
//! touches the real doze home.
#![allow(
    clippy::disallowed_methods,
    reason = "a fixture's files are of this machine, and are made before the window"
)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context as _;
use doze_control::fixture::{FixtureDaemon, Script, temp_socket};
use doze_control::{Client, InstanceView, Response};
use doze_desk::{Options, StackKey};

mod live;
mod seed;
mod shared;
#[cfg(all(test, feature = "capture"))]
pub(crate) use shared::LONG;
mod time;

use time::epoch;

/// The Go fixture hubs' scripts (`crates/doze-control/testdata/go/scripts`), or `$DOZE_FIXTURES`.
fn scripts() -> PathBuf {
    std::env::var_os("DOZE_FIXTURES").map_or_else(
        || {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../crates/doze-control/testdata/go/scripts")
        },
        PathBuf::from,
    )
}

/// The app's own fixture folders (`fixtures/`): the stopped stack every fixture home carries.
fn own() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

/// A fixture daemon and the home that points at it. Dropped, the daemon stops and the home is removed.
pub(crate) struct Fixture {
    /// The running stack; `None` for `none`, a machine with no stacks.
    pub(crate) key: Option<StackKey>,
    root: PathBuf,
    home: PathBuf,
    daemon: Option<FixtureDaemon>,
    /// The other stacks' daemons, and doze's own for the containers they share (`shared`).
    beside: Vec<(StackKey, FixtureDaemon)>,
    /// The record of the shared containers, for a home where nobody runs them.
    keeper: Option<Arc<dyn doze_desk::Keeper>>,
    /// The hub's time (a test moves it on with [`Fixture::skew`], and holds it with [`Fixture::hold`]).
    time: time::Time,
    /// Its daemon answers nobody but who follows it already (`NAME-hangs`).
    hangs: bool,
    /// The meters frame the daemon goes on sending (none from a `-stale` daemon), for a test to send one now.
    #[cfg_attr(not(all(test, feature = "capture")), allow(dead_code))]
    beat: Option<doze_control::Frame>,
    /// The script's last frame of instances, which a live daemon sends again every few seconds with nothing changed
    /// (`Fixture::live`).
    #[cfg_attr(not(all(test, feature = "capture")), allow(dead_code))]
    pulse: Option<doze_control::Frame>,
    /// How many lines the hub's ring holds once a stream has played the script's log lines (a ring drops repeats).
    #[cfg(all(test, feature = "capture"))]
    lines: usize,
}

impl Fixture {
    /// Starts `name`'s script, or a synthetic stack of `synth` instances. Beside it, as the Go fixture homes do, a
    /// stopped stack (`acme`, up three days ago with api, web and db). `none` is a machine with no stacks at all.
    pub(crate) fn start(name: &str, synth: Option<usize>) -> anyhow::Result<Fixture> {
        // One process may run several (the tests do): each its own folder.
        static RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let run = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "doze-app-fixture-{}-{run}-{name}",
            std::process::id()
        ));
        Fixture::start_in(name, synth, root, false)
    }

    /// [`Fixture::start`] under `root`; with `real`, the daemon listens on the stack's own control socket, so an app
    /// in another process reading `root/home` as its doze home finds it as it finds a real daemon.
    pub(crate) fn start_in(
        name: &str,
        synth: Option<usize>,
        root: PathBuf,
        real: bool,
    ) -> anyhow::Result<Fixture> {
        let (home, work) = (root.join("home"), root.join("work"));
        std::fs::create_dir_all(&home).context("fixture home")?;
        let away = shared::away(name);
        if away {
            seed::seed_stopped(&home, &work)?;
            seed_doze(&home)?;
            shared::seed_blog(&home, &work)?;
        }
        if (name == "none" || away) && synth.is_none() {
            return Ok(Fixture {
                key: None,
                root,
                keeper: shared::keeper(name, &work)?,
                home,
                daemon: None,
                beside: Vec::new(),
                time: time::Time::default(),
                hangs: false,
                beat: None,
                pulse: None,
                #[cfg(all(test, feature = "capture"))]
                lines: 0,
            });
        }
        let mut script = script_for(name, synth, &work)?;
        // The daemon says it runs the app's own doze, or (`NAME-older`) one left running by an older release.
        let older = name.ends_with("-older").then(|| doze_control::Build {
            version: "v0.1.0".into(),
            protocol: 1,
            commit: String::new(),
        });
        script.build = Some(older.unwrap_or_else(doze_cli::ctx::build));
        seed::seed_stopped(&home, &work)?;
        seed_doze(&home)?;
        let key = StackKey::new(home.join("projects").join(format!("{name}-fixture")));
        std::fs::create_dir_all(key.run_dir()).context("fixture home")?;
        let sock = if real {
            let _ = std::fs::remove_file(key.socket());
            key.socket()
        } else {
            std::fs::write(key.socket(), "").context("fixture socket marker")?;
            temp_socket("app")
        };
        #[cfg(all(test, feature = "capture"))]
        let lines = live::script_lines(&script);
        let meters = live::last_meters(&script);
        let pulse = live::last_instances(&script);
        let daemon = FixtureDaemon::start(&sock, script).context("fixture daemon")?;
        let hangs = name.ends_with("-hangs");
        let beat = if hangs || name.ends_with("-stale") {
            None
        } else {
            live::tick(daemon.pusher(), meters.clone());
            meters
        };
        let beside = shared::start(name, (&home, &work))?;
        Ok(Fixture {
            key: Some(key),
            root,
            home,
            keeper: None,
            daemon: Some(daemon),
            beside,
            time: time::Time::default(),
            hangs,
            beat,
            pulse,
            #[cfg(all(test, feature = "capture"))]
            lines,
        })
    }
}

/// What `name` plays: a synthetic stack of `synth` instances, a `medium-N` stack, or a script from the Go fixture hubs'
/// captures (or the app's own), seeded with its config under `work`.
fn script_for(name: &str, synth: Option<usize>, work: &Path) -> anyhow::Result<Script> {
    // `medium-150`, or `medium-150x500` for 500 calls rather than two an app.
    let medium = name.strip_prefix("medium-").and_then(|n| {
        let (n, calls) = n.split_once('x').unwrap_or((n, ""));
        let n = n.parse::<usize>().ok()?;
        Some((n, calls.parse::<usize>().unwrap_or(n * 2)))
    });
    Ok(match (synth, medium) {
        (Some(n), _) => synthetic(n),
        (None, Some((n, calls))) => medium_stack(n, calls),
        (None, None) if shared::is(name) => {
            let mut s = shared::script("market", work)?;
            seed::seed_config("market", work, &mut s)?;
            s
        }
        (None, None) => {
            let file = script_name(name);
            // The Go hubs' captures, then the app's own (`fixtures/scripts`: `consoles`, built by consoles.ts).
            let path = [scripts(), own().join("scripts")]
                .into_iter()
                .map(|d| d.join(format!("{file}.ndjson")))
                .find(|p| p.exists())
                .unwrap_or_else(|| scripts().join(format!("{file}.ndjson")));
            let mut s = Script::load(&path).with_context(|| format!("fixture {name}"))?;
            // A verb takes a moment, as a real one does, so a page shows it in flight.
            s.verb_delay = std::time::Duration::from_millis(700);
            // Keep streams open, as a daemon does: the page stays live.
            s.hold = true;
            if name.ends_with("-asleep") {
                all_asleep(&mut s);
            }
            seed::seed_config(name, work, &mut s)?;
            s
        }
    })
}

impl Fixture {
    /// A hub's options on the fixture home, dialling the fixture daemon for its stack.
    pub(crate) fn options(&self) -> Options {
        let sock = self
            .daemon
            .as_ref()
            .map(|d| d.path().to_path_buf())
            .unwrap_or_default();
        let mut o = Options::new(self.home.clone());
        o.clock = self.time.clock();
        // As the app does; a test looks and has the answer.
        if !cfg!(test) {
            o.folders = folders();
        }
        o.keeper.clone_from(&self.keeper);
        let beside: std::collections::HashMap<StackKey, PathBuf> = self
            .beside
            .iter()
            .map(|(k, d)| (k.clone(), d.path().to_path_buf()))
            .collect();
        let hangs = self.hangs;
        if hangs {
            o.ask_after = std::time::Duration::from_millis(500);
        }
        let asked = std::sync::atomic::AtomicBool::new(false);
        o.dial = Arc::new(move |key, marker| {
            // Who follows it has its connection; whoever asks after that is not answered.
            if hangs && asked.swap(true, std::sync::atomic::Ordering::Relaxed) {
                return Client::socket(marker).named("app");
            }
            let at = beside.get(key).unwrap_or(&sock);
            Client::socket(at.clone()).named("app")
        });
        o
    }
}

impl Fixture {
    /// Has the daemon send a frame to every stream that asked for its topic.
    pub(crate) fn push(&self, f: &doze_control::Frame) {
        if let Some(d) = &self.daemon {
            d.push(f);
        }
    }

    /// How many of the daemon's streams a push of `f` would reach now (none while the stream that asked for it is
    /// still being opened or played its script: a push then is lost).
    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn takes(&self, f: &doze_control::Frame) -> usize {
        self.daemon.as_ref().map_or(0, |d| d.takes(f))
    }

    /// How many lines the hub's ring holds once a logs stream has played the whole script.
    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn lines(&self) -> usize {
        self.lines
    }

    /// Moves the hub's clock on by `ms` (a test's time, which the wall clock does not follow).
    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn skew(&self, ms: u64) {
        self.time.skew(ms);
    }

    /// Stops the hub's clock at `at` (a moment it has passed): from here it moves only as the test moves it
    /// ([`Fixture::skew`]), not with the wall clock, which a test's time does not follow and a loaded machine stretches.
    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn hold(&self, at: std::time::SystemTime) {
        self.time.hold(at);
    }

    /// Has the daemon send its meters now, as it does every second of the wall clock (which a test's time outruns);
    /// whether it sends any (a `-stale` daemon does not).
    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn beat(&self) -> bool {
        match (&self.beat, &self.daemon) {
            (Some(f), Some(d)) => {
                d.push(f);
                true
            }
            _ => false,
        }
    }

    /// Whether every stream the hub opened has played its script to the end (and is held open, or ended).
    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn played(&self) -> bool {
        self.daemon
            .as_ref()
            .is_some_and(|d| d.streams() > 0 && d.held() == d.streams())
    }

    /// What the daemon was asked, in order.
    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn requests(&self) -> Vec<doze_control::Request> {
        self.daemon
            .as_ref()
            .map(FixtureDaemon::requests)
            .unwrap_or_default()
    }
}

impl Fixture {
    /// What doze's own daemon for the shared containers was asked, in order.
    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn asked_of_shared(&self) -> Vec<doze_control::Request> {
        let at = doze_projects::shared::key(&self.home);
        self.beside
            .iter()
            .find(|(k, _)| *k == at)
            .map(|(_, d)| d.requests())
            .unwrap_or_default()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(d) = self.daemon.take() {
            d.stop();
        }
        for (_, d) in self.beside.drain(..) {
            d.stop();
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// acme: its folder in `work` with its doze.hcl (and what `doze --json status` says of it), and in `home` the project
/// record that says it was up three days ago with api, web and db (Go devserve's `seedStopped`).
/// How a shot reads the projects' folders: as the app does, with the folder `DOZE_SHOT_DEAD` names on a disk that never
/// answers.
fn folders() -> doze_desk::Reader {
    let Some(dead) = std::env::var_os("DOZE_SHOT_DEAD") else {
        return doze_desk::Reader::threads();
    };
    let read = move |dir: &std::path::Path, was: Option<&doze_desk::OnDisk>| {
        while dir.ends_with(&dead) {
            std::thread::park();
        }
        doze_desk::OnDisk::read(dir, was)
    };
    doze_desk::Reader::with(read).silent_after(std::time::Duration::from_millis(300))
}

/// The script a name plays: `NAME-stale` (a daemon gone quiet, Go's `stale`), `NAME-hangs` (one that answers nobody
/// new), `NAME-asleep` (app-04) and `NAME-older` (a daemon an older doze left running) play NAME's.
fn script_name(name: &str) -> &str {
    name.strip_suffix("-stale")
        .or_else(|| name.strip_suffix("-hangs"))
        .or_else(|| name.strip_suffix("-asleep"))
        .or_else(|| name.strip_suffix("-older"))
        .unwrap_or(name)
}

/// The script with every service asleep and nothing more to play: a stack that is up and wakes on use.
fn all_asleep(s: &mut Script) {
    for i in s.status.instances.iter_mut().filter(|i| i.kind != "task") {
        i.state = "reaped".to_owned();
        (i.pid, i.conns, i.ram, i.cpu) = (0, 0, 0, 0.0);
        i.holders.clear();
    }
    s.steps.clear();
}

/// A stand-in `doze` in the fixture home (`<home>/bin/doze`), which the app's stack actions run as the real CLI: a
/// subprocess, its envelope on stdout, its progress on stderr. As Go's fixture server does, a stack action takes a
/// moment and then fails to start ("this is a fixture"), and a restart is refused before `down` (two blocks on one
/// port), unless `DOZE_FIXTURE_UP=ok`; down works; `init` writes a small doze.hcl.
fn seed_doze(home: &Path) -> anyhow::Result<()> {
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).context("fixture bin")?;
    doze_os::fs::write_script(&bin.join("doze"), FAKE_DOZE).context("fixture doze")
}

const FAKE_DOZE: &str = r#"#!/bin/sh
name=$(basename "$PWD")
case "$1" in
  init) printf 'stack = "%s"\n\napp "web" {\n  run = "npm run dev"\n}\n' "$name" > doze.hcl; echo "wrote doze.hcl"; exit 0;;
esac
case "$*" in
  *lint*) [ "$DOZE_FIXTURE_UP" = ok ] && { echo '{"schema":"doze/v1","command":"doze lint","ok":true}'; exit 0; }
    echo '{"schema":"doze/v1","command":"doze lint","ok":false,"error":{"code":"config_invalid","message":"port conflict: \"api\" and \"admin\" both use 127.0.0.1:8080 — give \"admin\" port = 8081, which no other block has, or take `names = false` out of the defaults block, so that each has a name and an address of its own","exit":5}}'; exit 5;;
esac
sleep 2
case "$*" in
  *down*) echo '{"schema":"doze/v1","command":"doze down","ok":true}'; exit 0;;
esac
case "$name $*" in
  blog*up\ seed*--take-data*) echo '{"schema":"doze/v1","command":"doze up","ok":true}'; exit 0;;
  blog*up\ seeds*) echo '{"schema":"doze/v1","command":"doze up","ok":false,"error":{"code":"needs_confirmation","message":"this project was in /code/blog-old before","exit":9,"old_folder":{"folder":"/code/blog-old","stack":"blog","state":"/home/projects/blog-old","blocks":["store"],"sure":false,"led_to":"blog-next","others":["this project may have been in /code/blog-2023 before, and what db kept there is there still (in /home/projects/blog-2023)"]}}}'; exit 9;;
  blog*up\ seed*) echo '{"schema":"doze/v1","command":"doze up","ok":false,"error":{"code":"needs_confirmation","message":"this project was in /code/blog-old before","exit":9,"old_folder":{"folder":"/code/blog-old","stack":"blog","state":"/home/projects/blog-old","blocks":["store"],"sure":true}}}'; exit 9;;
  blog*--all*--data-agreed-as*"db moves"*) echo '{"schema":"doze/v1","command":"doze up","ok":true}'; exit 0;;
  blog*--all*) echo '{"schema":"doze/v1","command":"doze up","ok":false,"error":{"code":"needs_confirmation","message":"db would leave data behind, and doze will not guess","exit":9,"data_asks":["db moves to the shared container postgres-18"]}}'; exit 9;;
esac
case "$name $*" in
  blog*--change-shared*rac*) printf '%s\n' '{"schema":"doze/v1","command":"doze up","ok":true,"warnings":["container \"store\" starts without what is in volume \"data\", which stays and is not used; to have it back, write volume \"data\" { path = \"/var/lib/mysql\" }"]}'; exit 0;;
  blog*) [ "$DOZE_FIXTURE_UP" = taken ] || { more=; case "$*" in *--change-shared*) more=',{"name":"rac","dir":"/code/rac"}';; esac
    printf '%s\n' '{"schema":"doze/v1","command":"doze up","ok":false,"error":{"code":"differs","message":"shop uses the shared container \"analytics\" with other settings: POSTGRES_PASSWORD and volume \"data\" differ","exit":1,"differs":[{"instance":"db","name":"analytics","projects":[{"name":"shop","dir":"/code/shop"}'"$more"'],"settings":["POSTGRES_PASSWORD","volume \"data\""],"unseen":[{"volume":"shared.analytics.data","name":"data","path":"/var/lib/postgresql"}]}]}}'; exit 1; };;
  *--change-shared*) echo '{"schema":"doze/v1","command":"doze up","ok":true}'; exit 0;;
esac
if [ "$DOZE_FIXTURE_UP" = taken ]; then printf '%s\n' '{"schema":"doze/v1","command":"doze up","ok":false,"error":{"code":"needs_confirmation","message":"blog-store is not taken: it is used by a project with the same stack name","exit":9,"notes":["blog'"'"'s folder /code/blog-old has no doze.hcl now; perhaps it is on another git branch","the container blog-store and its data are its own, and would be this project'"'"'s from now on","nothing was stopped or started"],"fix":"a `stack` name of its own in this doze.hcl, which starts beside the other, empty; or doze up at a terminal without -y, which asks"}}'; exit 9; fi
if [ "$DOZE_FIXTURE_UP" = ok ]; then echo '{"schema":"doze/v1","command":"doze up","ok":true}'; exit 0; fi
echo "loading doze.hcl" >&2
echo "starting ${name}…" >&2
echo "{\"schema\":\"doze/v1\",\"command\":\"doze up\",\"ok\":false,\"error\":{\"code\":\"failed\",\"message\":\"this is a fixture; $name cannot really start here\",\"exit\":1}}"
exit 1
"#;

/// `medium-N` (or `medium-NxCALLS`): a medium stack of about `n` instances shaped like a real one (doze-map's `synth::medium`: a few teams'
/// services named for the team, a gateway, postgres, redis and kafka, apps nothing calls, a failed migration), with
/// a few in trouble.
fn medium_stack(n: usize, calls: usize) -> Script {
    let ins = doze_map::synth::medium(n, calls, 1);
    let bad = doze_map::synth::medium_trouble(&ins);
    script(&ins, &format!("medium-{n}"), &|i, v| {
        bad.contains(&v.name) || (i % 41 == 40 && v.kind == doze_map::Kind::App)
    })
}

/// A synthetic stack of about `n` instances (doze-map's generator: teams calling down tiers, shared services, tasks),
/// in a spread of states.
fn synthetic(n: usize) -> Script {
    let ins = doze_map::synth::stack(n, n * 5 / 2, 7);
    script(&ins, &format!("synthetic-{n}"), &|i, _| i % 97 == 0)
}

/// A stack's script from instances, in a spread of states; `crashing` says which crash.
fn script(
    ins: &[doze_map::Instance],
    name: &str,
    crashing: &dyn Fn(usize, &doze_map::Instance) -> bool,
) -> Script {
    let states = ["active", "active", "idle", "reaped", "booting"];
    let instances = ins
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let kind = match v.kind {
                doze_map::Kind::App => "app",
                doze_map::Kind::Task => "task",
                doze_map::Kind::Service => "service",
                _ => "module",
            };
            let state = if crashing(i, v) {
                "crashing"
            } else if v.busy {
                // A setup task drawn as a card: running.
                "booting"
            } else {
                states.get(i % states.len()).copied().unwrap_or("reaped")
            };
            let awake = matches!(state, "active" | "idle");
            InstanceView {
                name: v.name.clone(),
                kind: kind.into(),
                needs: v.needs.clone(),
                run: v.run.clone(),
                engine: v.engine.clone(),
                state: state.into(),
                ram: if awake {
                    i64::try_from((6 + (i * 37) % 58) << 20).unwrap_or(0)
                } else {
                    0
                },
                cpu: if awake { 0.01 } else { 0.0 },
                ..InstanceView::default()
            }
        })
        .collect();
    Script {
        status: Response {
            ok: true,
            stack: name.to_string(),
            dir: "~/code/synthetic".into(),
            instances,
            ..Response::default()
        },
        hold: true,
        ..Script::default()
    }
}

/// `$DOZE_APP_FIXTURE_CRASH=NAME@SECONDS[+SECONDS]`: the fixture's NAME crashes that long after launch, as a daemon
/// would say it, and is up again the second time after launch when one is given; so a run shows what the app does
/// about a crash it did not start with (the menu bar's alert, a notification, its withdrawal).
pub(crate) fn crash_later(source: std::rc::Rc<crate::source::Source>, cx: &mut gpui::App) {
    let Some((name, crash, up)) = std::env::var("DOZE_APP_FIXTURE_CRASH").ok().and_then(|v| {
        let (n, s) = v.split_once('@')?;
        let (c, u) = s.split_once('+').map_or((s, None), |(c, u)| (c, Some(u)));
        Some((
            n.to_owned(),
            c.parse::<u64>().ok()?,
            u.and_then(|u| u.parse::<u64>().ok()),
        ))
    }) else {
        return;
    };
    let push = |source: &crate::source::Source, v: doze_control::InstanceView| {
        source.push(&doze_control::Frame {
            topic: "instances".into(),
            instances: vec![v],
            ..doze_control::Frame::default()
        });
    };
    cx.spawn(async move |cx: &mut gpui::AsyncApp| {
        let wait = |s: u64| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(s))
        };
        wait(crash).await;
        let well = source
            .first
            .as_ref()
            .and_then(|k| source.hub.stack(k))
            .and_then(|st| st.instance(&name).cloned());
        let Some(well) = well else { return };
        let mut crashed = well.clone();
        crashed.state = "crashing".into();
        crashed.last_error = "panic: STRIPE_KEY is required".into();
        (crashed.restart_count, crashed.restart_max) = (1, 5);
        push(&source, crashed);
        if let Some(up) = up {
            wait(up.saturating_sub(crash)).await;
            push(&source, well);
        }
    })
    .detach();
}

/// `doze-app fixture-serve NAME ROOT`: the fixture's daemon on its stack's own socket under `ROOT/home`, until killed;
/// an app run with `DOZE_HOME=ROOT/home` finds it as it finds a real daemon, so the app can be weighed without the
/// fixture in its own process.
pub(crate) fn serve(name: &str, root: PathBuf) -> std::process::ExitCode {
    match Fixture::start_in(name, None, root, true) {
        Ok(f) => {
            println!("fixture {name} serving under {}", f.home.display());
            loop {
                std::thread::sleep(std::time::Duration::from_secs(3600));
            }
        }
        Err(e) => {
            eprintln!("doze-app fixture-serve: {e:#}");
            std::process::ExitCode::FAILURE
        }
    }
}
