//! The engine's side of the edge: the two streams, and what the model asks for. Each connection is its own
//! (a stream holds its connection until it ends). Reading (`engine.status`, the lists, the streams) wakes nothing;
//! `engine.wake` and `container.start` are sent only for the [`Cmd`]s a key made.

use super::Options;
use super::logs::Reading;
use crate::msg::{Address, Cmd, Msg};
use doze_containers_client::control::{Answer, Op};
use doze_containers_client::{Client, Fault};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};

/// Who this client is in the engine's log.
const WHO: &str = "top";
/// Milliseconds between samples of the running containers.
const STATS_MS: u32 = 2000;

/// What every thread needs to reach the engine and the loop.
#[derive(Debug, Clone)]
pub(super) struct Reach {
    socket: PathBuf,
    /// The engine's own log.
    log: PathBuf,
    version: String,
    pub(super) tx: Sender<Msg>,
    /// Which connection the streams belong to: a reconnect moves it on, and the old streams' threads end.
    round: Arc<AtomicU64>,
}

impl Reach {
    pub(super) fn connect(&self) -> Result<Client, String> {
        Client::connect_as(&self.socket, WHO, &self.version).map_err(|e| e.to_string())
    }

    fn current(&self, round: u64) -> bool {
        self.round.load(Ordering::Relaxed) == round
    }

    /// What the engine keeps, read once, then the `events` stream from where it was read (the stock's events too),
    /// until it ends: the end is what tells the loop the engine has gone. Nothing is read again on this connection;
    /// a new one (`r`) reads it all once more.
    fn events(&self, round: u64) {
        let ended = self.connect().and_then(|mut c| {
            let since = self.load(&mut c).map_err(|f| f.message)?;
            c.events_and_stock(since, |e| {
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
    fn stats(&self, round: u64) {
        if let Ok(mut c) = self.connect() {
            let _ = c.stats(Some(STATS_MS), |_, sample| {
                self.current(round) && self.tx.send(Msg::Stats(sample)).is_ok()
            });
        }
    }

    fn streams(&self) {
        let round = self.round.fetch_add(1, Ordering::Relaxed) + 1;
        let (a, b) = (self.clone(), self.clone());
        std::thread::spawn(move || a.events(round));
        std::thread::spawn(move || b.stats(round));
    }
}

impl Reach {
    /// The stored state, sent to the loop: the engine's view, its containers, then what it keeps beside them.
    /// None of it wakes anything. The number of the event to follow from: the engine's view says it before the
    /// lists are read, so nothing between the two is missed.
    fn load(&self, c: &mut Client) -> Result<Option<u64>, Fault> {
        let Answer::Engine(engine) = c.call(Op::EngineStatus)? else {
            return Err(Fault::new(
                doze_containers_client::ErrorCode::Internal,
                "engine.status answered something else",
            ));
        };
        let since = engine.seq;
        let containers = match c.call(Op::ContainerList)? {
            Answer::Containers(list) => list,
            _ => Vec::new(),
        };
        let disk = match c.call(Op::DiskUsage) {
            Ok(Answer::Disk(d)) => Some(d),
            _ => None,
        };
        let _ = self.tx.send(Msg::Loaded {
            engine,
            containers,
            disk,
        });
        let _ = self.tx.send(super::shelf::read(c)?);
        Ok(since)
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

/// The thread that answers the model's quick questions (the step of a wake), on one connection kept between them.
fn work(reach: &Reach, asked: &mpsc::Receiver<Cmd>) {
    let mut client: Option<Client> = None;
    let reading = Reading::default();
    for cmd in asked {
        // What needs no connection of the worker's own.
        match &cmd {
            Cmd::Logs { id, framed } => reading.start(reach, id.clone(), *framed),
            Cmd::Why { id, framed } => super::logs::why(reach, id.clone(), *framed),
            Cmd::LogsStop => reading.stop(),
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
            // The edge's own loop copies (it owns the terminal): never sent here.
            Cmd::Copy(_) => {}
            // These wait for the engine (a wake takes as long as it takes): each on a thread of its own, so the
            // step can be read meanwhile. What they did arrives as events; only a refusal is said.
            Cmd::EngineLog => reading.engine_log(reach, reach.log.clone()),
            Cmd::WakeEngine
            | Cmd::Start(_)
            | Cmd::Stop(_)
            | Cmd::Remove { .. }
            | Cmd::SleepEngine { .. } => {
                let (reach, cmd) = (reach.clone(), cmd.clone());
                std::thread::spawn(move || reach.act(&cmd));
            }
            // A removal may wait for the engine to wake: on a thread of its own too.
            Cmd::RemoveImage(_) | Cmd::RemoveVolume(_) | Cmd::Clean { .. } => {
                let (reach, cmd) = (reach.clone(), cmd.clone());
                std::thread::spawn(move || reach.change(&cmd));
            }
            // The loop hands the terminal over itself.
            Cmd::Shell(_) | Cmd::Status => {}
            // A new connection reads what the engine keeps once more, and follows it from there.
            Cmd::Reconnect => {
                client = None;
                reach.streams();
            }
        }
        if cmd != Cmd::Status {
            continue;
        }
        let c = match client.take().map_or_else(|| reach.connect(), Ok) {
            Ok(c) => client.insert(c),
            Err(why) => {
                let _ = reach.tx.send(Msg::Lost(why));
                continue;
            }
        };
        let answer = c.call(Op::EngineStatus).map(|a| match a {
            Answer::Engine(e) => Msg::Status(e),
            _ => Msg::Resize,
        });
        match answer {
            Ok(msg) => {
                let _ = reach.tx.send(msg);
            }
            Err(f) => {
                client = None;
                let _ = reach.tx.send(Msg::Lost(f.message));
            }
        }
    }
}

impl Reach {
    /// One operation a key asked for, on a connection of its own.
    fn act(&self, cmd: &Cmd) {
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
        let done = self
            .connect()
            .and_then(|mut c| c.call(op).map_err(|f| f.message));
        if let Cmd::Stop(id) = cmd {
            let _ = self.tx.send(Msg::StopAnswered { id: id.clone() });
        }
        if let Err(why) = done {
            let _ = self.tx.send(Msg::Refused(why));
        }
    }
}

/// The engine, as the loop reaches it.
#[derive(Debug)]
pub(super) struct Engine {
    asks: Sender<Cmd>,
    reach: Reach,
}

impl Engine {
    /// Opens the streams; the events' reads the stored state first.
    pub(super) fn start(o: &Options, tx: Sender<Msg>) -> Engine {
        let reach = Reach {
            socket: o.socket.clone(),
            log: o.log.clone(),
            version: o.version.clone(),
            tx,
            round: Arc::new(AtomicU64::new(0)),
        };
        let (asks, asked) = mpsc::channel();
        reach.streams();
        let worker = reach.clone();
        std::thread::spawn(move || work(&worker, &asked));
        Engine { asks, reach }
    }

    /// A connection of the caller's own.
    pub(super) fn connect(&self) -> Result<Client, String> {
        self.reach.connect()
    }

    /// Hands the model's request to the worker.
    pub(super) fn ask(&self, cmd: Cmd) {
        let _ = self.asks.send(cmd);
    }
}
