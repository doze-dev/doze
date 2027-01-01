//! When a container of the stack is ready: the containers engine's to say, asked with `container.ready`. It probes from
//! inside the VM, while a published port on this machine accepts before the program does. An engine from before the op
//! says nothing, and the plan's own check decides ([`ContainerPlanner::ready_check`]).

use super::fresh_look::is_heard;
use super::main_port::{Decides, listens};
use super::no_port::{Shows, of_image};
use super::ready_words::without_command;
use super::{ContainerPlanner, engine};
use doze_containers_proto::control::{
    Answer, ContainerPhase, ContainerView, Op, ReadyAsk, ReadyProbe, ReadyState,
};
use doze_containers_proto::{ErrorCode, Fault};
use doze_engine::elsewhere::Pace;
use doze_engine::ready::{Late, NotReady, Readied, Readiness};
use doze_engine::stack::BoxFuture;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The first wait before the engine is asked again while the container's process has not begun (its VM may be
/// starting), doubled up to [`AGAIN_MAX`]. Once it runs the engine holds the answer back, and nothing is asked again.
const AGAIN: Duration = Duration::from_millis(5);
const AGAIN_MAX: Duration = Duration::from_millis(100);
/// The time the engine gives a container whose block names none.
pub(super) const ENGINES_OWN: Duration = Duration::from_secs(120);
/// How long past the container's own time an engine that settles nothing is waited for: its VM's start, and a restart.
const PATIENCE: Duration = Duration::from_secs(120);

/// How often it is seen which ports listen, while another than the main one does.
const LOOKS: Duration = Duration::from_millis(250);
/// The same where they are read in the container, and how long it goes on before that is said.
const LOOKS_INSIDE: Duration = Duration::from_secs(1);
const SAID_AFTER: Duration = Duration::from_secs(3);
/// How long it is tried to learn what listens from an engine that does not say, and a container that cannot be read.
const BLIND: Duration = Duration::from_secs(3);

/// How a first start is known to be over once one is ready.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Known {
    /// It is, or it was none.
    Yes,
    /// Its check says so alone: its port was shut for as long as it had.
    ByItsCheck,
    /// The same, and no port can tell.
    Unseen,
}

/// One wait for one start.
struct Wait {
    socket: PathBuf,
    name: String,
    /// Whether the block names a command as its check, which only the engine can run.
    exec: bool,
    /// How the block has it judged.
    judged: ReadyAsk,
    decides: Decides,
    /// On a first start: what has to show that it is over, beside what its check says (`first_port.rs`, `no_port.rs`).
    first: Option<Shows>,
    block: String,
    /// Told when its check has passed on a first start.
    began: Arc<super::first_run::Began>,
    /// When it began, in milliseconds since the Unix epoch: what ended before it is not this start's.
    since_ms: u64,
    until: Instant,
    /// How long that was from the beginning.
    patience: Duration,
    /// Set once nobody waits any more (the process ended, the start was given up).
    over: Arc<AtomicBool>,
}

/// Says a wait is over when its future goes.
struct Over(Arc<AtomicBool>);

impl Drop for Over {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

impl Readiness for ContainerPlanner {
    fn wait(&self) -> BoxFuture<'_, Result<Readied, NotReady>> {
        let over = Arc::new(AtomicBool::new(false));
        let patience = self.want.ready_timeout.unwrap_or(ENGINES_OWN) + PATIENCE;
        let mut wait = Wait {
            socket: self.socket.clone(),
            name: self.want.container.clone(),
            exec: self.want.ready.as_ref().is_some_and(|p| p.kind == "exec"),
            judged: self.want.judged(),
            decides: self.decides(),
            first: self.shows(),
            block: self.want.block.clone(),
            began: self.began.clone(),
            since_ms: now_ms(),
            until: Instant::now() + patience,
            patience,
            over: over.clone(),
        };
        let (me, want, nth) = (self.clone(), self.want.clone(), self.began.nth());
        let by_port = matches!(wait.first, Some(Shows::Port(_) | Shows::Image(_)));
        let first = matches!(wait.first, Some(Shows::Port(_)));
        let socket = wait.socket.clone();
        let slow = async move {
            tokio::join!(self.says_what_is_awaited(socket, first), async {
                if by_port {
                    self.opens().await;
                }
            })
        };
        Box::pin(async move {
            let _over = Over(over);
            let run = move || {
                me.notes_run(&wait.over, wait.until);
                let said = wait.finished().map_err(|e| match e {
                    NotReady::Late(why) => {
                        let why = without_command(&why, &want);
                        NotReady::Late(match super::awaited::instead(&wait.socket, &want) {
                            Some(at) => format!("{why}: {at}"),
                            None => why,
                        })
                    }
                    e => e,
                });
                match &said {
                    Ok((_, Known::Yes)) => me.is_ready_now(),
                    Ok((_, Known::ByItsCheck)) => me.is_awake_by_its_check(),
                    Ok((_, Known::Unseen)) => me.is_awake_unseen(),
                    Err(NotReady::Late(_) | NotReady::Timeout(_)) => me.is_late(),
                    Err(_) => {}
                }
                me.began.is_over(nth);
                said.map(|(said, _)| said)
            };
            let ends = doze_os::task::apart("wait", run);
            tokio::pin!(ends);
            let ended = tokio::select! {
                ended = &mut ends => ended,
                ((), ()) = slow => ends.await,
            };
            if matches!(ended, Ok(Ok(_))) {
                self.looks_on(nth);
            }
            ended.unwrap_or_else(|e| Err(NotReady::Broken(e)))
        })
    }

    fn at_work(&self) -> Option<String> {
        self.is_at_work()
    }

    fn no_more_at_work(&self) -> BoxFuture<'_, ()> {
        Box::pin(self.is_no_more_at_work())
    }

    /// The engine looks at a late container now and then, and its events say when a look passes, and whether the
    /// container is still at work meanwhile (`truth_run.rs` follows them). An engine that says nothing of readiness has
    /// it awake, which is all there is to know.
    ///
    /// A port beside the main one makes nothing ready here either. Once the main one listens the engine is asked as the
    /// block says again: it may still look for every port (`Wait::opened`), and would call the container late, and refuse
    /// it its sleep, for as long as one of the others is shut.
    fn late_now(&self, known: Option<Late>) -> BoxFuture<'_, Option<Late>> {
        let mut said = self.seen.subscribe();
        let (main, first) = (
            matches!(self.decides(), Decides::Port(_)),
            self.waits_for_port().filter(|_| self.port().is_some()),
        );
        let (me, nth) = (self.clone(), self.began.nth());
        let (socket, name, judged) = (
            self.socket.clone(),
            self.want.container.clone(),
            self.want.judged(),
        );
        Box::pin(async move {
            let news = |h: &super::truth::Heard| {
                let awake = h.seen == super::Seen::Awake && h.main_shut.is_none();
                awake || h.late.is_some() && h.late != known
            };
            let now = said.wait_for(news).await.map(|h| h.late.clone());
            match now {
                Ok(None) => {
                    let it = me.clone();
                    let ask = move || {
                        if main {
                            let _ = ask_again(&socket, name, judged);
                        }
                        it.passes_late();
                    };
                    let _ = doze_os::task::apart("ready", ask).await;
                    me.looks_on(nth);
                    None
                }
                Ok(late) => {
                    if first.is_some_and(|port| is_shut_alone(late.as_ref(), port)) {
                        // Its check passes by now. The engine says when the port listens once it judges it by that.
                        let every = every_port(&judged);
                        me.began.by_port.store(true, Ordering::Relaxed);
                        let ask = move || drop(ask_again(&socket, name, every));
                        let _ = doze_os::task::apart("ready", ask).await;
                    }
                    late
                }
                Err(_) => std::future::pending().await,
            }
        })
    }
}

/// Whether `late` is all about `port`, which does not listen ([`super::truth::Heard::after`]).
fn is_shut_alone(late: Option<&Late>, port: u16) -> bool {
    late.is_some_and(|l| l.why == super::truth::shut_said(port))
}

/// As `judged`, but by each of its ports.
fn every_port(judged: &ReadyAsk) -> ReadyAsk {
    ReadyAsk {
        probe: Some(ReadyProbe::Port.label()),
        ..judged.clone()
    }
}

/// Has the engine judge the container `name`, which is ready, by `judged` from here on.
fn ask_again(socket: &std::path::Path, name: String, judged: ReadyAsk) -> Result<(), String> {
    let ask = Op::ContainerReady {
        container: name,
        by: Some(judged),
    };
    let mut c = engine::connect(socket)?;
    let asked = c.call(ask);
    asked
        .map(drop)
        .map_err(|f| engine::said("waiting for it", &f))
}

impl ContainerPlanner {
    /// One that is awake and whose first start is not known to be over is looked at until it is.
    fn looks_on(&self, nth: u64) {
        if self.waits_for_port().is_some() || self.is_unseen() {
            doze_os::task::spawn(self.clone().port_opens_late(nth));
        }
    }

    /// Says once what a start that takes long waits for; on a first start once more when that is its port by then.
    async fn says_what_is_awaited(&self, socket: PathBuf, first: bool) {
        let mut last = String::new();
        loop {
            let what = super::awaited::watch(socket.clone(), self.want.clone(), Pace::USUAL).await;
            if what != last {
                crate::say::say(format_args!("{} is not ready yet: {what}", self.want.block));
            }
            if !first || !last.is_empty() && what != last {
                return;
            }
            last = what;
        }
    }
}

impl Wait {
    /// How the start ended, and how its first start is known to be over.
    /// Its port has as long as its check had, from when that passed, and so has the check when it is asked again.
    fn finished(&mut self) -> Result<(Readied, Known), NotReady> {
        let said = self.run()?;
        let first = match self.first.clone() {
            // Nothing was asked of it: its port carries UDP, or the engine cannot look.
            None if matches!(said, Readied::Running | Readied::Unsaid) => {
                return Ok((said, Known::Unseen));
            }
            None => return Ok((said, Known::Yes)),
            Some(Shows::Nothing) => return Ok((said, Known::Unseen)),
            Some(first) => first,
        };
        self.began.passes();
        self.until = Instant::now() + self.patience;
        if matches!(first, Shows::Image(_)) {
            self.until -= PATIENCE;
        }
        let over = loop {
            let open = match &first {
                Shows::Image(ports) => self.reached(ports),
                Shows::Port(port) => self.opened(*port),
                Shows::Nothing => break Known::Unseen,
            };
            match open {
                Ok(Ok(Readied::Unsaid)) => break Known::Unseen,
                Ok(Ok(_)) => break Known::Yes,
                Ok(Err(_)) => break Known::ByItsCheck,
                Err(_) if self.over.load(Ordering::Relaxed) || Instant::now() >= self.until => {
                    break Known::ByItsCheck;
                }
                // It ended, or the engine did not answer: that is found by asking again.
                Err(_) => {
                    self.run()?;
                    std::thread::sleep(LOOKS);
                }
            }
        };
        // Its check once more: what passed it before may have been the server that runs the scripts.
        self.until = Instant::now() + self.patience;
        Ok((self.run()?, over))
    }

    /// Waits until one of `ports`, which its image serves on, listens for others. The container publishes none of them, so the
    /// engine does not look for one: they are read in the container.
    fn reached(&self, ports: &[u16]) -> Result<Result<Readied, NotReady>, String> {
        let waits = format!("waiting for {} to listen", of_image(ports));
        let began = Instant::now();
        let mut said = false;
        while !self.over.load(Ordering::Relaxed) && Instant::now() < self.until {
            let v = engine::inspect(&mut engine::connect(&self.socket)?, &self.name)?;
            let Some(v) = v.filter(|v| v.phase == ContainerPhase::Running) else {
                return Err(waits);
            };
            match is_heard(&self.socket, &v, ports) {
                Some(true) => return Ok(Ok(Readied::Checked)),
                Some(false) => {}
                None if began.elapsed() >= BLIND => return Ok(Ok(Readied::Unsaid)),
                // It looks at them with a sample of what its containers use.
                None => drop(engine::usage(&self.socket)),
            }
            if !said && began.elapsed() >= SAID_AFTER {
                crate::say::say(format_args!("{} is not ready yet: {waits}", self.block));
                said = true;
            }
            std::thread::sleep(LOOKS_INSIDE);
        }
        Err(waits)
    }

    fn run(&self) -> Result<Readied, NotReady> {
        let mut again = AGAIN;
        loop {
            let why = match self.ask() {
                Ok(said) => return said,
                Err(why) => why,
            };
            if self.over.load(Ordering::Relaxed) {
                return Err(NotReady::Broken(why));
            }
            if Instant::now() >= self.until {
                return Err(self.given_up(why));
            }
            std::thread::sleep(again);
            again = (again * 2).min(AGAIN_MAX);
        }
    }

    /// The engine settled nothing in all this time. A container that runs is late, and left to run as any late one is.
    fn given_up(&self, why: String) -> NotReady {
        let runs = engine::look(&self.socket, &self.name).is_ok_and(|h| h.seen.up());
        if runs {
            NotReady::Late(format!("not ready in time: {why}"))
        } else {
            NotReady::Broken(why)
        }
    }

    /// Asks once: what the engine says, or why it is to be asked again.
    fn ask(&self) -> Result<Result<Readied, NotReady>, String> {
        let mut c = engine::connect(&self.socket)?;
        if self.decides == Decides::Running {
            let v = engine::inspect(&mut c, &self.name)?;
            if v.as_ref()
                .is_some_and(|v| v.phase == ContainerPhase::Running)
            {
                return Ok(Ok(Readied::Running));
            }
            return self.begins(v.as_ref(), "it does not run yet".into());
        }
        let fault = match c.call(self.op(&self.judged)) {
            Ok(Answer::Container(v)) => {
                let ready = v
                    .ready
                    .as_ref()
                    .is_some_and(|r| r.state == ReadyState::Ready);
                if let Some(port) = self.decides.shut(&v).filter(|_| ready) {
                    return self.opened(port);
                }
                return said(&v).ok_or_else(|| "the engine is still waiting for it".into());
            }
            Ok(_) => return Err("the engine answered container.ready with something else".into()),
            Err(f) => f,
        };
        if unknown_op(&fault) {
            return Ok(if self.exec {
                Err(NotReady::Broken(
                    "this containers engine cannot run `ready = exec(…)`: `doze containers install` brings a newer one".into(),
                ))
            } else {
                Ok(Readied::Unsaid)
            });
        }
        let why = engine::said("waiting for it", &fault);
        self.begins(engine::inspect(&mut c, &self.name)?.as_ref(), why)
    }

    fn op(&self, by: &ReadyAsk) -> Op {
        Op::ContainerReady {
            container: self.name.clone(),
            by: Some(by.clone()),
        }
    }

    /// Of one that is not up: over already, or not begun yet and to be asked again (`why`).
    fn begins(
        &self,
        v: Option<&ContainerView>,
        why: String,
    ) -> Result<Result<Readied, NotReady>, String> {
        match v.and_then(|v| self.ended(v)) {
            Some(how) => Ok(Err(NotReady::Broken(format!(
                "{how} while it was starting"
            )))),
            None => Err(why),
        }
    }

    /// Another port was first, and `port` decides: waits until it listens. Asked for every port, the engine looks at them
    /// until all listen, and says which do; then it is asked as before, so that the others hold nothing up. When it is late it stays asked for every port, so that it
    /// says what is missing, until the main one listens (`late_now`).
    fn opened(&self, port: u16) -> Result<Result<Readied, NotReady>, String> {
        let every = every_port(&self.judged);
        let waits = format!("waiting for port {port} to listen");
        while !self.over.load(Ordering::Relaxed) && Instant::now() < self.until {
            let next = Instant::now() + LOOKS;
            let mut c = engine::connect(&self.socket)?;
            // It answers only when all of them listen, or none did in time.
            c.give_up_at(next);
            let v = match c.call(self.op(&every)) {
                // Settled, and not a word on what listens: this engine cannot say.
                Ok(Answer::Container(v)) if v.listening.is_none() && said(&v).is_some() => {
                    return Ok(Ok(Readied::Unsaid));
                }
                Ok(Answer::Container(v)) => Some(*v),
                _ => engine::inspect(&mut engine::connect(&self.socket)?, &self.name)?,
            };
            let Some(v) = v.filter(|v| v.phase == ContainerPhase::Running) else {
                return Err(waits);
            };
            if listens(&v, port) {
                ask_again(&self.socket, self.name.clone(), self.judged.clone())?;
                return Ok(Ok(Readied::Checked));
            }
            if let Some(Err(late)) = said(&v) {
                return Ok(Err(late));
            }
            // An answer that settles nothing may come at once.
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        Err(waits)
    }

    /// How the run that was waited for was ended by someone: it ended after this wait began, whenever it had begun (one
    /// taken up while it runs began before). One that ends by itself ends its process here too, which is seen there
    /// with its last words.
    fn ended(&self, v: &ContainerView) -> Option<String> {
        if v.phase == ContainerPhase::Asleep {
            let slept = v.slept_at_ms >= Some(self.since_ms);
            return slept.then(|| "put to sleep".into());
        }
        let by = v.stopped_by.as_ref()?;
        let here = v.finished_ms.max(v.started_ms) >= Some(self.since_ms);
        here.then(|| format!("stopped by {by}"))
    }
}

/// What a view says once it is settled; `None` while it is not (another run than the one waited for may have begun).
fn said(v: &ContainerView) -> Option<Result<Readied, NotReady>> {
    let Some(r) = &v.ready else {
        return Some(Ok(Readied::Unsaid));
    };
    match r.state {
        ReadyState::Starting => None,
        ReadyState::NotReady => Some(Err(NotReady::Late(
            r.why.clone().unwrap_or_else(|| "not ready in time".into()),
        ))),
        ReadyState::Ready if r.probe == "running" => Some(Ok(Readied::Running)),
        ReadyState::Ready => Some(Ok(Readied::Checked)),
    }
}

/// An engine's refusal of `container.ready` as an op it cannot read (one from before it).
fn unknown_op(f: &Fault) -> bool {
    f.code == ErrorCode::Invalid && f.message.contains("container.ready")
}

pub(super) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| u64::try_from(d.as_millis()).ok())
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "ready_tests.rs"]
mod tests;
