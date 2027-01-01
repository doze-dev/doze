//! A stack's `container` blocks, driven through the containers engine (docs/containers.md).
//!
//! The engine owns the VM and its sleep; this daemon is one of its clients. At `doze up` each container is made
//! ready (its image pulled, its volumes and the container created, nothing started: [`engine::ensure`]). A wake
//! is a plan of one process, `doze __container` ([`run`]): it starts the container, carries its output into the
//! stack's log, and puts it to sleep in the engine when the stack stops the process, so it reads `asleep` there too
//! (`settle.rs` says when it is stopped instead). To the engine it is a process like
//! any other, so the reaper, the journal and "why awake" apply unchanged. When it is ready is the engine's to say (`ready.rs`). The engine is told the
//! container never sleeps on its own: this daemon decides, so two owners never fight. What the engine still does on
//! its own (a connection to the published port wakes a sleeper, another client starts it) the daemon follows and
//! takes up (`truth.rs`), and every sleep and off is checked in the engine afterwards.

#[cfg(unix)]
mod awaited;
#[cfg(unix)]
mod create;
#[cfg(all(test, unix))]
mod data_tests;
mod ends;
#[cfg(all(test, unix))]
mod ends_tests;
#[cfg(unix)]
pub mod engine;
#[cfg(not(unix))]
#[path = "engine_off.rs"]
pub mod engine;
#[cfg(unix)]
mod first_moments;
#[cfg(unix)]
mod first_port;
#[cfg_attr(not(unix), allow(dead_code))]
mod first_run;
#[cfg(unix)]
mod fresh_look;
#[cfg(unix)]
mod judged_again;
#[cfg(unix)]
mod no_port;
#[cfg(unix)]
mod port_meant;
pub use first_run::LEFT_AT_WORK;
pub(crate) use first_run::{LEFT_GOES_ON, LEFT_WAITS};
#[cfg(unix)]
pub(crate) use judged_again::JudgedAgain;
#[cfg(not(unix))]
pub(crate) use look_into::JudgedAgain;
pub mod first_start;
#[cfg(unix)]
mod follow;
#[cfg(all(test, unix))]
mod follow_tests;
pub mod for_modules;
#[cfg(unix)]
mod image;
#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) mod kept;
#[cfg(all(test, unix))]
mod kept_tests;
#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) mod last;
#[cfg(all(test, unix))]
mod late_main_port_tests;
pub mod latest;
pub mod let_go;
mod list;
#[cfg(unix)]
mod look_again;
#[cfg(unix)]
mod look_into;
#[cfg(not(unix))]
#[path = "look_into_off.rs"]
mod look_into;
#[cfg_attr(not(unix), allow(dead_code))]
mod made_for;
#[cfg(unix)]
mod main_port;
#[cfg_attr(not(unix), allow(dead_code))]
mod mounted;
mod namesake;
pub(crate) use namesake::Made;
#[cfg(all(test, unix))]
mod namesake_start_tests;
#[cfg(all(test, unix))]
mod off_while_stopping_tests;
#[cfg(unix)]
mod output;
#[cfg(all(test, unix))]
mod output_tests;
#[cfg(all(test, unix))]
mod platform_tests;
#[cfg(all(test, unix))]
mod ports_tests;
#[cfg(unix)]
mod pull;
pub(crate) mod pulling;
#[cfg(all(test, unix))]
mod pulling_tests;
#[cfg(unix)]
mod ready;
#[cfg(all(test, unix))]
mod ready_by_hand;
mod request;
pub mod series;
// The rule and its tests are for every platform; where the engine's client does not build, only the tests call it.
#[cfg(unix)]
mod copied;
#[cfg(not(unix))]
#[path = "copied_off.rs"]
mod copied;
#[cfg(all(test, unix))]
mod copied_tests;
#[cfg(unix)]
mod ready_words;
#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) mod reset;
#[cfg(all(test, unix))]
mod reset_after_start_tests;
#[cfg(all(test, unix))]
mod reset_agreed_tests;
#[cfg(all(test, unix))]
mod reset_by_hand;
#[cfg(all(test, unix))]
mod reset_late_tests;
#[cfg(unix)]
mod reset_run;
#[cfg(not(unix))]
#[path = "reset_run_off.rs"]
mod reset_run;
#[cfg(all(test, unix))]
mod reset_steps_tests;
#[cfg(all(test, unix))]
mod reset_stopped_tests;
#[cfg(all(test, unix))]
pub(crate) mod reset_tests;
#[cfg(all(test, unix))]
mod reset_travel_tests;
#[cfg(unix)]
mod rest;
#[cfg(all(test, unix))]
mod rest_tests;
#[cfg(unix)]
pub mod run;
#[cfg(not(unix))]
#[path = "run_off.rs"]
pub mod run;
mod settle;
#[cfg(all(test, unix))]
mod settle_tests;
#[cfg(all(test, unix))]
mod tests;
pub mod truth;
#[cfg(unix)]
mod truth_run;
#[cfg(all(test, unix))]
mod truth_run_tests;
#[cfg_attr(not(unix), allow(dead_code))]
pub mod unfinished;
#[cfg_attr(not(unix), allow(dead_code))]
mod unopened;
#[cfg(unix)]
mod unopened_run;
#[cfg(unix)]
mod unseen;
#[cfg(all(test, unix))]
mod unseen_tests;
pub mod usage;

use crate::reset_note::Place;
use doze_config::model::{Container, Transport};
use doze_config::{Config, Instance};
use doze_engine::stack::{BoxFuture, Endpoint, PlanCtx, Planned, Planner};
use doze_module_proto::msg::run::{Plan, Process, Ready, StopHow};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

pub use first_start::{FirstStart, VOLUME_LABEL, new_id};
pub use list::Containers;
pub use namesake::Holder;
pub(crate) use request::volume_of;
pub use request::{BLOCK_LABEL, SPEC_LABEL, STACK_LABEL, TRUST_LABEL, Want, name_of};
pub(crate) use reset::AT_WORK;
pub use settle::{StillUp, cut_short, keep_off_stopped, stop_all_left, stop_soon};
pub use truth::{Asked, Seen};
#[cfg(unix)]
pub use truth_run::{after_verb, align, follow as follow_engine};

/// Where the containers engine's client does not build: nothing to follow.
#[cfg(not(unix))]
pub fn follow_engine(
    _engine: &doze_engine::Engine,
    _all: &Containers,
) -> tokio::task::JoinHandle<()> {
    doze_os::task::spawn(async {})
}

/// Where the containers engine's client does not build: nothing to align.
#[cfg(not(unix))]
pub async fn align(
    _engine: &doze_engine::Engine,
    _all: &[Arc<ContainerPlanner>],
    _block: &str,
    _fresh: bool,
) {
}

/// Where the containers engine's client does not build: no container runs, so a verb leaves none awake.
#[cfg(not(unix))]
pub async fn after_verb(
    _engine: &doze_engine::Engine,
    _all: &[Arc<ContainerPlanner>],
    _block: &str,
    _asked: Asked,
) -> Result<(), String> {
    Ok(())
}

/// The word the daemon runs a container's process with: `<this program> __container …`.
pub const ARG: &str = run::ARG;

/// How long `doze __container` is waited for once it is asked to stop. How long the container itself gets is its own
/// (its image's, or ten seconds), kept by the engine, which kills it when that is over: this is only the end of the
/// wait for an engine that does not answer, and so the most a plan may ask for (`doze_engine::exec::MAX_STOP_GRACE`).
const STOP_WAIT_MS: u32 = 120_000;

/// How long the engine may say nothing to one request of a reset. It answers each when it is done, so this is more than
/// a container's stop, or the removal of a large volume in a VM that had to wake, takes; one that never answers must not
/// hold the name, and every later reset of it, for good.
const SAYS_WITHIN: std::time::Duration = std::time::Duration::from_secs(60);

/// Where the engine that has the containers of the doze home `home` answers: the rule every program of doze's goes by.
pub(crate) fn engine_socket(home: &std::path::Path) -> PathBuf {
    let test = doze_os::guard::kept_from_the_machine();
    doze_containers_client::place::Place::here(home, test).socket()
}

/// How long the engine may take to say which volumes a container has, before a person is asked about them.
const SAYS_UNSEEN_WITHIN: std::time::Duration = std::time::Duration::from_secs(3);

/// What this daemon knows of the volumes a block names, by name.
#[derive(Debug, Default)]
#[cfg_attr(not(unix), allow(dead_code))]
pub struct Volumes {
    /// Those it made: empty until the container runs (`reset::never_ran`).
    made: BTreeSet<String>,
    /// Those that were deleted while the container was made, and are there again without a word on whose they are
    /// (`create.rs`).
    nobodys: BTreeSet<String>,
}

#[cfg(unix)]
impl Volumes {
    fn nobodys(&mut self, name: &str) {
        self.made.remove(name);
        self.nobodys.insert(name.to_owned());
    }
}

/// Plans a `container` block: makes it ready if `up` has not yet, then one `doze __container` process.
#[derive(Debug, Clone)]
pub struct ContainerPlanner {
    want: Want,
    /// The engine's control socket.
    socket: PathBuf,
    /// doze's home, where the engine's install record says whether it was uninstalled on purpose.
    home: PathBuf,
    /// The folder of the doze.hcl that declares it.
    #[cfg_attr(not(unix), allow(dead_code))]
    dir: PathBuf,
    /// Where a reset of it that is not finished is written down.
    place: Place,
    /// This program, which runs the container's process.
    program: PathBuf,
    /// The image that is on its way for it.
    image: Arc<pulling::OnItsWay>,
    /// It says no platform, and there is no image for this machine (`image.rs`).
    any_image: Arc<engine::AnyDoes>,
    /// Held while its image is pulled and its container made; a wait for it takes no thread (`pulling.rs`).
    making: Arc<tokio::sync::Mutex<pulling::Failed>>,
    /// Held while its container is made, or its data deleted: only a thread that may block waits for it.
    work: Arc<Mutex<()>>,
    /// Held while the daemon ends the container by itself (`ends.rs`).
    ends: Arc<tokio::sync::Mutex<()>>,
    /// Its settings changed, or it was deleted: the container is another's to make, or nobody's.
    replaced: Arc<std::sync::atomic::AtomicBool>,
    /// What [`engine::ensure`] found or made, once it has. Held for a moment at a time.
    ready: Arc<Mutex<Option<engine::Prepared>>>,
    volumes: Arc<Mutex<Volumes>>,
    /// What its volumes were first filled with.
    first: first_start::FirstStart,
    /// What the engine has the container doing, as the daemon last heard it while following the engine (unknown when
    /// it is not): the one awake or asleep the stack says of it (`truth::shown`), and what is said of a late one.
    seen: Arc<watch::Sender<truth::Heard>>,
    /// Moves each time a use of it in the engine may have ended (`rest.rs`).
    #[cfg_attr(not(unix), allow(dead_code))]
    uses_ended: Arc<watch::Sender<u64>>,
    /// What a person agreed to lose in a reset that is not done yet, by name (`reset_run.rs`).
    agreed: Arc<Mutex<Vec<String>>>,
    /// Whether its ports beside the main one had their time to listen (`unopened.rs`).
    unopened: Arc<unopened::Time>,
    /// Somebody copies its data, or replaces it (`crate::hold`): nothing makes it, or its volumes, meanwhile.
    held: Arc<std::sync::atomic::AtomicBool>,
    /// Held while its volumes are looked into (`look_into.rs`).
    #[cfg_attr(not(unix), allow(dead_code))]
    looks: Arc<Mutex<()>>,
    /// What is seen of its first start (`first_run.rs`).
    began: Arc<first_run::Began>,
    #[cfg_attr(not(unix), allow(dead_code))]
    eyes: look_into::Eyes,
    /// How long the engine may say nothing to a reset ([`SAYS_WITHIN`]).
    #[cfg_attr(not(unix), allow(dead_code))]
    says_within: std::time::Duration,
}

impl ContainerPlanner {
    /// The planner of container `i` of `cfg`; `None` for an instance that is no container.
    pub fn new(cfg: &Config, i: &Instance, program: PathBuf) -> Option<Self> {
        let c: &Container = i.container()?;
        Some(Self {
            want: Want::new(cfg, i, c),
            socket: engine_socket(std::path::Path::new(&cfg.home)),
            home: PathBuf::from(&cfg.home),
            dir: PathBuf::from(&cfg.dir),
            place: Place::declared(cfg),
            program,
            image: Arc::default(),
            any_image: Arc::default(),
            making: Arc::default(),
            work: Arc::default(),
            ends: Arc::default(),
            replaced: Arc::default(),
            ready: Arc::default(),
            volumes: Arc::default(),
            first: first_start::FirstStart::of(cfg, &i.name),
            seen: Arc::new(watch::Sender::default()),
            uses_ended: Arc::new(watch::Sender::default()),
            agreed: Arc::default(),
            unopened: Arc::default(),
            held: Arc::default(),
            looks: Arc::default(),
            began: Arc::default(),
            eyes: look_into::Eyes::default(),
            says_within: SAYS_WITHIN,
        })
    }

    /// Its container's id, once it is made ready.
    pub(crate) fn id(&self) -> Option<String> {
        crate::lock(&self.ready).as_ref().map(|p| p.id.clone())
    }

    /// What it asks the engine for.
    pub fn want(&self) -> &Want {
        &self.want
    }

    /// Where the engine that has its container answers.
    pub(crate) fn socket(&self) -> &std::path::Path {
        &self.socket
    }

    /// What the engine has its container doing, as the daemon follows it.
    pub fn seen(&self) -> truth::Seen {
        self.seen.borrow().seen
    }

    /// What the engine says of its container, as the daemon follows it.
    pub fn said(&self) -> truth::Heard {
        self.seen.borrow().clone()
    }

    /// Its ports beside the main one that nothing listens on, though it is up and they had their time.
    pub(crate) fn unopened(&self) -> Vec<&request::Beside> {
        if !self.unopened.is_over() {
            return Vec::new();
        }
        let shut = self.said().shut;
        let beside = self.want.beside.iter();
        beside
            .filter(|b| b.protocol.tcp() && shut.contains(&b.inside))
            .collect()
    }

    /// Hears what the engine says; `true` when it moved. (Only the follower hears it, and it runs where the engine's
    /// client builds.)
    #[cfg(unix)]
    pub(crate) fn heard(&self, now: impl Into<truth::Heard>) -> bool {
        let now = now.into();
        let moved = self.seen.send_if_modified(|held| {
            let now = now.after(held);
            let moved = *held != now;
            *held = now;
            moved
        });
        if self.seen() != truth::Seen::Awake {
            self.unopened.is_down();
        }
        moved
    }

    /// Makes the container ready (blocking). Once it is, later calls only ask whether it is still there: one that a person
    /// deleted is made again. Its image is there by now (`make_ready`), and is pulled here only when it was deleted
    /// in between.
    pub fn prepare(&self) -> Result<engine::Prepared, String> {
        // First, so that no thread waits for a reset under way: there are few, and one can take long.
        if let Some(why) = self.half_reset() {
            return Err(why);
        }
        let _held = crate::lock(&self.work);
        if self.is_replaced() {
            return Err("its settings changed meanwhile".into());
        }
        mounted::there(&self.want)?;
        if let Some(p) = self.made()? {
            return Ok(p);
        }
        // Again: a reset may have had the work until now, and not finished.
        if let Some(why) = self.uninstalled().or_else(|| self.half_reset()) {
            return Err(why);
        }
        // Its container is made again when its block changed, and the one that is there says how its first start ended.
        if let Some(it) = self.unfinished() {
            return Err(it.refusal());
        }
        let _first = self.take()?;
        let p = engine::ensure(
            &self.socket,
            &self.want,
            &self.first,
            &self.volumes,
            &self.any_image,
        )?;
        *crate::lock(&self.ready) = Some(p.clone());
        Ok(p)
    }

    /// The names of its volumes, those that doze.hcl does not name too.
    fn all_its(&self) -> Vec<String> {
        let mut all = self.want.volumes.clone();
        all.extend(last::names(self.first.folder(), &self.want.container));
        all
    }

    /// Its main port, when one can tell whether it listens.
    fn port(&self) -> Option<u16> {
        self.want.port.filter(|_| self.want.protocol.tcp())
    }

    /// Whether its check is that port, and nothing else.
    fn is_judged_by_port(&self) -> bool {
        self.port().is_some() && self.want.ready.as_ref().is_none_or(|p| p.kind == "tcp")
    }

    /// The run of its first start that was finished, for its port as the block names it now was open in it ([`unfinished::Mark::was_open`]).
    fn was_open(&self, marks: &[unfinished::Mark]) -> Option<String> {
        let (port, is_check) = (self.port()?, self.is_judged_by_port());
        let it = marks.iter().find(|m| m.was_open(port, is_check));
        it.map(|m| m.run.clone())
    }

    /// Its first start, when it is noted that it was not finished.
    pub(crate) fn noted_unfinished(&self) -> Option<unfinished::Unfinished> {
        let marks = self.first.marks(&self.all_its());
        if self.was_open(&marks).is_some() {
            return None;
        }
        match unfinished::judged(&marks, false) {
            unfinished::Judged::Refused(volumes, cut) => {
                Some(unfinished::Unfinished::of(&self.want, volumes, cut))
            }
            _ => None,
        }
    }

    /// The container that was made ready, when the engine has it still (blocking).
    ///
    /// # Errors
    /// The engine says nothing: a start would only wait for the same silence once more.
    fn made(&self) -> Result<Option<engine::Prepared>, String> {
        let Some(p) = self.prepared() else {
            return Ok(None);
        };
        Ok((!engine::is_gone(&self.socket, &p.id)?).then_some(p))
    }

    /// The container gone from the engine, its volumes left for the next one, and which they are (blocking). It waits for one
    /// that is being made ready, which would come after it otherwise.
    pub fn remove_there(&self) -> Result<Vec<String>, String> {
        let _held = crate::lock(&self.work);
        let (ran, stay) = engine::remove(&self.socket, &self.want, self.first.folder())?;
        if ran.unwrap_or_else(|| self.prepared().is_some()) {
            self.forget();
        }
        *crate::lock(&self.ready) = None;
        Ok(stay)
    }

    /// Whether its container is there, and its last run ended in a kill (blocking, for a moment). An engine that does not run is
    /// not started for it.
    pub(crate) fn was_killed(&self) -> bool {
        const KILLED: i32 = 128 + 9;
        doze_containers_client::daemon_runs(&self.socket)
            && matches!(engine::found(&self.socket, &self.want), Ok(Some(v)) if v.exit_code == Some(KILLED))
    }

    /// Its container is to be made again, on volumes that somebody's data may be in: none of them is known to be empty any
    /// longer, whoever made it (`reset::never_ran` goes by both).
    pub(crate) fn forget(&self) {
        *crate::lock(&self.ready) = None;
        crate::lock(&self.volumes).made.clear();
    }

    /// Its image in the engine, pulled when it is missing (blocking, for minutes). It takes no turn, says at once that nothing
    /// is missing, and may run twice at once.
    ///
    /// # Errors
    /// Why the image cannot be had.
    pub fn provide(&self) -> Result<(), String> {
        self.provide_saying(drop)
    }

    fn provide_saying(&self, says: impl FnMut(String)) -> Result<(), String> {
        match self.uninstalled() {
            Some(why) => Err(why),
            None => engine::provide(&self.socket, &self.want, (&self.any_image, says)),
        }
    }

    /// The image that is on its way for it, and how far it is.
    pub(crate) fn pulls(&self) -> Option<doze_control::PullingView> {
        self.image.now()
    }

    /// Its volumes in the engine, made when missing (blocking).
    pub(crate) fn provide_volumes(&self) -> Result<(), String> {
        if let Some(why) = self.half_reset() {
            return Err(why);
        }
        let _held = crate::lock(&self.work);
        engine::provide_volumes(&self.socket, &self.want, &self.first, &self.volumes)
    }

    /// What of the container that is there now one of this block would not have; `None` when there is no
    /// container (blocking, for a moment), and while its env_file cannot be read: it is not made again then, and what it
    /// would be is not known.
    ///
    /// # Errors
    /// The engine does not say.
    pub(crate) fn unseen(&self) -> Result<Option<GoesAway>, String> {
        match self.uninstalled() {
            Some(why) => Err(why),
            None if self.want.env_unread.is_some() => Ok(None),
            None => engine::unseen(&self.socket, &self.want, SAYS_UNSEEN_WITHIN),
        }
    }

    /// The container as it was made ready; `None`: not yet. It never waits.
    fn prepared(&self) -> Option<engine::Prepared> {
        crate::lock(&self.ready).clone()
    }

    /// Where its port `name`, one beside the main one, is reached once it is made ready.
    pub(crate) fn beside(&self, name: &str) -> Option<String> {
        let port = *self.prepared()?.private.beside.get(name)?;
        Some(format!("{}:{port}", doze_engine::process::PRIVATE_HOST))
    }

    /// While the containers engine is uninstalled on purpose (`doze containers uninstall`, `dzc uninstall`): why it
    /// cannot start, and the fix. Nothing is asked of the engine then (there is none to ask).
    pub fn uninstalled(&self) -> Option<String> {
        let gone = doze_containers_client::uninstalled::read(&self.home)?;
        let fix = "`doze containers install` puts it back";
        Some(match self.want.port {
            Some(_) => format!("{}: {fix}", gone.said()),
            // Nothing wakes one without a port: it starts again when asked.
            None => format!(
                "{}: {fix}, then `doze restart {}`",
                gone.said(),
                self.want.block
            ),
        })
    }

    fn blocked_now(&self) -> Option<String> {
        self.uninstalled()
            .or_else(|| self.want.env_unread.clone())
            .or_else(|| self.half_reset())
            .or_else(|| self.taken())
            .or_else(|| Some(self.unfinished()?.refusal()))
    }

    fn planned(&self, p: &engine::Prepared) -> Planned {
        let backend = p
            .private
            .main
            .map(|port| format!("{}:{port}", doze_engine::process::PRIVATE_HOST))
            .unwrap_or_default();
        let process = Process {
            name: self.want.block.clone(),
            program: self.program.to_string_lossy().into_owned(),
            args: run::args(&self.socket, &self.want.container),
            env: Default::default(),
            dir: None,
            after: Vec::new(),
            ready: self.ready_check(p),
            hooks: Vec::new(),
            stop: Some(StopHow::Terminate),
            stop_grace_ms: Some(STOP_WAIT_MS),
            notify: false,
        };
        Planned {
            plan: Plan {
                processes: vec![process],
            },
            endpoint: Endpoint { backend },
            restart: None,
            // With a port doze fronts it and it sleeps after the stack's time; without one nothing could wake it,
            // so it stays on (as an app without a port), unless its own `sleep` says otherwise.
            supervised: p.private.main.is_none(),
            ready_within: self
                .want
                .ready_timeout
                .unwrap_or(doze_config::model::DEFAULT_READY_TIMEOUT),
        }
    }

    /// Its probe for an engine that does not say when a container is ready (`ready.rs` asks it first), against the
    /// private port the engine publishes it on; `log` reads the process's output, which is the container's. With a port and no probe: the port answering, unless it carries UDP only (nothing accepts a
    /// TCP check): then it is ready once it runs.
    fn ready_check(&self, p: &engine::Prepared) -> Option<Ready> {
        let at = |port: u16| format!("{}:{port}", doze_engine::process::PRIVATE_HOST);
        match (&self.want.ready, p.private.main) {
            (Some(r), _) if r.kind == "log" => Some(Ready::LogLine(regex::escape(&r.arg))),
            (Some(r), Some(port)) if r.kind == "http" => {
                Some(Ready::Http(format!("http://{}{}", at(port), r.arg)))
            }
            (_, Some(_)) if self.want.protocol == Transport::Udp => None,
            (_, Some(port)) => Some(Ready::Tcp(at(port))),
            (_, None) => None,
        }
    }
}

impl Planner for ContainerPlanner {
    /// The containers engine uninstalled on purpose blocks it, and so does a reset of it that is not finished (what
    /// is left of its data is not data to start on) and another project or block that has its container: failed with
    /// why, never counted as a failure in a row. So does a first start that was not finished (`unfinished.rs`).
    fn blocked(&self) -> Option<String> {
        self.blocked_now()
    }

    fn plan<'a>(&'a self, _ctx: &'a PlanCtx) -> BoxFuture<'a, Result<Planned, String>> {
        Box::pin(async move {
            let p = self.make_ready().await?;
            let me = self.clone();
            doze_os::task::apart("note", move || me.first_begins()).await??;
            Ok(self.planned(&p))
        })
    }

    fn fetches(&self) -> bool {
        self.pulls().is_some()
    }

    fn supervised(&self) -> bool {
        self.want.port.is_none()
    }

    #[cfg(unix)]
    fn readiness(&self) -> Option<&dyn doze_engine::ready::Readiness> {
        Some(self)
    }

    #[cfg(unix)]
    fn rest(&self) -> Option<&dyn doze_engine::rest::Rest> {
        Some(self)
    }

    /// Asked on the daemon's few async threads, so it never waits for a container that is being made or reset.
    fn endpoint(&self, _ctx: &PlanCtx) -> Option<Endpoint> {
        let port = self.prepared()?.private.main?;
        Some(Endpoint {
            backend: format!("{}:{port}", doze_engine::process::PRIVATE_HOST),
        })
    }
}

/// Makes every container ready in the background (`doze up`: pulls and creates, starts nothing). A wake meanwhile
/// waits for its own container's turn; one that fails here is said in the daemon's log and tried again at its wake.
///
/// One whose reset is not finished is left out: that was said when the daemon started, and its next wake makes it. So is one whose `env_file` cannot be read, which a wake says.
pub fn prepare_all(all: &[Arc<ContainerPlanner>]) {
    let can = |p: &&Arc<ContainerPlanner>| p.half_reset().is_none() && p.want.env_unread.is_none();
    for p in all.iter().filter(can) {
        let p = p.clone();
        doze_os::task::spawn(async move {
            if let Err(e) = p.make_ready().await
                && !p.is_replaced()
            {
                crate::say::say(format_args!("container {}: {e}", p.want.block));
            }
        });
    }
}

/// What a container that is made again does not have any more of the one before it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GoesAway {
    /// Volumes, which stay in the engine.
    pub unseen: Vec<doze_config::Unseen>,
    /// All that it wrote, which is deleted: it is made again, has run, and mounts no volume.
    pub all: bool,
}

/// The blocks of `cfg` whose container has no volume, not even one of its image's, as the note of the last one says. One
/// that was not made yet is not among them: what its image keeps is not known.
#[must_use]
pub fn without_volume(cfg: &Config) -> Vec<String> {
    let clusters = std::path::Path::new(&cfg.data_dir).join("clusters");
    let of = cfg
        .instances
        .iter()
        .filter(|i| i.enabled && i.shared().is_none());
    of.filter(|i| {
        i.container()
            .is_some_and(|c| c.volumes.is_empty() && c.mounts.iter().all(|m| m.read_only))
            && last::has_none(&clusters.join(&i.name))
    })
    .map(|i| i.name.clone())
    .collect()
}

/// The blocks of `cfg` whose first start here goes on with the container of a project that is gone, each with that
/// project's folder. The engine is asked, for a moment.
#[must_use]
pub fn inherited_by(cfg: &Config) -> Vec<(String, PathBuf)> {
    let own = cfg
        .instances
        .iter()
        .filter(|i| i.enabled && i.shared().is_none());
    own.filter_map(|i| {
        let from = ContainerPlanner::new(cfg, i, PathBuf::new())?.inherits()?;
        Some((i.name.clone(), from))
    })
    .collect()
}

/// The other project that has the containers of `cfg` by now, where `cfg` is as it will be with the state folder `old` as its
/// own; `new`: its stack gets another name with it, so nothing of the kind was started here. Nothing is written down.
#[must_use]
pub fn holder(cfg: &Config, old: &std::path::Path, new: bool) -> Option<Holder> {
    let own = |i: &&Instance| i.enabled && i.shared().is_none();
    let mut own = cfg.instances.iter().filter(own);
    own.find_map(|i| ContainerPlanner::new(cfg, i, PathBuf::new())?.in_the_way(old, new))
}

/// The containers of `cfg` that lose something when they are made again as doze.hcl has them now, each as a person
/// names it; and why an engine that runs does not say, which is asked for a moment. The shared ones are another daemon's.
#[must_use]
pub fn unseen_by(cfg: &Config) -> (Vec<(String, GoesAway)>, Option<String>) {
    let mut out = Vec::new();
    let own = |i: &&Instance| i.enabled && i.shared().is_none();
    for i in cfg.instances.iter().filter(own) {
        let Some(p) = ContainerPlanner::new(cfg, i, PathBuf::new()) else {
            continue;
        };
        // It is not started, and so not made again.
        if p.want.env_unread.is_some() {
            continue;
        }
        match p.unseen() {
            Ok(Some(lost)) if lost != GoesAway::default() => out.push((i.title(), lost)),
            Ok(_) => {}
            // Nor will it say more of the next.
            Err(why) => {
                let runs = doze_containers_client::daemon_runs(p.socket());
                return (out, runs.then_some(why));
            }
        }
    }
    (out, None)
}

/// The containers of `cfg` whose first start is noted as not finished, as a start of each will be refused: only doze's own
/// notes are read. One that was cut and not looked at since is not among them. The shared ones are another daemon's.
#[must_use]
pub fn unfinished_noted(cfg: &Config) -> Vec<unfinished::Unfinished> {
    let own = |i: &&Instance| i.enabled && i.shared().is_none();
    let all = cfg.instances.iter().filter(own);
    all.filter_map(|i| ContainerPlanner::new(cfg, i, PathBuf::new())?.noted_unfinished())
        .collect()
}

/// What is said while something waits for `block`, which may be in the middle of its first start, for `why`.
pub(crate) fn at_work_said(block: &str, why: &str) -> String {
    format!(
        "{block} may still be setting itself up: {why} (done all the same? `doze up --as-is {block}`)"
    )
}

const CUTS: &str = " has not finished its first start: cut off now, it is not started again before you say what becomes of its data";

/// What is said before a stop cuts the first start of `block`.
#[must_use]
pub fn cut_said(block: &str) -> String {
    format!("{block}{CUTS}")
}

/// Whether `line` is that ([`cut_said`]).
#[must_use]
pub fn is_cut_said(line: &str) -> bool {
    line.ends_with(CUTS)
}

/// What is said of a block that runs no more and whose first start doze did not see finish: whether anything was written is
/// looked at by the next start.
pub const CUT_OFF: &str = "its first start was cut off: the next one looks at what it left, and asks before it goes on with a part of a set-up";

/// The blocks of `cfg` that a first start has begun on and is not known to be finished: one that is stopped now is asked about
/// by the next start. Only doze's own notes are read. The shared ones are another daemon's.
#[must_use]
pub fn setting_up(cfg: &Config) -> Vec<String> {
    begun_on(cfg, ContainerPlanner::is_unfinished)
}

/// The same of those that run no more: their first start was cut off ([`CUT_OFF`]). A job on a database's image sets nothing
/// up, and how it ended is said already.
#[must_use]
pub fn cut_off(cfg: &Config) -> Vec<String> {
    begun_on(cfg, |p| p.is_unfinished() && !p.is_a_job())
}

fn begun_on(cfg: &Config, is: fn(&ContainerPlanner) -> bool) -> Vec<String> {
    let own = |i: &&Instance| i.enabled && i.shared().is_none();
    let all = cfg.instances.iter().filter(own);
    let sets_up = |i: &&Instance| {
        let p = ContainerPlanner::new(cfg, i, PathBuf::new());
        p.is_some_and(|p| is(&p))
    };
    all.filter(sets_up).map(|i| i.name.clone()).collect()
}

/// Why nothing about the containers of the doze home `home` works now: their engine runs and does not answer, with what
/// ends that. For whoever looks at a stack: it is only greeted, which wakes nothing, and one that does not run is not
/// started for it.
#[must_use]
pub fn silent_engine(home: &std::path::Path) -> Option<String> {
    let socket = engine_socket(home);
    if !doze_containers_client::daemon_runs(&socket) {
        return None;
    }
    engine::silent(&socket, doze_containers_client::patience::HELLO_WITHIN)
}

impl crate::Daemon {
    /// The planner of the container block `name`; `None` for anything else.
    pub(crate) fn container(&self, name: &str) -> Option<Arc<ContainerPlanner>> {
        self.inner.containers.of_block(name)
    }

    /// The stack's container blocks, whose sleep and off it checks in the engine. Before [`crate::Daemon::serve`] and
    /// before it is cloned.
    #[must_use]
    pub fn with_containers(mut self, containers: Containers) -> crate::Daemon {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.containers = containers;
        }
        self
    }
}
