//! doze's own daemon for the containers projects share, as another stack's daemon reaches it: found where
//! `doze_projects::shared` says, and started when it is not there. Several stacks may need it in the same instant, so
//! it is started under its stack lock, as `doze up` starts any stack's daemon, and whoever comes second finds it running.

use crate::ctl::{self, NotUp, RunDir, StackLock, Start};
use crate::{LockHolder, lock_holder};
use doze_config::SharedSettings;
use doze_control::skew::replaces;
use doze_control::{
    Build, Client, Connection, Error, Frame, InstanceView, Op, Request, ShareAnswer, ShareAsk,
    ShareProject, Subscription, Topic, codec, fault,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::Notify;

/// How long one waits for another that is starting it, or for one that is stopping to be gone: past what either takes
/// when all is well (a whole stop is 130 s at most).
const TURN: Duration = Duration::from_secs(180);
/// How often a wait is said: whoever starts this stack's daemon takes one that writes nothing for 10 s for hung.
const SAY_EVERY: Duration = Duration::from_secs(3);
const LOOK_EVERY: Duration = Duration::from_millis(50);
/// How long a check waits for one that starts or ends: it may be stopping what a killed one left (15 s).
const CHECK_WAIT: Duration = Duration::from_secs(20);
/// How often one that says nothing is greeted before that is the answer. A greeting waits five seconds.
const GREETINGS: u32 = 2;
/// How long that is the answer for a check that comes next, so a project with several shared containers does not wait for the
/// same silence for each. Whoever needs one greets it for itself, whatever another waited.
const SILENT_FOR: Duration = Duration::from_secs(20);
/// How often a daemon that went away between being found and being asked is looked for again.
const TRIES: u32 = 3;
/// How long after an orderly stop another daemon in its place is looked for each second: a newer doze starts its own at
/// once.
const NEXT_ONE: Duration = Duration::from_secs(60);
/// And how often from then on, for as long as it takes: another project may start it hours later, and what was stopped here
/// is woken then. A look is one connect that fails, so this is two wakeups a minute, of a daemon whose shared containers
/// are all off. Nobody waits for it with a request: whoever needs one starts that daemon and is not made to wait.
const LATER: Duration = Duration::from_secs(30);

/// Where it is, and which doze starts it.
#[derive(Debug, Clone)]
pub(crate) struct Hidden {
    exe: PathBuf,
    /// This doze.
    own: Build,
    /// The doze home it is of.
    home: PathBuf,
    config: PathBuf,
    data: PathBuf,
    run: RunDir,
    /// Told each time something here reached it.
    reached: Arc<Notify>,
    /// An older one said that it ends for this doze. Nothing here asks a second time: were the program at `exe` the
    /// older doze, each would end the one before it for ever.
    took_over: Arc<AtomicBool>,
    /// When it last let somebody wait in vain, and what that one was told.
    silent: Arc<Mutex<Option<(Instant, String)>>>,
}

/// What there is of it when nobody answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Left {
    /// It runs, starts, or is still stopping.
    Running,
    /// It took its pid file with it, as the end of an orderly stop.
    Stopped,
    /// It left its pid file: it did not get to stop.
    Crashed,
}

impl Hidden {
    /// The one of the doze home `home`, started as `exe` by the doze `version`. The one place that says where it is.
    pub(crate) fn of(home: &Path, exe: PathBuf, version: &str) -> Hidden {
        let data = doze_projects::shared::key(home).dir().to_path_buf();
        Hidden {
            exe,
            own: Build {
                version: version.to_owned(),
                protocol: doze_module_proto::version::CURRENT.major,
                commit: String::new(),
            },
            home: home.to_path_buf(),
            config: doze_projects::shared::config(home),
            run: RunDir::of(&data),
            data,
            reached: Arc::default(),
            took_over: Arc::default(),
            silent: Arc::default(),
        }
    }

    /// A connection to it, started first when it is not there. Blocks.
    pub(crate) fn connect(&self) -> Result<Connection, String> {
        let mut last = String::new();
        let mut greetings = GREETINGS;
        for _ in 0..TRIES {
            match self.up() {
                Ok(()) => {}
                Err(NotUp::Stopped(why)) => {
                    last = why;
                    continue;
                }
                Err(NotUp::Failed(why)) => return Err(why),
            }
            match Client::socket(self.run.socket()).named("stack").dial() {
                Ok(c) if self.replaced(&c) => "it is ending".clone_into(&mut last),
                Ok(c) => {
                    self.reached.notify_one();
                    self.said_silent(None);
                    return Ok(c);
                }
                Err(Error::NoHello(why)) => {
                    // Whoever waits for the start of this stack's daemon reads it in the log, and waits on.
                    say(&format!("{} does not answer yet: {why}", self.who()));
                    greetings = greetings.saturating_sub(1);
                    last = self.silent(&why);
                    if greetings == 0 {
                        self.said_silent(Some(&last));
                        return Err(last);
                    }
                    continue;
                }
                Err(e) if gone(&e) || leaving(&e) => last = e.to_string(),
                Err(e) => return Err(e.to_string()),
            }
            std::thread::sleep(LOOK_EVERY);
        }
        Err(format!(
            "doze's daemon for shared containers keeps going away: {last}"
        ))
    }

    /// `share.join` with what `ask` says, asked of the next daemon when the one that was asked is ending or gone. Blocks.
    pub(crate) fn join(&self, ask: &ShareAsk) -> Result<ShareAnswer, String> {
        self.join_saying(ask, say)
    }

    /// The same, each line of the wait given to `says`. It answers when a container that changes was stopped, which takes as
    /// long as that one has to end, and its image fetched.
    fn join_saying(
        &self,
        ask: &ShareAsk,
        says: impl Fn(&str) + Send + Sync,
    ) -> Result<ShareAnswer, String> {
        let waits = format!(
            "waiting for the shared {}: the daemon that runs it is making it ready for this project",
            ask.name
        );
        let ask = ShareAsk {
            opens_engine: self.opens_engine(),
            ..ask.clone()
        };
        let waits = || self.on_its_way(&ask.name).unwrap_or_else(|| waits.clone());
        self.ask(true, |c| {
            aloud(&waits, &says, || c.share_ask(Op::ShareJoin, ask.clone()))
        })
        .map_err(|e| said(&e))
    }

    /// Whether this process may open the socket of the containers engine that daemon uses.
    pub(super) fn opens_engine(&self) -> bool {
        super::login::opens_engine(&self.home)
    }

    /// `share.keep`: `project` uses `names` and no other, asked as [`Hidden::join`]. Blocks.
    pub(super) fn keep(&self, project: &ShareProject, names: &[String]) -> Result<(), String> {
        let waits = "waiting for the daemon that runs them to hear which ones this project uses";
        self.ask(true, |c| {
            aloud(&|| waits.to_owned(), &say, || {
                c.share_keep(project.clone(), names.to_vec())
            })
        })
        .map_err(|e| said(&e))
    }

    /// How far the image is that is on its way for the container `name`. Blocks.
    fn on_its_way(&self, name: &str) -> Option<String> {
        let all = self.there().ok()?.snapshot().ok()?;
        let its = all.instances.into_iter().find(|v| v.name == name)?;
        Some(format!("for the shared {name}: {}", its.pulling?.said))
    }

    /// See [`ask_daemon`].
    fn ask<T>(
        &self,
        twice: bool,
        mut ask: impl FnMut(&Connection) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut again = Again::new(twice);
        loop {
            let e = match ask(&self.connect().map_err(Error::Refused)?) {
                Ok(answer) => return Ok(answer),
                Err(e) => e,
            };
            let Some(wait) = again.after(&e) else {
                return Err(e);
            };
            std::thread::sleep(wait);
        }
    }

    /// What `share.join` would answer to `ask`, whose settings are `settings`, with nothing changed: the daemon that is
    /// there says it, or its record does when there is none, and none is started for it. Blocks.
    pub(crate) fn check(
        &self,
        ask: &ShareAsk,
        settings: &SharedSettings,
    ) -> Result<ShareAnswer, String> {
        let ask = ShareAsk {
            check: true,
            ..ask.clone()
        };
        let until = Instant::now() + CHECK_WAIT;
        loop {
            let there = match self.was_silent() {
                Some(why) => Err(why),
                None => self.there(),
            };
            let e = match there {
                Ok(c) => match c.share_ask(Op::ShareJoin, ask.clone()) {
                    Err(e) if gone(&e) || leaving(&e) => said(&e),
                    answer => return answer.map_err(|e| said(&e)),
                },
                Err(why) => why,
            };
            let on_disk = super::judge_on_disk(&self.home, &ask.project, &ask.name, Some(settings));
            if let Some(judged) = on_disk {
                return judged.map_err(|e| said(&e));
            }
            // It has a socket and says nothing: that was waited for.
            if let Some(why) = self.was_silent() {
                return Err(why);
            }
            // One is starting or ending: it has the lock and no socket.
            if Instant::now() > until {
                return Err(format!(
                    "the daemon for shared containers does not answer: {e}"
                ));
            }
            std::thread::sleep(LOOK_EVERY);
        }
    }

    /// A connection to it, when it is there. Blocks.
    pub(super) fn there(&self) -> Result<Connection, String> {
        if !ctl::running(&self.run) {
            return Err("it is not running".into());
        }
        let c = Client::socket(self.run.socket()).named("stack").dial();
        c.map_err(|e| match e {
            Error::NoHello(why) => {
                let why = self.silent(&why);
                self.said_silent(Some(&why));
                why
            }
            e => e.to_string(),
        })
    }

    /// Of a check. What whoever waited in vain for it a moment ago was told.
    fn was_silent(&self) -> Option<String> {
        let last = self.silent.lock().unwrap_or_else(PoisonError::into_inner);
        let (at, why) = last.as_ref()?;
        (at.elapsed() < SILENT_FOR).then(|| why.clone())
    }

    fn said_silent(&self, why: Option<&str>) {
        *self.silent.lock().unwrap_or_else(PoisonError::into_inner) =
            why.map(|why| (Instant::now(), why.to_owned()));
    }

    /// The process that has its lock, where that says who it is.
    fn pid(&self) -> Option<u32> {
        match lock_holder(&self.data) {
            LockHolder::Named { pid, .. } => Some(pid),
            _ => None,
        }
    }

    fn who(&self) -> String {
        let pid = self.pid().map(|pid| format!(" (pid {pid})"));
        format!(
            "doze's daemon for shared containers{}",
            pid.unwrap_or_default()
        )
    }

    /// It took the connection and said nothing: `why`, for a person. `doze down` ends the project's own daemon and never this
    /// one, so the way out is its pid.
    fn silent(&self, why: &str) -> String {
        let ends = |pid: u32| {
            let first = match doze_os::identity::stopped(pid) {
                true => format!("It is suspended: kill -CONT {pid} lets it go on. Or else"),
                false => "Try again in a moment; if it stays so,".to_owned(),
            };
            format!(
                "{first} kill -9 {pid} ends it: its containers run on, and it starts again when a project needs it"
            )
        };
        let way = self
            .pid()
            .map_or_else(|| "Try again in a moment".to_owned(), ends);
        format!("{} runs but does not answer: {why}. {way}", self.who())
    }

    /// The daemon at `c` is an older doze's and ends to make room, as nobody uses it. In use, or too old to know the
    /// question, it runs on and is used as it is.
    fn replaced(&self, c: &Connection) -> bool {
        let older = c.daemon().is_some_and(|d| replaces(&self.own, d));
        if !older || self.took_over.load(Ordering::SeqCst) || c.share_stop(&self.own).is_err() {
            return false;
        }
        self.took_over.store(true, Ordering::SeqCst);
        say("an older doze ran them; this one takes over");
        true
    }

    /// Until something here reached it, now or since this was last asked, or another daemon took the place of the one
    /// that was stopped.
    pub(super) async fn needed(&self) {
        let successor = async {
            let from = tokio::time::Instant::now();
            while !ctl::running(&self.run) {
                let soon = from.elapsed() < NEXT_ONE;
                tokio::time::sleep(if soon { Duration::from_secs(1) } else { LATER }).await;
            }
        };
        tokio::select! {
            () = self.reached.notified() => {}
            () = successor => {}
        }
    }

    /// Follows its instances for `project`, starting nothing, until the connection ends: `hear` is given each that it says
    /// something of. A read that is parked, and no thread.
    pub(super) async fn follow(
        &self,
        project: &ShareProject,
        mut hear: impl FnMut(&[InstanceView]) + Send,
    ) -> std::io::Result<()> {
        let (mut from, mut to) = doze_os::local_async::connect(&self.run.socket()).await?;
        let stream = Subscription {
            topics: vec![Topic::Instances],
            project: Some(project.clone()),
            ..Subscription::default()
        };
        let stream = Request {
            id: 1,
            ..Request::subscribe(&stream)
        };
        for asked in [Request::hello("stack"), stream] {
            let line = codec::encode(&asked).map_err(std::io::Error::other)?;
            to.write_all(&line).await?;
        }
        let mut frames = codec::Decoder::new();
        let mut read = vec![0u8; 8192];
        loop {
            let n = from.read(&mut read).await?;
            if n == 0 {
                return Ok(());
            }
            frames.push(read.get(..n).unwrap_or_default());
            loop {
                match frames.next_frame::<Frame>() {
                    Ok(Some(frame)) if frame.topic == Topic::Instances.as_str() => {
                        hear(&frame.instances);
                    }
                    // Its hello.
                    Ok(Some(_)) => {}
                    Ok(None) => break,
                    // A frame of a newer doze that this one cannot read; the next may be one it can.
                    Err(codec::CodecError::Json(_)) => {}
                    Err(e) => return Err(std::io::Error::other(e)),
                }
            }
        }
    }

    /// It takes questions.
    pub(super) fn serves(&self) -> bool {
        ctl::running(&self.run)
    }

    /// What there is of it now that nobody answers.
    pub(super) fn left(&self) -> Left {
        if lock_holder(&self.data) != LockHolder::Nobody {
            Left::Running
        } else if self.run.pid_file().exists() {
            Left::Crashed
        } else {
            Left::Stopped
        }
    }

    /// It serves: found, waited for while another starts it, or started here.
    fn up(&self) -> Result<(), NotUp> {
        if ctl::running(&self.run) {
            return Ok(());
        }
        let mut turn = Turn::new();
        let _ours = loop {
            let taken = StackLock::try_take(&self.run)
                .map_err(|e| format!("{}: {e}", self.run.path().display()))?;
            if let Some(lock) = taken {
                break lock;
            }
            turn.wait("another project is starting the shared containers")?;
            if ctl::running(&self.run) {
                return Ok(());
            }
        };
        // Started by whoever had the lock; or an earlier one still puts its containers to sleep, and a new one started
        // now would only be told that.
        while lock_holder(&self.data) != LockHolder::Nobody {
            if ctl::running(&self.run) {
                return Ok(());
            }
            turn.wait("the shared containers are being stopped")?;
        }
        let start = Start {
            exe: &self.exe,
            config: &self.config,
            vars: &[],
            asleep: crate::asleep::is(),
            in_its_place: false,
        };
        ctl::start_apart(&self.run, &start, &self.home, &mut |line| say(line))
            .map(drop)
            .map_err(|e| match e {
                NotUp::Failed(e) => {
                    format!("doze's daemon for shared containers did not start: {e}").into()
                }
                stopped @ NotUp::Stopped(_) => stopped,
            })
    }
}

/// Asks doze's daemon for shared containers, the one of the doze home `home`. It is found, waited for while another
/// process starts or stops it, or started here as `exe`, a doze of `version`. Blocks, for minutes at worst.
///
/// `ask` is called again, with the next daemon, when the one it had ended before it began what it was asked
/// ([`Error::not_begun`]): one that ends in order always says so. It is called once more too when the connection broke with
/// `twice`, which is for what may be done two times over: a daemon that is killed does not say whether it did it.
///
/// # Errors
/// What `ask` returned; or [`Error::Refused`] with the reason, for a person, when no daemon could be had.
pub fn ask_daemon<T>(
    home: &Path,
    exe: PathBuf,
    version: &str,
    twice: bool,
    ask: impl FnMut(&Connection) -> Result<T, Error>,
) -> Result<T, Error> {
    Hidden::of(home, exe, version).ask(twice, ask)
}

/// Whether what was asked is to be asked once more, of the daemon that is there next.
#[derive(Debug)]
pub(super) struct Again {
    since: Instant,
    /// A connection that was cut is a reason, once.
    cut: bool,
}

impl Again {
    /// `twice`: it is safe to ask what may have been done already.
    pub(super) fn new(twice: bool) -> Again {
        Again {
            since: Instant::now(),
            cut: twice,
        }
    }

    /// `Some`: after so long, ask again. A daemon that leaves did nothing of what it was asked, and is gone in a while.
    pub(super) fn after(&mut self, e: &Error) -> Option<Duration> {
        let again = (e.not_begun() && self.since.elapsed() < TURN)
            || (gone(e) && std::mem::take(&mut self.cut));
        again.then_some(LOOK_EVERY)
    }
}

pub(super) fn leaving(e: &Error) -> bool {
    matches!(e, Error::Daemon { code, .. } if code == fault::LEAVING)
}

/// `e` for a person.
pub(super) fn said(e: &Error) -> String {
    match leaving(e) {
        true => format!(
            "an older doze that ran the shared containers has not stopped within {TURN:?}. Try again in a moment"
        ),
        false => e.to_string(),
    }
}

/// Whether `e` says that the daemon is not there any more, rather than what it answered.
pub(super) fn gone(e: &Error) -> bool {
    matches!(
        e,
        Error::Connect(_) | Error::Io(_) | Error::NoHello(_) | Error::NotSent(_) | Error::Closed(_)
    )
}

pub(super) fn say(line: &str) {
    crate::say::say(format_args!("shared containers: {line}"));
}

/// A bounded wait that says what it is for.
struct Turn {
    since: Instant,
    said: Option<Instant>,
}

impl Turn {
    fn new() -> Turn {
        Turn {
            since: Instant::now(),
            said: None,
        }
    }

    fn wait(&mut self, why: &str) -> Result<(), String> {
        if self.since.elapsed() >= TURN {
            return Err(format!("{why}, and it took longer than {TURN:?}"));
        }
        if self.said.is_none_or(|t| t.elapsed() >= SAY_EVERY) {
            self.said = Some(Instant::now());
            say(why);
        }
        std::thread::sleep(LOOK_EVERY);
        Ok(())
    }
}

/// What `ask` answers, with what `waits` then says given to `says` every [`SAY_EVERY`] until it does.
fn aloud<T>(
    waits: &(impl Fn() -> String + Sync),
    says: &(impl Fn(&str) + Sync),
    ask: impl FnOnce() -> T,
) -> T {
    let (answered, over) = std::sync::mpsc::channel::<()>();
    std::thread::scope(|s| {
        s.spawn(move || {
            while over.recv_timeout(SAY_EVERY) == Err(RecvTimeoutError::Timeout) {
                says(&waits());
            }
        });
        let answer = ask();
        drop(answered);
        answer
    })
}

/// `f` on a thread of its own: it may wait minutes for another process, and the daemon has four threads for blocking
/// work in all. It runs on when nobody waits any more.
pub(super) async fn apart<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("doze-shared".into())
        .spawn(move || drop(tx.send(f())))
        .map_err(|e| format!("a thread to ask on: {e}"))?;
    rx.await
        .unwrap_or_else(|_| Err("the thread that asked ended".into()))
}

#[cfg(all(test, unix))]
#[path = "hidden_tests.rs"]
mod tests;
