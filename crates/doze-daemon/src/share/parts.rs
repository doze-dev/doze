//! Every stack's part of every shared container, made, kept and deleted: `state.rs` says what is due, this does it.
//!
//! One command at a time for one part, whoever asks for it, and any number of parts at once: a part has a turn of its
//! own ([`Lane`]). A command runs on a task of its own, so an ask that goes away does not stop it; it holds the container
//! awake, and is killed at [`Limits::command`]. Until it is known to be gone its part's turn is not given on.
//!
//! What is waiting to be made is made each time the container starts, before the connection that woke it goes through,
//! and when its stack asks. Nothing is tried again on a timer.

use super::ask::{Asker, Room, join, own};
use super::inside::{Ended, Inside};
use super::leave::LEAVING;
use super::state::{Do, Input, Now, Phase, Removing, step};
use super::store::{Record, Store, Users};
use super::words::{self, For, Of};
use crate::door::{Door, Entered};
use crate::random::hex as random;
use doze_config::per_stack::{Part, PerStack};
use doze_control::{ShareView, UsedBy};
use doze_engine::Engine;
use doze_engine::events::{Event, Kind};
use doze_engine::stack::Shown;
use doze_fs::fs::{Fs, RealFs};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::{OwnedMutexGuard, Semaphore, oneshot};

/// How long things may take.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// A `setup` or a `remove`.
    pub command: Duration,
    /// Until a command that is being killed is said to have failed, whether it is gone or not.
    pub gone: Duration,
    /// The connection that woke the container waits so long for what is due; a slow or a failing part of another stack
    /// is not its business for longer.
    pub serving: Duration,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            command: Duration::from_secs(60),
            gone: Duration::from_secs(5),
            serving: Duration::from_secs(10),
        }
    }
}

/// Commands at once, over all containers; and those of parts that failed the last time, tried again because the
/// container started: they never take the places of the others.
const AT_ONCE: usize = 8;
const AGAIN_AT_ONCE: usize = 2;

/// The most steps one ask leads to: a remove, a setup, and the look that finds nothing left; and a reset in between.
const STEPS: usize = 6;

/// One shared container.
#[derive(Debug)]
pub struct Sharing {
    pub container: String,
    /// Its image, by which a stack asks for it.
    pub image: String,
    /// `None`: a stack has nothing of its own in it, and reaches it as everybody does.
    pub per_stack: Option<PerStack>,
    /// The container's own `url` (a template); empty: it has none.
    pub url: String,
    pub inside: Arc<dyn Inside>,
    /// What of its texts is not shown.
    pub shown: Shown,
}

#[derive(Debug)]
struct Container {
    sharing: Sharing,
    /// The print of its `setup`.
    setup: String,
    /// The data it had when it was last asked: views read it without asking.
    data: Mutex<Option<String>>,
}

/// One part's turn.
#[derive(Debug, Default)]
struct Lane {
    turn: Arc<tokio::sync::Mutex<()>>,
    /// How many commands have failed. Whoever waited for a turn while one did takes its answer instead of running it
    /// again at once.
    failures: AtomicU64,
}

#[derive(Debug)]
struct Inner<F: Fs> {
    store: Store<F>,
    containers: BTreeMap<String, Container>,
    /// The shared stack's folder and its doze.hcl, for the messages.
    shared: PathBuf,
    file: String,
    limits: Limits,
    lanes: Mutex<BTreeMap<(String, String), Arc<Lane>>>,
    places: Semaphore,
    again: Semaphore,
    engine: OnceLock<(Engine, Door)>,
}

/// A part's turn, taken: nothing else is done for it, and the daemon does not end, until it is given on.
struct Turn {
    _lane: OwnedMutexGuard<()>,
    _inside: Option<Entered>,
}

/// All of them. Copies are the same ones.
#[derive(Debug)]
pub struct Parts<F: Fs = RealFs>(Arc<Inner<F>>);

impl<F: Fs> Clone for Parts<F> {
    fn clone(&self) -> Self {
        Parts(self.0.clone())
    }
}

/// One part, by name.
#[derive(Debug, Clone)]
struct Key {
    container: String,
    stack: String,
}

/// A command to run, and what it is for.
#[derive(Clone)]
struct Command {
    what: For,
    /// `None`: there is nothing to run, and it is done.
    text: Option<String>,
    password: String,
    env: Vec<String>,
}

impl<F: Fs> Parts<F> {
    /// The parts of `containers`, recorded in the state folder `dir`; the shared stack is declared in `shared`. Call [`Parts::attach`] once the engine is there.
    #[must_use]
    pub fn new(fs: F, dir: &Path, shared: &Path, containers: Vec<Sharing>, limits: Limits) -> Self {
        let containers = containers.into_iter().map(|sharing| {
            let setup = sharing.per_stack.as_ref().and_then(|p| p.setup.as_deref());
            let c = Container {
                setup: print(setup.unwrap_or_default()),
                data: Mutex::default(),
                sharing,
            };
            (c.sharing.container.clone(), c)
        });
        Parts(Arc::new(Inner {
            store: Store::open(fs, dir),
            containers: containers.collect(),
            file: shared.join("doze.hcl").display().to_string(),
            shared: shared.to_owned(),
            limits,
            lanes: Mutex::default(),
            places: Semaphore::new(AT_ONCE),
            again: Semaphore::new(AGAIN_AT_ONCE),
            engine: OnceLock::new(),
        }))
    }

    /// The engine that runs the containers: held awake while a command runs, told what happened. And the daemon's door:
    /// a part that is being made is somebody inside.
    pub fn attach(&self, engine: &Engine, door: &Door) {
        let _ = self.0.engine.set((engine.clone(), door.clone()));
    }

    fn engine(&self) -> Option<&Engine> {
        self.0.engine.get().map(|(e, _)| e)
    }

    /// The container of `image`, however the reference is spelled, when it is one that is shared here.
    #[must_use]
    pub fn of_image(&self, image: &str) -> Option<String> {
        let read = |r: &str| r.parse::<doze_oci::Reference>().ok();
        let asked = read(image)?;
        let all = &self.0.containers;
        let found = all
            .iter()
            .find(|(_, c)| read(&c.sharing.image).as_ref() == Some(&asked));
        found.map(|(name, _)| name.clone())
    }

    /// Why a stack cannot have a part of `container`, which is not one that is shared here.
    #[must_use]
    pub fn not_declared(&self, container: &str) -> String {
        let declared: Vec<String> = self.0.containers.keys().cloned().collect();
        doze_config::shares::not_declared(&self.0.shared, container, &declared)
    }

    /// `who`'s part of `container`, on the record from now on, reached at `address`.
    ///
    /// # Errors
    /// The join table's (`ask.rs`), or the record's.
    pub async fn join(
        &self,
        container: &str,
        (stack, dir): (String, String),
        address: String,
    ) -> Result<ShareView, String> {
        let key = Key {
            container: container.to_owned(),
            stack,
        };
        self.blocking(move |me| {
            let c = me.container(&key.container)?;
            let numbers = c.sharing.per_stack.as_ref().and_then(|p| p.numbers);
            let record = me.0.store.change(|users| {
                let room = Room {
                    container: &key.container,
                    numbers,
                    file: &me.0.file,
                };
                let who = Asker {
                    stack: &key.stack,
                    dir: &dir,
                };
                join(users, room, who, || random(16)).map(|r| r.clone())
            })?;
            me.nudge();
            Ok(c.told(&record, &address))
        })
        .await
    }

    /// `who`'s part made, if it is not: the container is ready. What it is told then, reached at `address`.
    ///
    /// # Errors
    /// Why it is not made.
    pub async fn make(
        &self,
        container: &str,
        (stack, dir): (String, String),
        address: String,
        since: Since,
    ) -> Result<ShareView, String> {
        let key = Key {
            container: container.to_owned(),
            stack,
        };
        self.go(key.clone(), None, &self.0.places, since).await?;
        self.blocking(move |me| {
            let c = me.container(&key.container)?;
            let users = me.0.store.users()?;
            let who = Asker {
                stack: &key.stack,
                dir: &dir,
            };
            Ok(c.told(own(&users, &key.container, who)?, &address))
        })
        .await
    }

    /// Whether [`Parts::reset`] has something to do and can: nothing is changed, and nothing woken.
    ///
    /// # Errors
    /// Why not.
    pub async fn may_reset(&self, container: &str, who: (String, String)) -> Result<(), String> {
        let container = container.to_owned();
        self.blocking(move |me| {
            let c = me.container(&container)?;
            let users = me.0.store.users()?;
            let who = Asker {
                stack: &who.0,
                dir: &who.1,
            };
            own(&users, &container, who)?;
            match &c.sharing.per_stack {
                Some(p) if p.remove.is_some() => Ok(()),
                _ => Err(words::no_remove(&container, &me.0.file)),
            }
        })
        .await
    }

    /// `stack`'s data in `container` deleted, and its part made again; or its record gone with it (`forget`). The
    /// container is ready, and [`Parts::may_reset`] said yes.
    ///
    /// # Errors
    /// Why its data is still there, or why it is not made again.
    pub async fn reset(&self, container: &str, stack: &str, forget: bool) -> Result<(), String> {
        let key = Key {
            container: container.to_owned(),
            stack: stack.to_owned(),
        };
        let since = self.since(container, stack);
        self.go(key, Some(Removing { forget }), &self.0.places, since)
            .await
    }

    /// `container` is ready: every part that is due is made, or deleted. It comes back when they are done, or after
    /// [`Limits::serving`], with an engine that does not answer too; what is not done goes on. It does not wait for those
    /// that failed the last time.
    pub async fn serve(&self, container: &str) {
        let (me, name) = (self.clone(), container.to_owned());
        // On a task of its own, which goes on when nobody waits for it any more.
        let all = tokio::spawn(async move { me.make_due(&name).await });
        let _ = tokio::time::timeout(self.0.limits.serving, all).await;
    }

    /// Does what is due in `container`, all of it at once, and comes back with those that did not fail the last time.
    async fn make_due(&self, container: &str) {
        let name = container.to_owned();
        let due = match self.blocking(move |me| me.due(&name)).await {
            Ok(due) => due,
            Err(why) => {
                crate::say::say(format_args!("the shared {container}: {why}"));
                return;
            }
        };
        let mut fresh = tokio::task::JoinSet::new();
        for (key, failed) in due {
            let me = self.clone();
            let since = me.since(&key.container, &key.stack);
            let job = async move {
                let places = if failed { &me.0.again } else { &me.0.places };
                // Its failure is on the record and in the journal.
                let _ = me.go(key, None, places, since).await;
            };
            if failed {
                tokio::spawn(job);
            } else {
                fresh.spawn(job);
            }
        }
        while fresh.join_next().await.is_some() {}
    }

    /// `container` was started from nothing (all its data was reset): every part is to be made again.
    ///
    /// # Errors
    /// The record's.
    pub async fn data_is_new(&self, container: &str) -> Result<(), String> {
        let container = container.to_owned();
        self.blocking(move |me| {
            me.0.store.change(|users| {
                for r in users.get_mut(&container).into_iter().flatten() {
                    if matches!(r.phase, Phase::Made(_)) {
                        r.phase = Phase::Wanted;
                    }
                }
                Ok(())
            })?;
            me.nudge();
            Ok(())
        })
        .await
    }

    /// Who has a part of `container`; nobody when that cannot be read (every ask says so then).
    #[must_use]
    pub fn used_by(&self, container: &str) -> Vec<UsedBy> {
        let (Ok(users), Some(c)) = (self.0.store.held(), self.0.containers.get(container)) else {
            return Vec::new();
        };
        let data = crate::lock(&c.data).clone();
        let made = |r: &Record| match &r.phase {
            Phase::Made(m) => m.setup == c.setup && data.as_ref().is_none_or(|d| *d == m.data),
            _ => false,
        };
        users
            .get(container)
            .into_iter()
            .flatten()
            .map(|r| UsedBy {
                stack: r.stack.clone(),
                dir: r.dir.clone(),
                made: made(r),
                why: r.why.clone(),
            })
            .collect()
    }

    /// How many commands for a part have failed so far: an ask says it from before it woke the container, and takes the
    /// answer of one that failed since.
    #[must_use]
    pub fn since(&self, container: &str, stack: &str) -> Since {
        let lane = self.lane(container, stack);
        Since(lane.failures.load(Ordering::SeqCst))
    }

    fn lane(&self, container: &str, stack: &str) -> Arc<Lane> {
        crate::lock(&self.0.lanes)
            .entry((container.to_owned(), stack.to_owned()))
            .or_default()
            .clone()
    }

    fn container(&self, name: &str) -> Result<&Container, String> {
        self.0
            .containers
            .get(name)
            .ok_or_else(|| format!("{name} is not a shared container"))
    }

    fn nudge(&self) {
        if let Some(e) = self.engine() {
            e.nudge();
        }
    }

    /// `work` on a blocking thread: it reads or writes the disk, or asks the containers engine.
    async fn blocking<R: Send + 'static>(
        &self,
        work: impl FnOnce(&Self) -> Result<R, String> + Send + 'static,
    ) -> Result<R, String> {
        let me = self.clone();
        match tokio::task::spawn_blocking(move || work(&me)).await {
            Ok(done) => done,
            Err(e) => Err(format!("it was cut off: {e}")),
        }
    }

    /// The parts of `container` with something to do, and whether each failed the last time.
    fn due(&self, container: &str) -> Result<Vec<(Key, bool)>, String> {
        let users = self.0.store.users()?;
        let Some(records) = users.get(container).filter(|r| !r.is_empty()) else {
            return Ok(Vec::new());
        };
        let c = self.container(container)?;
        let data = c.look()?;
        let now = c.now(&data);
        let is_due = |r: &&Record| {
            step(Some(&r.phase), Input::Serve(now)).is_some_and(|(_, what)| what != Do::Nothing)
        };
        let key = |r: &Record| Key {
            container: container.to_owned(),
            stack: r.stack.clone(),
        };
        Ok(records
            .iter()
            .filter(is_due)
            .map(|r| (key(r), !r.why.is_empty()))
            .collect())
    }

    /// Everything that is due for a part, `reset` first, on a task of its own.
    async fn go(
        &self,
        key: Key,
        reset: Option<Removing>,
        places: &Semaphore,
        since: Since,
    ) -> Result<(), String> {
        let lane = self.lane(&key.container, &key.stack);
        let held = lane.turn.clone().lock_owned().await;
        let turn = match self.0.engine.get().map(|(_, door)| door.enter()) {
            Some(None) => return Err(LEAVING.into()),
            inside => Turn {
                _lane: held,
                _inside: inside.flatten(),
            },
        };
        if reset.is_none()
            && lane.failures.load(Ordering::SeqCst) != since.0
            && let Some(why) = self.why(&key)
        {
            return Err(why);
        }
        let Ok(_place) = places.acquire().await else {
            return Err("doze is stopping".into());
        };
        let me = self.clone();
        match tokio::spawn(async move { me.steps(key, reset, turn).await }).await {
            Ok(done) => done,
            Err(e) => Err(format!("it was cut off: {e}")),
        }
    }

    /// Why the last command for a part failed, if it did.
    fn why(&self, key: &Key) -> Option<String> {
        let users = self.0.store.held().ok()?;
        let r = users
            .get(&key.container)?
            .iter()
            .find(|r| r.stack == key.stack)?;
        (!r.why.is_empty()).then(|| r.why.clone())
    }

    async fn steps(&self, key: Key, mut reset: Option<Removing>, turn: Turn) -> Result<(), String> {
        let _awake = self.engine().and_then(|e| e.hold(&key.container));
        let mut turn = Some(turn);
        for _ in 0..STEPS {
            let (k, how) = (key.clone(), reset.take());
            let next = self.blocking(move |me| me.next(&k, how)).await?;
            let Some((command, data)) = next else {
                return Ok(());
            };
            let ended = self.run(&key, &command, &mut turn).await;
            let k = key.clone();
            self.blocking(move |me| me.ended(&k, &command, &data, ended))
                .await?;
        }
        Err(format!(
            "the shared {} was changed again and again while {} was made ready in it",
            key.container, key.stack
        ))
    }

    /// The next command for a part, on the record before it is run, with the data the container has; `None`: nothing is
    /// due.
    fn next(
        &self,
        key: &Key,
        reset: Option<Removing>,
    ) -> Result<Option<(Command, String)>, String> {
        let c = self.container(&key.container)?;
        let data = c.look()?;
        let input = match reset {
            Some(how) => Input::Reset(how),
            None => Input::Serve(c.now(&data)),
        };
        let (what, record) = self.0.store.change(|users| advance(users, key, input))?;
        self.nudge();
        let what = match what {
            Do::Nothing => return Ok(None),
            Do::Refuse => return Err(words::nothing(&key.container, &key.stack)),
            Do::Setup => For::Setup,
            Do::Remove => For::Remove,
        };
        let Some(record) = record else {
            return Err(words::nothing(&key.container, &key.stack));
        };
        let texts = c.sharing.per_stack.as_ref();
        let text = match what {
            For::Setup => texts.and_then(|p| p.setup.clone()),
            For::Remove => match texts.and_then(|p| p.remove.clone()) {
                Some(remove) => Some(remove),
                None => return Err(words::no_remove(&key.container, &self.0.file)),
            },
        };
        let env = vec![
            format!("STACK={}", record.stack),
            format!("PASSWORD={}", record.password),
            format!("NUMBER={}", record.number),
        ];
        let command = Command {
            what,
            text,
            password: record.password,
            env,
        };
        Ok(Some((command, data)))
    }

    /// Runs `command` in the container. The part's `turn` stays with a command that is not known to be gone.
    async fn run(
        &self,
        key: &Key,
        command: &Command,
        turn: &mut Option<Turn>,
    ) -> Result<(), Ended> {
        let Some(text) = command.text.clone() else {
            return Ok(());
        };
        let cut = |why: String| Ended::Cut(why);
        let inside = self
            .container(&key.container)
            .map_err(cut)?
            .sharing
            .inside
            .clone();
        let (env, limits) = (command.env.clone(), self.0.limits);
        let (tx, mut rx) = oneshot::channel();
        // A thread of its own: the runtime has four that may block, and this blocks for as long as a minute.
        std::thread::Builder::new()
            .name("share".into())
            .spawn(move || {
                let _ = tx.send(inside.run(&text, env, limits.command));
            })
            .map_err(|e| cut(e.to_string()))?;
        match tokio::time::timeout(limits.command + limits.gone, &mut rx).await {
            Ok(Ok(ended)) => ended,
            Ok(Err(_)) => Err(cut("it was cut off".into())),
            Err(_) => {
                let turn = turn.take();
                tokio::spawn(async move {
                    let _ = rx.await;
                    drop(turn);
                });
                Err(Ended::Late {
                    said: String::new(),
                })
            }
        }
    }

    /// Records how `command` ended, run when the container had `data`.
    fn ended(
        &self,
        key: &Key,
        command: &Command,
        data: &str,
        ended: Result<(), Ended>,
    ) -> Result<(), String> {
        let c = self.container(&key.container)?;
        let Err(how) = ended else {
            let id = random(8)?;
            let (input, kind) = match command.what {
                For::Setup => (
                    Input::SetupOk {
                        now: c.now(data),
                        id: &id,
                    },
                    Kind::ShareMade,
                ),
                For::Remove => (Input::RemoveOk, Kind::ShareRemoved),
            };
            self.0.store.change(|users| advance(users, key, input))?;
            self.tell(key, kind, String::new());
            return Ok(());
        };
        let said = match &how {
            Ended::Code { said, .. } | Ended::Late { said } => {
                words::last_words(said, &command.password, &c.sharing.shown)
            }
            Ended::Cut(_) => String::new(),
        };
        let of = Of {
            container: &key.container,
            stack: &key.stack,
            file: &self.0.file,
        };
        let why = words::failed(of, command.what, &how, &said, self.0.limits.command);
        // One that was cut off is no failure of the command's: it is due as it was.
        if !matches!(how, Ended::Cut(_)) {
            let recorded = self.0.store.change(|users| {
                advance(users, key, Input::Failed)?;
                if let Some(r) = find(users, key) {
                    r.why.clone_from(&why);
                }
                Ok(())
            });
            if let Err(e) = recorded {
                crate::say::say(format_args!("{e}"));
            }
            self.lane(&key.container, &key.stack)
                .failures
                .fetch_add(1, Ordering::SeqCst);
            self.tell(key, Kind::ShareFailed, why.clone());
        }
        Err(why)
    }

    /// Into the journal, and to whoever watches the container.
    fn tell(&self, key: &Key, kind: Kind, why: String) {
        if let Some(e) = self.engine() {
            let detail = if why.is_empty() {
                key.stack.clone()
            } else {
                format!("{}: {why}", key.stack)
            };
            e.event(Event::new(kind, &key.container).detail(detail));
            e.nudge();
        }
    }
}

/// How many commands for a part had failed at a moment ([`Parts::since`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Since(u64);

impl Container {
    fn now<'a>(&'a self, data: &'a str) -> Now<'a> {
        Now {
            data,
            setup: &self.setup,
        }
    }

    /// The data it has now.
    fn look(&self) -> Result<String, String> {
        let data = self.sharing.inside.data()?;
        *crate::lock(&self.data) = Some(data.clone());
        Ok(data)
    }

    fn told(&self, r: &Record, address: &str) -> ShareView {
        let part = Part {
            stack: &r.stack,
            password: &r.password,
            number: r.number,
        };
        ShareView {
            address: address.to_owned(),
            url: match &self.sharing.per_stack {
                Some(p) => p.url_at(address, &part),
                None => doze_config::url::at(&self.sharing.url, address),
            },
            made: match &r.phase {
                Phase::Made(m) if m.setup == self.setup => m.id.clone(),
                _ => String::new(),
            },
        }
    }
}

fn find<'u>(users: &'u mut Users, key: &Key) -> Option<&'u mut Record> {
    users
        .get_mut(&key.container)?
        .iter_mut()
        .find(|r| r.stack == key.stack)
}

/// The record of `key` after `input`: what is to be done, and the record as it is then.
fn advance(users: &mut Users, key: &Key, input: Input<'_>) -> Result<(Do, Option<Record>), String> {
    let found = find(users, key);
    let Some((next, what)) = step(found.as_ref().map(|r| &r.phase), input) else {
        return Err(format!(
            "{}'s part of the shared {} was changed by something else meanwhile",
            key.stack, key.container
        ));
    };
    match (found, next) {
        (Some(r), Some(phase)) => {
            if matches!(input, Input::SetupOk { .. } | Input::RemoveOk) {
                r.why.clear();
            }
            r.phase = phase;
            return Ok((what, Some(r.clone())));
        }
        (Some(_), None) => {
            if let Some(all) = users.get_mut(&key.container) {
                all.retain(|r| r.stack != key.stack);
            }
        }
        (None, _) => {}
    }
    Ok((what, None))
}

/// The print of a `setup`.
fn print(setup: &str) -> String {
    let mut hex = hex::encode(Sha256::digest(setup.as_bytes()));
    hex.truncate(16);
    hex
}

#[cfg(test)]
#[path = "parts_tests.rs"]
mod tests;
