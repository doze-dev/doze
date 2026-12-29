//! What is in the projects' folders, kept as last read ([`OnDisk`]). A folder may be on a disk that answers slowly or
//! never, so none is read by whoever asks: the last answer is given at once and a new one is read on a thread. A folder
//! that does not answer holds up only itself.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::apart::{self, lock};
use crate::on_disk::OnDisk;

/// Reads one folder, given what was read of it before.
type Read = dyn Fn(&Path, Option<&OnDisk>) -> OnDisk + Send + Sync;

/// How the folders are read.
#[derive(Clone)]
pub struct Reader {
    read: Arc<Read>,
    /// On threads of their own; else whoever asks reads.
    threads: bool,
    silent: Duration,
}

impl std::fmt::Debug for Reader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reader")
            .field("threads", &self.threads)
            .finish_non_exhaustive()
    }
}

impl Reader {
    /// On threads of their own: the app's, which draws on the thread that asks.
    #[must_use]
    pub fn threads() -> Reader {
        Reader::with(OnDisk::read)
    }

    /// By whoever asks, so that a test or a picture has the answer at once.
    #[must_use]
    pub fn at_once() -> Reader {
        Reader {
            threads: false,
            ..Reader::threads()
        }
    }

    /// The same, said not to answer after `silent`.
    #[must_use]
    pub fn silent_after(self, silent: Duration) -> Reader {
        Reader { silent, ..self }
    }

    /// On threads, by `read`: a stand-in for a slow disk.
    #[must_use]
    pub fn with(read: impl Fn(&Path, Option<&OnDisk>) -> OnDisk + Send + Sync + 'static) -> Reader {
        Reader {
            read: Arc::new(read),
            threads: true,
            silent: SILENT,
        }
    }
}

/// How long a folder may take before it is said not to answer. A network disk that wakes takes a few seconds.
const SILENT: Duration = Duration::from_secs(10);

/// A round that has been at one folder for this long is held up: another takes the folders behind it.
const HELD_UP: Duration = Duration::from_millis(100);

#[derive(Default)]
struct State {
    kept: HashMap<PathBuf, Kept>,
    /// Folders to read again, in the order they were asked for.
    queue: VecDeque<PathBuf>,
    /// Since when each round is at the folder it reads now, by the round's number.
    rounds: HashMap<u64, Instant>,
    started: u64,
}

#[derive(Default)]
struct Kept {
    last: Option<Arc<OnDisk>>,
    /// Since when it is being read, or waits for that: it is not asked for twice.
    asked: Option<Instant>,
}

impl Kept {
    /// It does not answer; whether that is news.
    fn now_silent(&mut self) -> bool {
        let last = Arc::make_mut(self.last.get_or_insert_default());
        let news = last.silent.is_none();
        last.silent.get_or_insert_with(std::time::SystemTime::now);
        news
    }
}

/// The folders of one hub. `changed` is told of a folder that reads otherwise than before.
pub(super) struct Folders {
    by: Reader,
    state: Mutex<State>,
    changed: Box<dyn Fn(&Path) + Send + Sync>,
}

impl std::fmt::Debug for Folders {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Folders")
            .field("known", &lock(&self.state).kept.len())
            .finish_non_exhaustive()
    }
}

impl Folders {
    pub(super) fn new(by: Reader, changed: impl Fn(&Path) + Send + Sync + 'static) -> Arc<Folders> {
        Arc::new(Folders {
            by,
            state: Mutex::default(),
            changed: Box::new(changed),
        })
    }

    /// `dir` as last read; the default, which says nothing, until it has been read once.
    pub(super) fn last(self: &Arc<Self>, dir: &str) -> Arc<OnDisk> {
        let dir = Path::new(dir);
        if !dir.is_absolute() {
            return Arc::default();
        }
        if let Some(k) = lock(&self.state).kept.get(dir) {
            return k.last.clone().unwrap_or_default();
        }
        self.look([dir.to_path_buf()]);
        let state = lock(&self.state);
        let last = state.kept.get(dir).and_then(|k| k.last.clone());
        last.unwrap_or_default()
    }

    /// Has `dirs` read again. One never read has a thread of its own; the others share one, as long as each answers.
    pub(super) fn look(self: &Arc<Self>, dirs: impl IntoIterator<Item = PathBuf>) {
        let mut state = lock(&self.state);
        let (mut first, mut silent) = (Vec::new(), Vec::new());
        for dir in dirs {
            let k = state.kept.entry(dir.clone()).or_default();
            if let Some(at) = k.asked {
                if at.elapsed() >= self.by.silent && k.now_silent() {
                    silent.push(dir);
                }
                continue;
            }
            k.asked = Some(Instant::now());
            if k.last.as_ref().is_none_or(|l| !l.looked) {
                first.push(dir);
            } else {
                state.queue.push_back(dir);
            }
        }
        let going = state.rounds.values().any(|at| at.elapsed() < HELD_UP);
        let again = !state.queue.is_empty() && !going;
        if again {
            state.started += 1;
            let n = state.started;
            state.rounds.insert(n, Instant::now());
        }
        let round = again.then_some(state.started);
        drop(state);
        for dir in silent {
            (self.changed)(&dir);
        }
        for dir in first {
            // Whoever reads at once has the answer already.
            let tell = self.by.threads;
            let at = dir.clone();
            if !self.run(move |f| f.read(&dir, tell))
                && let Some(k) = lock(&self.state).kept.get_mut(&at)
            {
                k.asked = None;
            }
        }
        // Its folders wait in the queue for the next look.
        if let Some(n) = round
            && !self.run(move |f| f.round(n))
        {
            lock(&self.state).rounds.remove(&n);
        }
    }

    /// Whether there was a thread to do `work` on.
    fn run(self: &Arc<Self>, work: impl FnOnce(&Folders) + Send + 'static) -> bool {
        if !self.by.threads {
            crate::drawing::waited_for(|| work(self));
            return true;
        }
        let own = Arc::clone(self);
        apart::start("doze-desk folder", move || work(&own))
    }

    /// Reads what waits, one folder after the other.
    fn round(&self, n: u64) {
        loop {
            let mut state = lock(&self.state);
            let Some(dir) = state.queue.pop_front() else {
                state.rounds.remove(&n);
                return;
            };
            state.rounds.insert(n, Instant::now());
            drop(state);
            self.read(&dir, true);
        }
    }

    fn read(&self, dir: &Path, tell: bool) {
        let was = lock(&self.state).kept.get(dir).and_then(|k| k.last.clone());
        let now = (self.by.read)(dir, was.as_deref());
        let changed = was.as_deref() != Some(&now);
        if let Some(k) = lock(&self.state).kept.get_mut(dir) {
            k.asked = None;
            if changed {
                k.last = Some(Arc::new(now));
            }
        }
        if changed && tell {
            (self.changed)(dir);
        }
    }

    /// Forgets the folders not in `dirs`: a project that is no more is not looked at.
    pub(super) fn keep(&self, dirs: &std::collections::HashSet<PathBuf>) {
        let mut state = lock(&self.state);
        state
            .kept
            .retain(|d, k| k.asked.is_some() || dirs.contains(d));
    }
}

#[cfg(test)]
#[path = "folders_tests.rs"]
mod tests;
