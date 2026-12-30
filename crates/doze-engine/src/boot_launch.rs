//! A start's processes launched, and launched again on another port when the one the engine chose was taken before the
//! process could bind it (`crate::ports::lost`).

use super::prepare;
use crate::cut_short::CutShort;
use crate::engine::Engine;
use crate::error::Error;
use crate::exec::{GivenUp, Grace, Of, Starting, Unit};
use crate::lifecycle::Now;
use crate::logs::RunLog;
use crate::lost_ports::LostPorts;
use crate::stack::{Kind, PlanCtx, Planned, Service};
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Start `boot` of `svc`, of any kind, that the engine's host bars ([`crate::bar`]) or its planner says cannot begin
/// ([`crate::Planner::blocked`]): failed with the reason, not counted toward its brakes. `None`: it may start.
pub(super) async fn blocked(e: &Engine, svc: &Service, boot: u64) -> Option<Error> {
    let why = match (e.barred(&svc.name), &svc.kind) {
        (None, Kind::Planned(p)) => {
            let p = p.clone();
            // It may ask another program.
            doze_os::task::apart("look", move || p.blocked())
                .await
                .ok()?
        }
        (why, _) => why,
    };
    let why = svc.shown.text(why?);
    tracing::info!("\"{}\" cannot start: {why}", svc.name);
    let why = Error::Failed(why);
    let fx = e.update(|c| c.m.boot_blocked(&svc.name, boot, &why, Now::current()));
    e.run(fx);
    Some(why)
}

/// Start `run.0`, whose unit is `run.1`, is late with `why`: the machine hears it, and then whatever its owner says of it
/// until it is ready after all or runs no longer. What the waiters are answered.
pub(super) fn left_late(
    e: &Engine,
    svc: &Service,
    run: (u64, u64),
    why: String,
    (started, ended): (Instant, impl Future<Output = ()> + Send + 'static),
) -> Error {
    let (boot, generation) = run;
    let fx = e.update(|c| {
        c.m.boot_late(&svc.name, boot, &why, started.elapsed(), Now::current())
    });
    e.run(fx);
    let (e, svc) = (e.clone(), svc.clone());
    doze_os::task::spawn(async move {
        let Kind::Planned(p) = &svc.kind else {
            return;
        };
        let Some(owner) = p.readiness() else {
            return;
        };
        let mut known = None;
        tokio::pin!(ended);
        loop {
            let said = tokio::select! {
                () = &mut ended => return,
                said = owner.late_now(known.clone()) => said,
            };
            let Some(said) = said else {
                break;
            };
            e.update(|c| c.m.late_said(&svc.name, generation, &said, Now::current()));
            known = Some(said);
        }
        tokio::select! {
            () = &mut ended => return,
            () = p.before_serving() => {}
        }
        let took = started.elapsed();
        let fx = e.update(|c| c.m.late_ready(&svc.name, generation, took, Now::current()));
        e.run(fx);
    });
    Error::Timeout(why)
}

/// What a start that a stop cut short had started, with the plan it is of and its log.
#[derive(Debug, Default)]
pub(super) struct Left {
    unit: GivenUp,
    /// Where a hook goes: the instance's.
    cut: Arc<CutShort>,
    of: Mutex<Option<(Planned, RunLog)>>,
}

impl Left {
    pub(super) fn new(cut: Arc<CutShort>) -> Left {
        Left {
            cut,
            ..Left::default()
        }
    }

    /// How long its process has to stop, and a hook of it; `None`: nothing was planned.
    pub(super) fn grace(&self) -> Option<Duration> {
        let of = self.of.lock().unwrap_or_else(PoisonError::into_inner);
        let all = of.as_ref()?.0.plan.processes.iter();
        all.map(|p| Grace::Declared.of(p)).max()
    }

    fn of(&self, planned: &Planned, log: &RunLog) {
        let mut of = self.of.lock().unwrap_or_else(PoisonError::into_inner);
        *of = Some((planned.clone(), log.clone()));
    }

    /// `None`: nothing of it runs.
    pub(super) fn take(&self) -> Option<(Unit, Planned, RunLog)> {
        let unit = self.unit.take()?;
        let of = self.of.lock().unwrap_or_else(PoisonError::into_inner);
        let (planned, log) = of.clone()?;
        Some((unit, planned, log))
    }
}

/// The plan made and its processes started and ready: made again, planned afresh, when the port the engine chose was
/// taken before the process could bind it. That race is the engine's, not the app's (the failed run stays in the log,
/// saying "address in use").
pub(super) async fn launch<'a>(
    e: &Engine,
    svc: &Service,
    ctx: &PlanCtx,
    left: &'a Left,
) -> Result<(Planned, RunLog, crate::pidfile::Pids, Starting<'a>), Error> {
    let mut lost = 0;
    let ports = Arc::new(LostPorts::default());
    let owner = match &svc.kind {
        Kind::Planned(p) => p.readiness(),
        _ => None,
    };
    loop {
        let (planned, log) = prepare(e, svc, ctx).await?;
        let pids = e.pids(&svc.name);
        left.of(&planned, &log);
        // The port the engine granted: only its loss is the engine's race (#190).
        let granted = planned
            .endpoint
            .backend
            .strip_prefix("127.0.0.1:")
            .and_then(|p| p.parse::<u16>().ok());
        let began = std::time::SystemTime::now();
        let started = crate::exec::start_granted(
            &planned.plan,
            &log,
            planned.ready_within,
            Some(&pids),
            Of {
                granted,
                owner,
                left: Some(&left.unit),
                cut: Some(&left.cut),
                lost: Some(&ports),
            },
        );
        match started.await {
            Ok(u) => {
                if lost > 0 {
                    let at = u.answered_by().map(|by| by.port);
                    see_who_has(&ports, svc, &planned, (at, began), true).await;
                    ports.say_left(&svc.name, at);
                }
                return Ok((planned, log, pids, u));
            }
            Err(err) => {
                pids.remove();
                log.close().await;
                if let Some(port) = err.lost_port {
                    see_who_has(&ports, svc, &planned, (Some(port), began), false).await;
                }
                if let Some(port) = err.lost_port.filter(|_| lost < LOST_PORT_RETRIES) {
                    lost += 1;
                    tracing::warn!(
                        "\"{}\": port {port} was taken before it could listen there; starting it again on another",
                        svc.name
                    );
                    continue;
                }
                ports.say_left(&svc.name, None);
                let kind = if err.timeout {
                    Error::Timeout
                } else {
                    Error::Failed
                };
                return Err(kind(err.message));
            }
        }
    }
}

/// Keeps who has the port `at` of the try of `svc` that `began` then and is `ready` or over, and ends what the tries before it left.
async fn see_who_has(
    ports: &Arc<LostPorts>,
    svc: &Service,
    planned: &Planned,
    (at, began): (Option<u16>, std::time::SystemTime),
    ready: bool,
) {
    if let Some(port) = at {
        let (ports, plan) = (ports.clone(), planned.plan.clone());
        let look = move || ports.look(port, &plan.processes, began);
        let _ = doze_os::task::blocking(look).await;
    }
    ports.end_left(&svc.name, &planned.plan.processes, at.filter(|_| ready));
}

/// How many times one start is made again because the port the engine chose was taken before its process could bind
/// it ([`crate::ports::lost`]). Each time is a fresh port, so a second loss is already rare.
const LOST_PORT_RETRIES: u32 = 3;
