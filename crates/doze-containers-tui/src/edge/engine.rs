//! The engine's side of the edge: the two streams, and what the model asks for. Each connection is its own
//! (a stream holds its connection until it ends). Reading (`engine.status`, the lists, the streams) wakes nothing;
//! `engine.wake` and `container.start` are sent only for the [`Cmd`]s a key made.

use super::inbox::Outbox;
use super::logs::Reading;
use super::{Options, Stacks};
use crate::msg::{Address, Cmd, Msg};
use doze_containers_client::control::{Answer, Op};
use doze_containers_client::{Client, ErrorCode};
use doze_containers_view::Container;
use doze_containers_view::fold::Snapshot;
use doze_containers_view::stack::{Routed, StackVerb};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Who this client is in the engine's log.
const WHO: &str = "top";
/// Milliseconds between samples of the running containers.
const STATS_MS: u32 = 2000;
/// Milliseconds the containers stand still before the stacks' daemons are asked about them, and until they are once more.
const TELL_MS: u64 = 100;
const TELL_AGAIN_MS: u64 = 2000;

/// What every thread needs to reach the engine and the loop.
#[derive(Debug, Clone)]
pub(super) struct Reach {
    socket: PathBuf,
    /// The engine's own log.
    log: PathBuf,
    version: String,
    inv: doze_containers_view::Invocation,
    stacks: Stacks,
    pub(super) tx: Outbox,
    /// Which connection the streams belong to: a reconnect moves it on, and the old streams' threads end.
    round: Arc<AtomicU64>,
    /// How many times [`Cmd::Tell`] was asked: only the last one asks the stacks' daemons.
    tells: Arc<AtomicU64>,
    /// The connection that `engine.status` is asked on, kept between two questions; held while one waits.
    status: Arc<Mutex<Option<Client>>>,
}

/// How long the engine may take to say that it is there: one that takes the call and never does is stopped or stuck, and
/// a thread that waited for it would wait for ever.
const HELLO: Duration = Duration::from_secs(10);

impl Reach {
    pub(super) fn connect(&self) -> Result<Client, String> {
        Client::greeted_within(&self.socket, WHO, &self.version, HELLO).map_err(|e| e.to_string())
    }

    /// Asks `engine.status`: for the step of a wake, or (`knock`) only whether the engine is there. One at a time: a
    /// second one would learn nothing that the first does not.
    fn status(&self, knock: bool) {
        let Ok(mut kept) = self.status.try_lock() else {
            return;
        };
        let answer = |a| match a {
            _ if knock => Msg::Answered,
            Answer::Engine(e) => Msg::Status(e),
            _ => Msg::Answered,
        };
        // The connection of the question before may be of an engine that has gone since: then a new one is asked.
        if let Some(Ok(a)) = kept.as_mut().map(|c| c.call(Op::EngineStatus)) {
            let _ = self.tx.send(answer(a));
            return;
        }
        *kept = None;
        let asked = self.connect().and_then(|mut c| {
            let a = c.call(Op::EngineStatus).map_err(|f| f.message)?;
            Ok((c, a))
        });
        let msg = match asked {
            Ok((c, a)) => {
                *kept = Some(c);
                answer(a)
            }
            // The streams know whether it has gone; one that says nothing is asked again after a while.
            Err(_) if knock => return,
            Err(why) => Msg::Lost(why),
        };
        let _ = self.tx.send(msg);
    }

    fn current(&self, round: u64) -> bool {
        self.round.load(Ordering::Relaxed) == round
    }

    /// The `events` stream, the stock's with it, from where the model left (`next`, the event it expects) or from
    /// the engine read whole (`Msg::Snapshot`) when it has nothing yet or the engine no longer holds that far back
    /// (`Client::follow`), until it ends: the end is what tells the loop the engine has gone.
    fn events(&self, (round, patient): (u64, bool), next: Option<u64>) {
        let ended = self.greet(patient).and_then(|mut c| {
            if next.is_some() {
                let _ = self.tx.send(Msg::Resumed);
            }
            let read = |c: &mut Client| {
                let s = Snapshot::read(|op| c.call(op))?;
                let since = s.engine.seq;
                let _ = self.tx.send(Msg::Snapshot(Box::new(s)));
                Ok(since)
            };
            c.follow(next, read, |e| {
                self.current(round) && self.tx.send(Msg::Event(e)).is_ok()
            })
            .map_err(|f| f.message)
        });
        if self.current(round) {
            let why = ended
                .err()
                .unwrap_or_else(|| "the engine closed the stream".into());
            let _ = self.tx.send(Msg::Lost(why));
        }
    }

    /// The `stats` stream: samples while the VM is awake, nothing while it sleeps; it keeps nothing up.
    fn stats(&self, (round, patient): (u64, bool)) {
        while self.current(round) {
            if let Ok(mut c) = self.greet(patient) {
                let _ = c.stats(Some(STATS_MS), |at_ms, sample| {
                    self.current(round) && self.tx.send(Msg::Sampled { at_ms, sample }).is_ok()
                });
                return;
            }
            std::thread::sleep(HELLO / 10);
        }
    }

    /// A connection for a stream. `patient`: the view has just opened, and says itself for how long nothing has
    /// answered; otherwise it is tried again and again, and no try may stay behind.
    fn greet(&self, patient: bool) -> Result<Client, String> {
        match patient {
            true => Client::connect_as(&self.socket, WHO, &self.version).map_err(|e| e.to_string()),
            false => self.connect(),
        }
    }

    /// Asks the stacks' daemons what they say of their containers, once the containers stand still: many move at once when
    /// a stack comes up. And once more a little later, for a daemon that was starting or ending.
    fn tell(&self) {
        let mine = self.tells.fetch_add(1, Ordering::Relaxed) + 1;
        for wait in [TELL_MS, TELL_AGAIN_MS] {
            std::thread::sleep(Duration::from_millis(wait));
            if self.tells.load(Ordering::Relaxed) != mine {
                return;
            }
            let Ok(mut all) = self.containers() else {
                return;
            };
            (self.stacks.tell)(&mut all);
            let told = all.iter().map(|c| (c.id.clone(), c.told)).collect();
            let _ = self.tx.send(Msg::Told(told));
        }
    }

    /// Every container, as the engine lists them.
    fn containers(&self) -> Result<Vec<Container>, String> {
        let list = self.connect()?.call(Op::ContainerList);
        match list.map_err(|f| f.message)? {
            Answer::Containers(all) => Ok(Container::all(all)),
            _ => Ok(Vec::new()),
        }
    }

    fn streams(&self, next: Option<u64>, patient: bool) {
        let round = (self.round.fetch_add(1, Ordering::Relaxed) + 1, patient);
        let (a, b) = (self.clone(), self.clone());
        std::thread::spawn(move || a.events(round, next));
        std::thread::spawn(move || b.stats(round));
    }
}

/// Opens a web container's address with the system's opener; for anything else, the words that say how to connect.
fn open(a: &Address) -> Result<Option<String>, String> {
    if !a.at.web {
        let how = a
            .connect
            .as_deref()
            .map_or_else(|| a.at.shown.clone(), str::to_owned);
        return Ok(Some(format!(
            "{} is not a web server · connect: {how}",
            a.container
        )));
    }
    let url = &a.at.copy;
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| None)
        .map_err(|e| format!("{opener} could not be run: {e}"))
}

/// What a command needs that is not the worker's own connection: a stream, a file, or a thread of its own to wait
/// for the engine on.
fn hand_off(reach: &Reach, reading: &Reading, cmd: &Cmd, under_way: &Arc<()>) {
    // On a thread of its own, counted until it is over.
    let apart = |act: fn(&Reach, &Cmd)| {
        let (reach, cmd, under_way) = (reach.clone(), cmd.clone(), Arc::clone(under_way));
        std::thread::spawn(move || {
            act(&reach, &cmd);
            drop(under_way);
        });
    };
    match cmd {
        Cmd::Logs { id, framed } => reading.start(reach, id.clone(), *framed),
        Cmd::Why { id, framed } => super::logs::why(reach, id.clone(), *framed),
        Cmd::GroupLogs(members) => reading.start_all(reach, members),
        Cmd::LogsAlso { id, framed } => reading.also(reach, id.clone(), *framed),
        Cmd::LogsStop => reading.stop(),
        Cmd::ReadFile(path) => super::files::read_host(reach, path.clone()),
        Cmd::Together(cmds) => {
            for cmd in cmds {
                hand_off(reach, reading, cmd, under_way);
            }
        }
        Cmd::Files { id, path } => super::files::list(reach, id.clone(), path.clone()),
        Cmd::Preview { id, path } => super::files::preview(reach, id.clone(), path.clone()),
        Cmd::SaveFile { .. } => apart(super::files::save_file),
        Cmd::SaveLog { file, lines } => {
            let _ = reach.tx.send(super::logs::save(file, lines));
        }
        Cmd::Open(a) => match open(a) {
            Ok(None) => {}
            Ok(Some(said)) => {
                let _ = reach.tx.send(Msg::Said(said));
            }
            Err(why) => {
                let _ = reach.tx.send(Msg::Refused(why));
            }
        },
        Cmd::EngineLog => reading.engine_log(reach, reach.log.clone()),
        // These wait for the engine (a wake takes as long as it takes): each on a thread of its own, so the
        // step can be read meanwhile. What they did arrives as events; only a refusal is said.
        Cmd::Each(_)
        | Cmd::WakeEngine
        | Cmd::Start(_)
        | Cmd::Stop(_)
        | Cmd::Sleep(_)
        | Cmd::KeepWarm(_)
        | Cmd::ReadSettings
        | Cmd::Configure(_)
        | Cmd::Restart { .. }
        | Cmd::TurnOff { .. }
        | Cmd::TurnOn { .. }
        | Cmd::Remove { .. }
        | Cmd::SleepEngine { .. } => apart(Reach::act),
        // A removal may wait for the engine to wake: on a thread of its own too.
        Cmd::RemoveImage(_) | Cmd::RemoveVolume(_) | Cmd::Clean { .. } => apart(Reach::change),
        Cmd::Volumes => {
            let reach = reach.clone();
            std::thread::spawn(move || {
                let list = reach.connect().map(|mut c| c.call(Op::VolumeList));
                if let Ok(Ok(Answer::Volumes(all))) = list {
                    let _ = reach.tx.send(Msg::Volumes(all));
                }
            });
        }
        Cmd::Tell => {
            let reach = reach.clone();
            std::thread::spawn(move || reach.tell());
        }
        // A new connection reads what the engine keeps once more, and follows it from there.
        Cmd::Reconnect(next) => reach.streams(*next, false),
        Cmd::Status => apart(|reach, _| reach.status(false)),
        Cmd::Knock => apart(|reach, _| reach.status(true)),
        // The loop copies and hands the terminal over itself (it owns the terminal).
        Cmd::Copy(_) | Cmd::Shell(_) => {}
    }
}

/// The thread that hands on what the model asks. Nothing waits on it: what comes after would wait too.
fn work(reach: &Reach, asked: &mpsc::Receiver<(Cmd, Arc<()>)>) {
    let reading = Reading::default();
    for (cmd, under_way) in asked {
        hand_off(reach, &reading, &cmd, &under_way);
    }
}

/// Asks a stack's daemon what a key asked of one of its containers. Turning one on wakes it too; a sleep is left
/// as a sleep.
fn turn(stacks: &Stacks, ask: &Routed) -> Result<(), String> {
    (stacks.ask)(ask)?;
    if ask.verb != StackVerb::On {
        return Ok(());
    }
    let wake = Routed {
        verb: StackVerb::Wake,
        ..ask.clone()
    };
    (stacks.ask)(&wake)
}

/// A stack's container's restart: its stack turns it off, then on and awake. One it would not turn off is left.
fn turn_over(
    stacks: &Stacks,
    (off, on): (&Routed, &Routed),
    stopped: impl FnOnce(),
) -> Result<(), String> {
    let done = (stacks.ask)(off);
    stopped();
    done.and_then(|()| turn(stacks, on))
}

impl Reach {
    pub(super) fn turn(&self, ask: &Routed) -> Result<(), String> {
        turn(&self.stacks, ask)
    }

    /// What is a stack's to do is asked of its daemon. Whether `cmd` was such a thing.
    fn ask_stack(&self, cmd: &Cmd) -> bool {
        let done = match cmd {
            Cmd::TurnOff { id, ask } => {
                let done = (self.stacks.ask)(ask);
                let _ = self.tx.send(Msg::StopAnswered { id: id.clone() });
                done
            }
            Cmd::TurnOn { ask } => self.turn(ask),
            Cmd::Restart {
                id,
                stack: Some((off, on)),
            } => turn_over(&self.stacks, (off, on), || self.stopped(id)),
            _ => return false,
        };
        if let Err(why) = done {
            let _ = self.tx.send(Msg::Refused(why));
        }
        true
    }

    /// The stop half is answered: the row no longer says it is stopping.
    fn stopped(&self, id: &str) {
        let _ = self.tx.send(Msg::StopAnswered { id: id.to_owned() });
    }

    /// Stops a container of the engine's own and starts it again; one that would not stop is not started.
    fn restart(&self, id: &str) {
        let done = self.connect().and_then(|mut c| {
            let container = id.to_owned();
            let stop = Op::ContainerStop {
                container: container.clone(),
                grace_secs: None,
            };
            let stopped = c.call(stop).map_err(|f| f.message);
            self.stopped(id);
            stopped?;
            c.call(Op::ContainerStart { container })
                .map_err(|f| f.message)
        });
        if let Err(why) = done {
            let _ = self.tx.send(Msg::Refused(why));
        }
    }

    /// What a key asked for, each request on a connection of its own.
    fn act(&self, cmd: &Cmd) {
        if let Cmd::Each(cmds) = cmd {
            cmds.iter().for_each(|cmd| self.act_once(cmd));
        } else {
            self.act_once(cmd);
        }
        if matches!(cmd, Cmd::Each(_) | Cmd::Restart { .. }) {
            let _ = self.tx.send(Msg::Done(Box::new(cmd.clone())));
        }
    }

    fn act_once(&self, cmd: &Cmd) {
        if self.ask_stack(cmd) {
            return;
        }
        if let Cmd::Restart { id, .. } = cmd {
            self.restart(id);
            return;
        }
        if matches!(cmd, Cmd::ReadSettings | Cmd::Configure(_)) {
            self.settings(cmd);
            return;
        }
        let op = match cmd {
            Cmd::WakeEngine => Op::EngineWake,
            Cmd::Start(id) => Op::ContainerStart {
                container: id.clone(),
            },
            // Its own stop signal and grace: the engine knows them.
            Cmd::Stop(id) => Op::ContainerStop {
                container: id.clone(),
                grace_secs: None,
            },
            Cmd::KeepWarm(secs) => Op::EngineWarm { secs: *secs },
            Cmd::Sleep(id) => Op::ContainerSleep {
                container: id.clone(),
                if_unused: false,
            },
            Cmd::Remove { id, volumes } => Op::ContainerRemove {
                container: id.clone(),
                force: false,
                volumes: *volumes,
            },
            Cmd::SleepEngine { force } => Op::EngineStop {
                force: *force,
                exit: false,
            },
            _ => return,
        };
        let mut ended = false;
        let done = self.connect().and_then(|mut c| {
            c.call(op).map_err(|f| {
                ended = f.code == ErrorCode::Unchanged;
                f.message
            })
        });
        if let Cmd::Stop(id) = cmd {
            let id = id.clone();
            let _ = self.tx.send(Msg::StopAnswered { id: id.clone() });
            if ended {
                let _ = self.tx.send(Msg::NothingToStop { id });
                return;
            }
        }
        if let Err(why) = done {
            let _ = self.tx.send(Msg::Refused(why));
        }
    }
}

impl Reach {
    /// Reads or changes the engine's settings, and hands the model what it then holds. An engine from before
    /// they existed refuses the read as a request it does not know: said with how to get one that has them.
    fn settings(&self, cmd: &Cmd) {
        let op = match cmd {
            Cmd::Configure(change) => Op::EngineConfigure(change.clone()),
            _ => Op::EngineSettings,
        };
        let read = matches!(op, Op::EngineSettings);
        let answer = self.connect().and_then(|mut c| {
            c.call(op).map_err(|f| {
                if read && f.code == ErrorCode::Invalid {
                    let (what, fix) = doze_containers_view::settings::too_old(&self.inv);
                    format!("{what}: {fix}")
                } else {
                    f.message
                }
            })
        });
        let msg = match answer {
            Ok(Answer::Settings(view)) => Msg::Settings(view),
            Ok(_) => return,
            Err(why) => Msg::Refused(why),
        };
        let _ = self.tx.send(msg);
    }
}

/// The engine, as the loop reaches it.
#[derive(Debug)]
pub(super) struct Engine {
    asks: Sender<(Cmd, Arc<()>)>,
    reach: Reach,
    /// Held once more by everything asked of the engine until it is over.
    under_way: Arc<()>,
}

/// How long leaving waits for the answers to what a key asked for just before. The engine carries out what it was told
/// also when nobody waits for the answer; it must have been told.
const TOLD: Duration = Duration::from_millis(300);

impl Engine {
    /// Opens the streams; the events' reads the stored state first.
    pub(super) fn start(o: &Options, tx: Outbox) -> Engine {
        let reach = Reach {
            socket: o.socket.clone(),
            log: o.log.clone(),
            version: o.version.clone(),
            inv: o.inv,
            stacks: o.stacks.clone(),
            tx,
            round: Arc::new(AtomicU64::new(0)),
            tells: Arc::new(AtomicU64::new(0)),
            status: Arc::default(),
        };
        let (asks, asked) = mpsc::channel();
        reach.streams(None, true);
        let worker = reach.clone();
        std::thread::spawn(move || work(&worker, &asked));
        let under_way = Arc::new(());
        Engine {
            asks,
            reach,
            under_way,
        }
    }

    /// Waits for what was asked just now to get to the engine, and no longer than [`TOLD`].
    pub(super) fn leave(&self) {
        let until = Instant::now() + TOLD;
        while Arc::strong_count(&self.under_way) > 1 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The way to the engine, for a thread of the caller's own.
    pub(super) fn reach(&self) -> Reach {
        self.reach.clone()
    }

    /// Hands the model's request to the worker.
    pub(super) fn ask(&self, cmd: Cmd) {
        let knock = cmd.asks_engine();
        let _ = self.asks.send((cmd, Arc::clone(&self.under_way)));
        if knock {
            let _ = self.reach.tx.send(Msg::Asked);
            let reach = self.reach.clone();
            std::thread::spawn(move || reach.status(true));
        }
    }
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
