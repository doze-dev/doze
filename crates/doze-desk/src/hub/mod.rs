//! The hub: every stack on this machine, running or stopped, and the one way the rest of the app reads them (Go
//! `internal/desk/hub`). Nothing else in the app talks to a daemon's subscription.

mod acting;
mod blocks;
mod engine;
mod folders;
mod keeper;
mod leaving;
mod machine;
mod missed;
mod quiet;
mod refresh;
mod shared_acts;
mod shares;
mod verbs;
mod watch;

pub use blocks::{BlockAsk, FormOutcome};
pub use engine::EngineSource;
pub use folders::Reader;
pub use keeper::{Asked, Keeper, Recorded};
pub use machine::Spots;
pub use shared_acts::Ahead;
pub use verbs::VERB_TIMEOUT;
pub use watch::{ConsoleWatch, GLANCE_EVERY, Watch};

use crate::changed::{Batch, Changed};
use crate::clock::Clock;
use crate::coalesce::{self, Coalescer, Input, Policy};
use crate::name::name_from_key;
use crate::ring::LogRing;
use crate::stack::{Ctx, Stack, lock};
use crate::view::StackView;
use async_channel::{Receiver, Sender};
use doze_control::{Backoff, Client, LogFrame, Topic};
use doze_projects::{Project, StackKey, after_restart::Ended};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

type DialFn = dyn Fn(&StackKey, &Path) -> Client + Send + Sync;

/// How a hub is set up. [`Options::new`] is a real hub on a doze home.
#[derive(Clone)]
pub struct Options {
    /// doze's folder: `$DOZE_HOME`, else `~/.doze`.
    pub home: PathBuf,
    /// The client for a stack's control socket. Tests point it at a fixture daemon.
    pub dial: Arc<DialFn>,
    /// How often [`Hub::start`] looks for stacks that appeared or went away.
    pub every: Duration,
    pub clock: Clock,
    /// How long a follower waits before it dials again.
    pub backoff: Backoff,
    /// How often the UI hears of changes.
    pub policy: Policy,
    /// Where the containers engine is heard from.
    pub engine: EngineSource,
    /// The machine's files to watch ([`Spots`]): none for a test's or a fixture's hub.
    pub spots: Option<Spots>,
    /// The shared containers while no daemon runs them ([`Keeper`]): none for a test's or a fixture's hub.
    pub keeper: Option<Arc<dyn Keeper>>,
    /// How the projects' folders are read: by whoever asks ([`Options::new`]), or on threads, as the app needs it.
    pub folders: Reader,
    /// How far a `.doze` name gets on this machine, for a doze home: a test answers for its own.
    pub names_here: fn(&std::path::Path) -> doze_names::Here,
    /// How long a daemon may be silent while the window shows before it is asked whether it answers.
    pub ask_after: Duration,
}

impl fmt::Debug for Options {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Options")
            .field("home", &self.home)
            .field("every", &self.every)
            .field("clock", &self.clock)
            .field("backoff", &self.backoff)
            .field("policy", &self.policy)
            .finish_non_exhaustive()
    }
}

impl Options {
    /// A hub on the doze home `home`, looking every two seconds, dialling each stack's socket as the `app`.
    pub fn new(home: impl Into<PathBuf>) -> Options {
        Options {
            home: home.into(),
            dial: Arc::new(|_, sock| Client::socket(sock).named("app")),
            every: Duration::from_secs(2),
            clock: Clock::system(),
            backoff: Backoff::default(),
            policy: Policy::default(),
            engine: EngineSource::Off,
            spots: None,
            keeper: None,
            folders: Reader::at_once(),
            names_here: doze_names::Here::at,
            ask_after: Duration::from_secs(10),
        }
    }
}

/// Every stack, watched. Cheap to clone; the last clone dropped stops every stack's thread.
#[derive(Debug, Clone)]
pub struct Hub {
    shared: Arc<Shared>,
}

#[derive(Debug)]
struct Shared {
    o: Options,
    inner: Mutex<Inner>,
    /// The containers engine as last heard (`hub::engine`).
    engine: Mutex<crate::containers::EngineState>,
    /// The shells open in containers, by their stream ticket: what to do with the engine's word of how each ended.
    #[cfg_attr(not(unix), allow(dead_code))]
    // WHY: only the engine's socket, unix only, carries shells
    shells: Mutex<Shells>,
    input: Sender<Input>,
    updates: Receiver<Batch>,
    /// Closed when the hub goes, which ends the discovery thread.
    _alive: Sender<()>,
    alive: Receiver<()>,
    /// A stack that shares a container said something: the daemon that runs it may be there now.
    look: Sender<()>,
    looks: Receiver<()>,
    /// The projects' folders as last read.
    folders: Arc<folders::Folders>,
    /// The engine's silence (`hub::quiet`).
    #[cfg(unix)]
    engine_quiet: Mutex<quiet::Quiet>,
}

/// What to do with the engine's word of how each open shell ended, by its stream ticket.
#[derive(Default)]
struct Shells(HashMap<String, Box<dyn FnOnce(i32) + Send>>);

impl std::fmt::Debug for Shells {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_set().entries(self.0.keys()).finish()
    }
}

#[derive(Debug, Default)]
struct Inner {
    stacks: BTreeMap<StackKey, Stack>,
    stopped: BTreeMap<StackKey, Project>,
    /// Refresh has run once; the first run always reports.
    refreshed: bool,
    /// How many pages watch each optional topic of each stack, kept here so a stack that appears, or whose daemon
    /// is replaced, streams what is wanted from the start.
    wants: HashMap<StackKey, HashMap<Topic, usize>>,
    /// How many glances (Home's cards and tiles) watch each stack's stats, at [`GLANCE_EVERY`].
    glances: HashMap<StackKey, usize>,
    /// How many pages show each instance's console, by stack.
    consoles: HashMap<StackKey, BTreeMap<String, usize>>,
    /// No window shows (closed, minimised, behind another, on a sleeping display): the meters are not streamed,
    /// whatever pages watch (Go: a hidden page blurs). Logs are, into the ring the pages read.
    hidden: bool,
    /// The stacks this app has an action in flight on ([`Hub::set_acting`]).
    acting: BTreeSet<StackKey>,
    /// Those of which something may still run: the last stop of them did not end well ([`Hub::set_still_runs`]).
    still_runs: BTreeMap<StackKey, Arc<crate::still_runs::StillRuns>>,
    /// When the projects' folders were last read again.
    folders_at: Option<Instant>,
    /// The key of doze's own daemon for the shared containers (`hub::shares`).
    owner_key: Option<StackKey>,
    /// What the record says of the shared containers while no daemon runs them (`hub::keeper`).
    recorded: Option<Result<Recorded, String>>,
    /// The shared containers this app is deleting, as they were (`hub::leaving`).
    leaving: HashMap<String, leaving::Leaving>,
    /// How long each daemon has been silent (`hub::quiet`).
    quiet: HashMap<StackKey, quiet::Quiet>,
}

impl Hub {
    /// A hub that looks for stacks only when [`Hub::refresh`] is called.
    pub fn new(o: Options) -> Hub {
        let (input, rx) = async_channel::unbounded();
        let (out, updates) = async_channel::bounded(1);
        let policy = o.policy;
        let _ = thread::Builder::new()
            .name("doze-desk coalesce".into())
            .spawn(move || coalesce::run(Coalescer::new(policy), &rx, &out));
        let (alive_tx, alive) = async_channel::bounded(1);
        let (look, looks) = async_channel::bounded(1);
        let hub = Hub {
            shared: Arc::new_cyclic(|weak| Shared {
                folders: refresh::folders(o.folders.clone(), weak.clone()),
                o,
                inner: Mutex::new(Inner::default()),
                engine: Mutex::new(crate::containers::EngineState::default()),
                shells: Mutex::new(Shells::default()),
                input,
                updates,
                _alive: alive_tx,
                alive,
                look,
                looks,
                #[cfg(unix)]
                engine_quiet: Mutex::default(),
            }),
        };
        engine::start(&hub.shared);
        if let Some(spots) = hub.shared.o.spots.clone() {
            machine::start(&hub.shared, spots);
        }
        hub
    }

    /// A hub that looks for stacks now and then every [`Options::every`], until it is dropped.
    pub fn start(o: Options) -> Hub {
        let every = o.every;
        let hub = Hub::new(o);
        hub.refresh();
        let weak = Arc::downgrade(&hub.shared);
        let (alive, looks) = (hub.shared.alive.clone(), hub.shared.looks.clone());
        let _ = thread::Builder::new()
            .name("doze-desk discover".into())
            .spawn(move || {
                use crate::select::{Woke, any_until};
                let mut next = Instant::now() + every;
                loop {
                    // `alive` never carries a message: waiting on it is a sleep that ends early when the hub goes.
                    let woke = any_until(&alive, &[&looks], 0, Some(next));
                    if matches!(woke, Some(Woke::Command(_) | Woke::Event(_, None))) {
                        return;
                    }
                    let Some(shared) = weak.upgrade() else {
                        return;
                    };
                    let hub = Hub { shared };
                    if woke.is_some() && hub.follows_owner() {
                        continue;
                    }
                    hub.refresh();
                    next = Instant::now() + every;
                }
            });
        hub
    }

    /// The batches of changes, at most one a frame (see [`Policy`]). One consumer: the UI.
    pub fn updates(&self) -> &Receiver<Batch> {
        &self.shared.updates
    }

    /// The UI was shown or hidden; while hidden it hears of nothing (unless the policy says otherwise).
    pub fn set_visible(&self, visible: bool) {
        let _ = self.shared.input.try_send(Input::Visible(visible));
        let mut inner = lock(&self.shared.inner);
        if inner.hidden == !visible {
            return;
        }
        inner.hidden = !visible;
        for (key, s) in &inner.stacks {
            s.command(crate::stack::Cmd::Topics(refresh::wanted(&inner, key)));
        }
        if visible {
            inner.quiet.values_mut().for_each(quiet::Quiet::shown);
        }
        drop(inner);
        if visible {
            #[cfg(unix)]
            lock(&self.shared.engine_quiet).shown();
            self.look_folders();
        }
    }

    /// Whether the UI shows (the last [`Hub::set_visible`]).
    pub fn visible(&self) -> bool {
        !lock(&self.shared.inner).hidden
    }

    /// What time the hub says it is: the wall clock, or a test's or a fixture's, so a page's "up 14m" or countdown agrees
    /// with the hub.
    pub fn now(&self) -> std::time::SystemTime {
        self.shared.o.clock.now()
    }

    /// doze's folder: where projects, and the app's own prefs, live.
    pub fn home(&self) -> &Path {
        &self.shared.o.home
    }

    fn changed(&self, c: Changed) {
        let _ = self.shared.input.try_send(Input::Changed(c));
    }

    fn ctx(&self) -> Ctx {
        Ctx {
            clock: self.shared.o.clock.clone(),
            backoff: self.shared.o.backoff,
            out: self.shared.input.clone(),
            look: self.shared.look.clone(),
        }
    }

    /// Every stack known, running ones first, each group by name (Go `Stacks`). Doze's own daemon for the shared
    /// containers is not one ([`Hub::sharing`]).
    pub fn stacks(&self) -> Vec<StackView> {
        let inner = lock(&self.shared.inner);
        let acting = |k: &StackKey| inner.acting.contains(k);
        let owner = inner.owner_for_stacks();
        let mut out: Vec<StackView> = inner
            .stacks
            .iter()
            .filter(|(key, _)| !inner.is_hidden(key))
            .map(|(_, s)| shares::folded(self.running_view(s, &acting), &owner))
            .collect();
        out.extend(
            inner
                .stopped
                .iter()
                .filter(|(key, _)| !inner.is_hidden(key))
                .map(|(key, p)| self.stopped_view(key, p, &inner)),
        );
        drop(inner);
        out.sort_by(|a, b| {
            b.running
                .cmp(&a.running)
                .then_with(|| doze_display::natural_cmp(&a.name, &b.name))
                .then_with(|| a.key.cmp(&b.key))
        });
        out
    }

    /// Whether the disk was looked at once: before, [`Hub::stacks`] is empty and says nothing.
    #[must_use]
    pub fn has_looked(&self) -> bool {
        lock(&self.shared.inner).refreshed
    }

    /// One stack, running or stopped.
    pub fn stack(&self, key: &StackKey) -> Option<StackView> {
        let inner = lock(&self.shared.inner);
        let acting = |k: &StackKey| inner.acting.contains(k);
        if let Some(s) = inner.stacks.get(key) {
            return Some(shares::folded(
                self.running_view(s, &acting),
                &inner.owner_for_stacks(),
            ));
        }
        inner
            .stopped
            .get(key)
            .map(|p| self.stopped_view(key, p, &inner))
    }

    /// Reads a running stack's log ring; `None` for a stack that is not running.
    pub fn with_logs<R>(&self, key: &StackKey, f: impl FnOnce(&LogRing) -> R) -> Option<R> {
        let inner = lock(&self.shared.inner);
        inner.stacks.get(key).map(|s| s.with_ring(f))
    }

    /// What an instance (`""`: every instance) printed, oldest first, as far back as the hub keeps (Go `Logs`).
    /// Copies: a page drawing the ring reads it in place with [`Hub::with_logs`].
    pub fn logs(&self, key: &StackKey, instance: &str) -> Vec<LogFrame> {
        self.with_logs(key, |r| r.tail(instance, usize::MAX))
            .unwrap_or_default()
    }

    /// How many lines an instance (`""`: every instance) ever added (Go `LogsVersion`).
    pub fn logs_version(&self, key: &StackKey, instance: &str) -> u64 {
        self.with_logs(key, |r| r.added(instance)).unwrap_or(0)
    }
}

fn running_view(s: &Stack, acting: &dyn Fn(&StackKey) -> bool) -> StackView {
    let mut v = s.view();
    v.acting = acting(&v.key);
    if v.name.is_empty() && v.dir.is_empty() {
        // A daemon from an older doze says neither: its state folder still carries the name.
        v.name = name_from_key(v.key.dir());
    }
    v
}

impl Hub {
    /// The project folder `dir` as last read. It is never read by whoever asks (but in a test's or a fixture's hub).
    #[must_use]
    pub fn folder(&self, dir: &str) -> Arc<crate::OnDisk> {
        self.shared.folders.last(dir)
    }

    fn running_view(&self, s: &Stack, acting: &dyn Fn(&StackKey) -> bool) -> StackView {
        let mut v = running_view(s, acting);
        v.folder = self.folder(&v.dir);
        v
    }

    fn stopped_view(&self, key: &StackKey, p: &Project, inner: &Inner) -> StackView {
        let mut v = StackView::new(key.clone());
        v.acting = inner.acting.contains(key);
        v.still_runs = inner.still_runs.get(key).cloned();
        v.name.clone_from(&p.name);
        v.dir = refresh::dir_of(p);
        v.folder = self.folder(&v.dir);
        v.last_up = p.last_up.map(std::time::SystemTime::from);
        v.last_down = p.last_down.map(std::time::SystemTime::from);
        v.last_set.clone_from(&p.last_set);
        p.not_back().unwrap_or_default().clone_into(&mut v.not_back);
        v.ended_by_restart = p.is_due_back(boot(), Ended::Killed);
        v
    }
}

/// Which start of the computer this is: one for the app's life.
fn boot() -> Option<&'static str> {
    static BOOT: OnceLock<Option<String>> = OnceLock::new();
    BOOT.get_or_init(doze_os::identity::boot_id).as_deref()
}
