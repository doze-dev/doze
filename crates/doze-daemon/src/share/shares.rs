//! What the daemon of the shared containers knows of them besides its engine: the record, which run here, and which
//! projects are connected.

use super::absent::Absent;
use super::store::{Store, Users};
use crate::gate::Gates;
use doze_control::ShareProject;
use doze_engine::Engine;
use doze_engine::events::{Event, Kind};
use doze_fs::fs::{Fs, RealFs};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// How long things may take.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// A connected project has so long to say that its apps are stopped, when the data is new.
    pub answer: Duration,
    /// So long after the daemon's start a project on the record may still be about to connect.
    pub start: Duration,
    /// Between two tries at what failed: which data it is, or the record.
    pub again: Duration,
    /// With nobody connected and none awake for so long, the daemon ends.
    pub unused: Duration,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            answer: Duration::from_secs(60),
            start: Duration::from_secs(5),
            again: Duration::from_secs(1),
            unused: Duration::from_secs(600),
        }
    }
}

/// Which data a container holds.
pub(crate) trait Data: Send + Sync + std::fmt::Debug {
    /// Another word whenever it starts empty: once a volume of it was deleted and made again. It wakes nothing, and
    /// blocks.
    ///
    /// # Errors
    /// There is no such container yet, or the engine does not say.
    fn data(&self) -> Result<String, String>;
}

/// One that runs here.
#[derive(Debug)]
pub(super) struct Here {
    pub(super) data: Arc<dyn Data>,
    /// The id of its container when it last was to start.
    pub(super) made: Mutex<String>,
    /// One look at its data at a time.
    pub(super) look: tokio::sync::Mutex<()>,
    /// Why it is not known which data it has, when that could not be told or not be written down.
    pub(super) unknown: Mutex<Option<String>>,
    /// Why its gate is still shut with nobody left to wait for: that it opens could not be written down.
    pub(super) unwritten: Mutex<Option<String>>,
}

pub(super) struct Inner<F: Fs> {
    pub(super) store: Store<F>,
    pub(super) limits: Limits,
    pub(super) here: RwLock<BTreeMap<String, Arc<Here>>>,
    /// How many streams each project has open, by its folder.
    pub(super) connected: watch::Sender<BTreeMap<String, usize>>,
    /// Told when who uses what changed, or who answered.
    pub(super) moves: watch::Sender<()>,
    /// When projects could first connect.
    pub(super) began: OnceLock<Instant>,
    engine: OnceLock<(Engine, Gates)>,
    /// Those of the record that are not here.
    pub(super) absent: watch::Sender<BTreeMap<String, Absent>>,
}

/// All of them. Copies are the same ones.
pub struct Shares<F: Fs = RealFs>(pub(super) Arc<Inner<F>>);

/// The names alone: the engine has planners that have this again, without an end.
impl<F: Fs> std::fmt::Debug for Shares<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let here = self.0.here.try_read();
        let names: Vec<String> = here.map_or_else(|_| Vec::new(), |h| h.keys().cloned().collect());
        f.debug_tuple("Shares").field(&names).finish()
    }
}

impl<F: Fs> Clone for Shares<F> {
    fn clone(&self) -> Self {
        Shares(self.0.clone())
    }
}

/// A project with a stream open, until it is dropped.
#[derive(Debug)]
pub(crate) struct Connected<F: Fs = RealFs> {
    of: Shares<F>,
    dir: String,
}

impl<F: Fs> Drop for Connected<F> {
    fn drop(&mut self) {
        self.of.0.connected.send_modify(|all| {
            if let Some(n) = all.get_mut(&self.dir) {
                *n -= 1;
                if *n == 0 {
                    all.remove(&self.dir);
                }
            }
        });
        self.of.nudge();
    }
}

impl<F: Fs> Shares<F> {
    /// The containers recorded in the state folder `dir`, none of which run here yet. Call [`Shares::attach`] once the
    /// engine is there.
    #[must_use]
    pub fn new(fs: F, dir: &Path, limits: Limits) -> Self {
        Shares(Arc::new(Inner {
            store: Store::open(fs, dir),
            limits,
            here: RwLock::default(),
            connected: watch::Sender::default(),
            moves: watch::Sender::default(),
            began: OnceLock::new(),
            engine: OnceLock::new(),
            absent: watch::Sender::default(),
        }))
    }

    /// The engine that runs them, and the gates of its front.
    pub fn attach(&self, engine: &Engine, gates: &Gates) {
        let _ = self.0.engine.set((engine.clone(), gates.clone()));
    }

    pub(super) fn gates(&self) -> Gates {
        self.0
            .engine
            .get()
            .map(|(_, g)| g.clone())
            .unwrap_or_default()
    }

    /// `name` runs here from now on. Nobody gets in to data that was new when the last daemon ended.
    pub(super) fn put(&self, name: &str, data: Arc<dyn Data>) {
        let shut = self.of(name, |s| s.shut.is_some()).unwrap_or_default();
        let had = crate::write(&self.0.here).insert(
            name.to_owned(),
            Arc::new(Here {
                data,
                made: Mutex::default(),
                look: tokio::sync::Mutex::default(),
                unknown: Mutex::default(),
                unwritten: Mutex::default(),
            }),
        );
        if had.is_none() {
            self.gates().put(name, !shut);
            if shut {
                self.wait_for_quiet(name);
            }
        }
    }

    /// It runs here no more.
    pub(super) fn take(&self, name: &str) {
        crate::write(&self.0.here).remove(name);
        self.gates().take(name);
    }

    /// `what` of the record of `name`, as last read or written.
    pub(super) fn of<R>(
        &self,
        name: &str,
        what: impl FnOnce(&super::store::Shared) -> R,
    ) -> Option<R> {
        self.held()?.get(name).map(what)
    }

    fn held(&self) -> Option<Arc<Users>> {
        self.0.store.held().ok()
    }

    /// Who uses `name`, less those whose folder is gone.
    pub(crate) fn used_by(&self, name: &str) -> Vec<ShareProject> {
        self.of(name, super::store::Shared::users)
            .unwrap_or_default()
    }

    /// Who used `name`, from a folder that is gone.
    pub(crate) fn once_used(&self, name: &str) -> Vec<ShareProject> {
        self.of(name, super::store::Shared::once_used)
            .unwrap_or_default()
    }

    /// Which data is in it, as last written down.
    pub(crate) fn data(&self, name: &str) -> String {
        self.of(name, |s| s.data.clone()).unwrap_or_default()
    }

    /// `project` has a stream open until what this answers is dropped.
    pub(crate) fn connected(&self, project: &ShareProject) -> Connected<F> {
        self.0
            .connected
            .send_modify(|all| *all.entry(project.dir.clone()).or_default() += 1);
        self.moved();
        Connected {
            of: self.clone(),
            dir: project.dir.clone(),
        }
    }

    /// Projects can connect from now on.
    pub(super) fn began(&self) {
        let _ = self.0.began.set(Instant::now());
        self.moved();
    }

    /// Who uses what, or who answered, is not what it was.
    pub(super) fn moved(&self) {
        self.0.moves.send_replace(());
        self.nudge();
    }

    /// Whoever watches the containers looks again.
    pub(super) fn nudge(&self) {
        if let Some((e, _)) = self.0.engine.get() {
            e.nudge();
        }
    }

    /// Into the journal.
    pub(super) fn tell(&self, name: &str, kind: Kind, detail: &str) {
        if let Some((e, _)) = self.0.engine.get() {
            e.event(Event::new(kind, name).detail(detail));
        }
    }

    /// `work` on a blocking thread: it reads or writes the disk, or asks the containers engine.
    pub(super) async fn blocking<R: Send + 'static>(
        &self,
        work: impl FnOnce(&Self) -> Result<R, String> + Send + 'static,
    ) -> Result<R, String> {
        let me = self.clone();
        match doze_os::task::blocking(move || work(&me)).await {
            Ok(done) => done,
            Err(e) => Err(format!("it was cut off: {e}")),
        }
    }
}
