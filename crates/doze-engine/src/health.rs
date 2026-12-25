//! The engine's side of a process's health channel (protocol minor 6): a plan process with `notify` is started with a
//! doze-os channel ([`crate::exec`]), and the process writes its whole set of conditions as one frame whenever it
//! changes. Here each channel is read on a task of its own, parked on the channel until bytes come: no timer and no
//! wake-up while nothing changes. Reports within [`SETTLE`] of each other are recorded once, within the protocol's
//! limits, for the unit that sent them only ([`crate::machine::Machine::report`]); the task ends with the unit.

use crate::engine::Engine;
use crate::supervise::Handle;
use doze_module_proto::frame::{Decoder, Kind};
use doze_module_proto::msg::health::{self, Condition, Report};
use std::time::Duration;

/// How long after a report the engine waits for another before it records the latest (the journal's coalescing).
pub const SETTLE: Duration = Duration::from_millis(250);

/// One process's health channel, before it is read.
#[derive(Debug)]
pub struct Channel {
    /// The plan process's name.
    pub process: String,
    /// Its pid (on Windows the pipe is refused to any other).
    pub pid: u32,
    pub(crate) pending: doze_os::channel::Pending,
}

/// Reads `ch` until it ends (the process is gone, or sent something that is not a frame), calling `on` with each
/// report's conditions, within the limits and worst first. Reports within [`SETTLE`] of each other make one call, the
/// latest. A frame that is not a report is passed over. What a report had cut is said once in the daemon's log.
pub async fn read(ch: Channel, mut on: impl FnMut(Vec<Condition>)) {
    let Ok(conn) = ch.pending.connect(ch.pid).await else {
        return;
    };
    let (mut r, _w) = conn.split();
    let mut d = Decoder::new(doze_os::channel::TRAILER_LEN);
    let mut said = false;
    while let Some(first) = next(&mut r, &mut d).await {
        let (latest, open) = settle(&mut r, &mut d, first).await;
        let (set, cut) = health::limit(latest);
        if !cut.none() && !said {
            said = true;
            tracing::warn!(
                "\"{}\" reported more than doze keeps: {} conditions dropped (past {}, or a bad or repeated id), {} \
                 shortened",
                ch.process,
                cut.dropped,
                health::MAX_CONDITIONS,
                cut.shortened
            );
        }
        on(set);
        if !open {
            return;
        }
    }
}

/// The latest of `first` and whatever follows within [`SETTLE`]; whether the channel is still open.
async fn settle(
    r: &mut doze_os::channel::Reader,
    d: &mut Decoder,
    first: Report,
) -> (Report, bool) {
    let until = tokio::time::Instant::now() + SETTLE;
    let mut latest = first;
    loop {
        match tokio::time::timeout_at(until, next(r, d)).await {
            Ok(Some(more)) => latest = more,
            Ok(None) => return (latest, false),
            Err(_) => return (latest, true),
        }
    }
}

/// The next report on the channel; `None` once it has ended. Cancel-safe: bytes read are kept in `d`.
async fn next(r: &mut doze_os::channel::Reader, d: &mut Decoder) -> Option<Report> {
    let mut buf = [0u8; 4096];
    loop {
        match d.next_frame() {
            Ok(Some(f)) if f.kind == Kind::Event => {
                if let Ok(report) = doze_module_proto::msg::decode::<Report>(&f.body) {
                    return Some(report);
                }
            }
            Ok(Some(_)) => {}
            Ok(None) => {
                let n = r.read(&mut buf).await.ok().filter(|&n| n > 0)?;
                d.push(buf.get(..n).unwrap_or_default());
            }
            Err(_) => return None,
        }
    }
}

/// Reads each of unit `generation`'s channels into `name`'s conditions while the unit runs.
pub(crate) fn follow(
    e: &Engine,
    name: &str,
    generation: u64,
    unit: &Handle,
    channels: Vec<Channel>,
) {
    for ch in channels {
        let (e, name, ended) = (e.clone(), name.to_owned(), unit.on_end());
        doze_os::task::spawn(async move {
            let from = ch.process.clone();
            let reading = read(ch, |set| {
                let fx = e.update(|c| c.m.report(&name, generation, &from, set));
                e.run(fx);
            });
            tokio::select! {
                () = reading => {}
                () = ended => {}
            }
        });
    }
}
