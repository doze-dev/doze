//! One start of one instance (Go's `bootLocked`), as a task: its needs woken and held first, then `setup`, the plan, the
//! processes gated on readiness, supervision, `on_ready`. Each step reports to the [`crate::machine::Machine`], which
//! decides what it means (a start cancelled by a stop or the shutdown is stopped as soon as it registers).

use crate::doing::AtIt;
use crate::engine::{Engine, Phase};
use crate::error::Error;
use crate::events::{Cause, Event, Kind};
use crate::lifecycle::Now;
use crate::logs::RunLog;
use crate::machine::{Cancel, Unit};
use crate::outside::{Outside, Ready, Unready};
use crate::patience::unless_it_comes;
use crate::process::{ProcessSpec, idle_policy};
use crate::stack::{Endpoint, Kind as SvcKind, PlanCtx, Planned, Service, When};
use crate::steps::{self, Moment, StepEnv};
use crate::supervise::Handle;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// Spawns start `boot` of `name`; `tx` hears how it ended.
/// A start the machine decided: its id, whether it only reruns `on_ready`, who hears how it ended, what cancels it.
#[derive(Debug)]
pub(crate) struct Start {
    pub(crate) boot: u64,
    pub(crate) rerun: bool,
    pub(crate) tx: watch::Sender<Phase>,
    pub(crate) cancel: watch::Receiver<Option<Cancel>>,
    /// What asked for it (a task says who needed it).
    pub(crate) cause: Cause,
    /// A task runs whatever its state (`doze task`).
    pub(crate) force: bool,
}

pub(crate) fn spawn(e: &Engine, name: &str, when: When, s: Start) {
    let Start {
        boot,
        rerun,
        tx,
        mut cancel,
        cause,
        force,
    } = s;
    let (e, name) = (e.clone(), name.to_string());
    doze_os::task::spawn(async move {
        let left = launch::Left::new(step_of(&e, &name));
        let task = !rerun && e.is_task(&name);
        let run = async {
            if rerun {
                rerun_on_ready(&e, &name, boot).await
            } else {
                start(&e, &name, boot, when, &left).await
            }
        };
        // A cancel drops the start where it is: a step it ran is asked to stop, then a process it started is stopped as a
        // running one is, each with its grace. Then the instance is asleep. A task watches its cancel itself: its
        // command is asked to stop, and its end journalled (Go's "was stopped").
        let res = if !rerun && let Some(err) = barred(&e, &name, boot).await {
            Err(err)
        } else if task {
            crate::tasks::run::run(&e, &name, boot, &cause, force, cancel.clone()).await
        } else {
            tokio::select! {
                biased;
                why = async { cancel.wait_for(Option::is_some).await.ok().and_then(|c| *c) } => {
                    stop_step(&e, &name, why, &left).await;
                    stop_left(&e, &name, boot, &left).await;
                    let stopped = why == Some(Cancel::Stopped);
                    let fx = e.update(|c| {
                        if let Some(l) = c.live.get_mut(&name).filter(|_| stopped) {
                            l.saves.end();
                        }
                        c.m.boot_cancelled(&name, boot, Now::current())
                    });
                    e.run(fx);
                    Err(Error::Failed(String::new()))
                }
                r = run => r,
            }
        };
        // A cancelled start's waiters hear why, whichever side won the race.
        let why = *cancel.borrow();
        // A task's run that a stop cut short says so itself (Go's "was stopped"); only its empty early cancel is mapped.
        let res = match (res, why) {
            (Err(err), Some(why)) if !task || err.to_string().is_empty() => {
                Err(cancelled(&name, why))
            }
            (res, _) => res,
        };
        e.update(|c| {
            c.boots.remove(&boot);
            c.cancels.remove(&boot);
        });
        crate::saved::start_is_over(&e, &name);
        let _ = tx.send(match res {
            Ok(ep) => Phase::Ready(ep),
            Err(err) => Phase::Failed(err),
        });
    });
}

fn step_of(e: &Engine, name: &str) -> std::sync::Arc<crate::cut_short::CutShort> {
    e.update(|c| c.live.entry(name.to_owned()).or_default().cut.clone())
}

/// Stops the step that a cancelled start of `name` ran, and comes back once it is gone.
async fn stop_step(e: &Engine, name: &str, why: Option<Cancel>, left: &launch::Left) {
    let step = step_of(e, name);
    if why == Some(Cancel::Exited) {
        return step.kill();
    }
    let grace = match e.service(name).map(|s| s.kind.clone()) {
        Ok(SvcKind::Process(p)) => p.stop_timeout,
        _ => left.grace().unwrap_or(crate::exec::STOP_GRACE),
    };
    step.stop(e, name, grace.min(crate::exec::MAX_STOP_GRACE))
        .await;
}

/// Stops what start `boot` of `name` had started when it was cancelled, and comes back once it is gone.
async fn stop_left(e: &Engine, name: &str, boot: u64, left: &launch::Left) {
    let Some((mut unit, planned, log)) = left.take() else {
        return;
    };
    let Ok(svc) = e.service(name) else {
        // Out of the stack meanwhile: nothing but this knows of it.
        unit.stop(crate::exec::Grace::Declared).await;
        return;
    };
    let notify = unit.take_notify();
    let running = Running {
        handle: Handle::supervise(unit),
        log,
        notify,
    };
    // The start is cancelled: the machine takes it as one to stop, which waits, hurries and ends as every stop.
    let _ = register(e, &svc, boot, &planned, running);
    e.ended(name).await;
}

/// Why start `boot` of `name`, of any kind, may not begin.
async fn barred(e: &Engine, name: &str, boot: u64) -> Option<Error> {
    launch::blocked(e, &e.service(name).ok()?, boot).await
}

/// What the waiters of a cancelled start of `name` hear.
fn cancelled(name: &str, why: Cancel) -> Error {
    Error::Failed(match why {
        Cancel::Stopped => format!("{name} was stopped while it was starting"),
        Cancel::Exited => format!("{name} exited while it was getting ready"),
    })
}

/// What the planner of `name` is told.
fn plan_ctx(
    e: &Engine,
    name: &str,
    needs: std::collections::BTreeMap<String, Endpoint>,
) -> PlanCtx {
    PlanCtx {
        name: name.into(),
        data_dir: e.stack().cluster_dir(name),
        run_dir: e.stack().run_dir().join(name),
        needs,
    }
}

/// The port people use, where doze passes it on to the one the program was given.
fn front_of(kind: &SvcKind) -> Option<u16> {
    match kind {
        SvcKind::Process(p) if p.proxied() => p.port,
        _ => None,
    }
}

async fn start(
    e: &Engine,
    name: &str,
    boot: u64,
    when: When,
    left: &launch::Left,
) -> Result<Endpoint, Error> {
    let svc = e.service(name)?.clone();
    crate::saved::starts(e, &svc);
    tracing::info!("waking \"{name}\"…");
    let started = Instant::now();
    let budget = crate::restart::start_budget(match &svc.kind {
        SvcKind::Process(p) => Some(p.restart),
        _ => None,
    });
    let fail = |err: Error| {
        let err = svc.shown.error(err);
        let fx = e.update(|c| {
            c.m.set_start_budget(name, budget);
            c.m.boot_failed_with(name, boot, &err, started.elapsed(), Now::current())
        });
        e.run(fx);
        err
    };
    let woken = wake_needs(e, &svc, boot).await.map_err(fail)?;
    let ctx = plan_ctx(e, name, woken.at);
    let (planned, log, pids, started_unit) = match launch::launch(e, &svc, &ctx, left).await {
        Ok(l) => l,
        Err(err) => return Err(fail(e.explained(err).await)),
    };
    let late = started_unit.late().map(str::to_owned);
    let answered_by = started_unit.answered_by().cloned();
    let mut unit = match crate::converge::after_ready(e, &svc, &ctx, started_unit).await {
        Ok(u) => u,
        Err(err) => {
            pids.remove();
            log.close().await;
            return Err(fail(err));
        }
    };
    let notify = unit.take_notify();
    let running = Running {
        handle: Handle::supervise(unit.ready()),
        log: log.clone(),
        notify,
    };
    let ended = running.handle.on_end();
    let generation = register(e, &svc, boot, &planned, running)?;
    if let Some(by) = answered_by {
        let said = by.condition(name, front_of(&svc.kind));
        tracing::warn!("\"{name}\": {}", said.title);
        let from = crate::stranger::FROM;
        let fx = e.update(|c| c.m.report(name, generation, from, vec![said]));
        e.run(fx);
    }
    // Before the start is over, however it went: from then on a connection goes through to one that is late, too.
    if let SvcKind::Planned(p) = &svc.kind {
        p.before_serving().await;
    }
    if let Some(why) = late {
        return Err(launch::left_late(
            e,
            &svc,
            (boot, generation),
            why,
            (started, ended),
        ));
    }
    if when == When::Started {
        return finish(e, name, boot, started, planned.endpoint);
    }
    on_ready(e, name, boot, &log, started).await?;
    finish(e, name, boot, started, planned.endpoint)
}

fn finish(
    e: &Engine,
    name: &str,
    boot: u64,
    started: Instant,
    ep: Endpoint,
) -> Result<Endpoint, Error> {
    let (ok, fx) = e.update(|c| c.m.boot_done(name, boot, started.elapsed(), Now::current()));
    e.run(fx);
    if ok {
        tracing::info!("\"{name}\" ready");
        Ok(ep)
    } else {
        Err(Error::Failed(format!(
            "{name} exited while it was getting ready"
        )))
    }
}

/// What a start was given by what it needs.
#[derive(Debug, Default)]
pub(crate) struct Woken {
    /// Where each is reached.
    pub(crate) at: BTreeMap<String, Endpoint>,
    /// Which data each one that another daemon runs has.
    pub(crate) data: BTreeMap<String, String>,
}

/// Wakes and holds every need, in order, what another daemon runs first; a `Lazy` need is wired (its declared address),
/// not woken.
pub(crate) async fn wake_needs(e: &Engine, svc: &Service, boot: u64) -> Result<Woken, Error> {
    let mut woken = Woken::default();
    // The words of the error, and a note of which need it was: what is saved for that one starts this one again too.
    let failed = |need: &str, err: &dyn std::fmt::Display| {
        e.update(|c| {
            let live = c.live.entry(svc.name.clone()).or_default();
            live.saves.failed_on(need);
        });
        format!("booting dependency \"{need}\": {err}")
    };
    if let Some((need, why)) = e.taken_from(svc).await {
        return Err(Error::Failed(failed(&need, &why)));
    }
    let needs = svc.needs.iter().filter(|n| n.name != svc.name);
    let (lazy, waited): (Vec<_>, Vec<_>) = needs.partition(|n| n.when == When::Lazy);
    for need in lazy {
        let at = declared_endpoint(e, &need.name);
        woken.at.insert(need.name.clone(), at);
    }
    // First, and before any task decides whether it runs: which data is there is only sure once it is ready.
    let outside = |n: &str| e.outside(n);
    for (n, o) in waited.iter().filter_map(|n| Some((n, outside(&n.name)?))) {
        let name = &n.name;
        let ready = ready_outside(e, &svc.name, (&*o, n.when)).await;
        let ready = ready.map_err(|e| e.fails(name, |why| failed(name, &why)))?;
        woken.at.insert(name.clone(), ready.endpoint);
        woken.data.insert(name.clone(), ready.data);
    }
    for need in waited.iter().filter(|n| outside(&n.name).is_none()) {
        let wake = || async {
            let cause = Cause::Dependency(svc.name.clone());
            let woken = Box::pin(e.wake_when(&need.name, cause, need.when)).await;
            woken.map_err(|err| {
                let words = failed(&need.name, &err);
                err.passed_on(words)
            })
        };
        let mut at = wake().await?;
        e.update(|c| c.m.need_held(&svc.name, boot, &need.name));
        if need.when == When::Healthy && is_waited_for(e, &svc.name, &need.name).await {
            // It may have ended meanwhile.
            at = wake().await?;
        }
        woken.at.insert(need.name.clone(), at);
    }
    Ok(woken)
}

/// How often one that this stack does not run is asked whether its first start is over.
const OUTSIDE_LOOKS: Duration = Duration::from_millis(500);

/// `need`, which this stack does not run, ready and not at work on its first start any more. It has no state here that could
/// say when that is over, so it is asked again, for as long as it takes; `who` waits, and says for what.
async fn ready_outside(
    e: &Engine,
    who: &str,
    (need, when): (&dyn Outside, When),
) -> Result<Ready, Unready> {
    let mut said: Option<(String, AtIt<'_>)> = None;
    loop {
        let ready = need.ready().await?;
        let Some(why) = ready.at_work.clone().filter(|_| when == When::Healthy) else {
            return Ok(ready);
        };
        if said.as_ref().is_none_or(|(was, _)| *was != why) {
            // What was said is taken back before the next is.
            drop(said.take());
            said = Some((why.clone(), e.at(who, why)));
        }
        tokio::time::sleep(OUTSIDE_LOOKS).await;
    }
}

/// Waits until `need`, which is awake, is not at work on its first start any more ([`crate::ready::Readiness::at_work`]);
/// `false`: it was not. `who` waits, and says for what.
async fn is_waited_for(e: &Engine, who: &str, need: &str) -> bool {
    let Ok(Service {
        kind: SvcKind::Planned(p),
        ..
    }) = e.service(need)
    else {
        return false;
    };
    let Some(owner) = p.readiness() else {
        return false;
    };
    let Some(why) = owner.at_work() else {
        return false;
    };
    let _said = e.at(who, why);
    owner.no_more_at_work().await;
    true
}

/// Where a need is reached before it ever ran: its last endpoint, else what its declaration says (a command's own port).
fn declared_endpoint(e: &Engine, name: &str) -> Endpoint {
    let last = e.update(|c| c.live.get(name).map(|l| l.endpoint.clone()));
    if let Some(ep) = last.filter(|ep| !ep.backend.is_empty()) {
        return ep;
    }
    match e.service(name).map(|s| s.kind) {
        Ok(SvcKind::Process(p)) => Endpoint {
            backend: p
                .port
                .map(|p| format!("{}:{p}", crate::process::PRIVATE_HOST))
                .unwrap_or_default(),
        },
        Ok(SvcKind::Planned(p)) => {
            let ctx = PlanCtx {
                name: name.into(),
                data_dir: e.stack().cluster_dir(name),
                run_dir: e.stack().run_dir().join(name),
                needs: BTreeMap::new(),
            };
            p.endpoint(&ctx).unwrap_or_default()
        }
        Ok(SvcKind::Outside(o)) => o.endpoint(),
        Ok(SvcKind::Task(_)) | Err(_) => Endpoint::default(),
    }
}

/// The folders, the log, `setup` when this data folder needs it (before the plan's checks, as Go), then the plan.
pub(super) async fn prepare(
    e: &Engine,
    svc: &Service,
    ctx: &PlanCtx,
) -> Result<(Planned, RunLog), Error> {
    let io = |what: &str, err: std::io::Error| {
        Error::Failed(format!("{what} for \"{}\": {err}", svc.name))
    };
    doze_os::fs::private_dir(&ctx.data_dir).map_err(|err| io("creating the data folder", err))?;
    let log = RunLog::begin(e.logs(), &svc.name).map_err(|err| io("opening the log", err))?;
    match plan_for(e, svc, ctx, &log).await {
        Ok(planned) => {
            crate::saved::runs(e, &svc.name);
            Ok((planned, log))
        }
        Err(err) => {
            log.close().await;
            Err(err)
        }
    }
}

/// A command something fetches: present and checked at each start, run in it unless its block set `dir`.
async fn fetched<'a>(
    e: &Engine,
    name: &str,
    spec: &'a ProcessSpec,
) -> Result<std::borrow::Cow<'a, ProcessSpec>, Error> {
    let Some(d) = &spec.download else {
        return Ok(std::borrow::Cow::Borrowed(spec));
    };
    let at = e.at(name, format!("downloading {}", d.url));
    let root = d
        .fetch
        .fetch(&d.url)
        .await
        .map_err(|err| Error::Failed(format!("{name}: {err}")))?;
    drop(at);
    let mut s = spec.clone();
    if !d.dir_set {
        s.dir = root;
    }
    Ok(std::borrow::Cow::Owned(s))
}

/// What the program of `name` gets of its `env_file`; `None`: it has none, or that is not there.
async fn read_env(
    e: &Engine,
    name: &str,
    spec: &ProcessSpec,
) -> Result<Option<BTreeMap<String, String>>, Error> {
    let Some(file) = &spec.env_file else {
        return Ok(None);
    };
    let vars = crate::env_at_start::read(e, name, file).await;
    let vars = vars.map_err(|why| Error::Failed(format!("{name}: {why}")))?;
    Ok(vars.map(|vars| spec.gets_of(vars)))
}

/// How often a plan that takes long is looked at.
const LOOK: std::time::Duration = std::time::Duration::from_secs(5);

/// The plan of a program that doze.hcl names, after its `setup` when this data folder needs it.
async fn process_plan(
    e: &Engine,
    svc: &Service,
    spec: &ProcessSpec,
    ctx: &PlanCtx,
    log: &RunLog,
) -> Result<Planned, Error> {
    let io = |what: &str, err: std::io::Error| {
        Error::Failed(format!("{what} for \"{}\": {err}", svc.name))
    };
    let spec = &*fetched(e, &svc.name, spec).await?;
    let private = if spec.proxied() {
        Some(crate::ports::free_port().map_err(|err| io("a free port", err))?)
    } else {
        None
    };
    // Before `setup`, which gets it too. A pipe is read this once.
    let before = read_env(e, &svc.name, spec).await?;
    let at = StepEnv {
        dir: spec.dir.clone(),
        env: {
            let mut env = spec.env_with(ctx, private, before.clone().unwrap_or_default());
            crate::process::with_extra(&mut env, &e.stack().extra_env);
            env
        },
        pids: Some(e.pids(&svc.name)),
        cut: Some(step_of(e, &svc.name)),
    };
    if steps::setup_needed(&ctx.data_dir, &spec.setup) {
        let ran = steps::run(
            (e, &svc.name),
            (Moment::Setup, &spec.setup),
            &at,
            log,
            |r| step_event(e, &svc.name, r),
        )
        .await;
        if let Err(msg) = ran {
            e.update(|c| c.m.table_mut().set_tainted(&svc.name, true));
            return Err(Error::Failed(format!("setup for \"{}\": {msg}", svc.name)));
        }
        if let Err(err) = steps::mark_setup_done(&ctx.data_dir, &spec.setup) {
            tracing::warn!("could not record setup for \"{}\": {err}", svc.name);
        }
    }
    // Read once, after `setup`, which may write it: what the program gets is what a save is compared with.
    let from_file = match (before, &spec.env_file) {
        (Some(vars), Some(file)) if !file.is_file() => vars,
        _ => read_env(e, &svc.name, spec).await?.unwrap_or_default(),
    };
    let planned = spec
        .planned_with(ctx, private, from_file.clone())
        .map_err(Error::Failed)?;
    let steps = (spec.on_ready.clone(), spec.stop.clone(), at);
    e.update(|c| {
        let live = c.live.entry(svc.name.clone()).or_default();
        live.steps = Some(steps);
        live.saves.given(from_file);
    });
    Ok(planned)
}

/// The plan of a start, with doze's own variables in every process.
async fn plan_for(
    e: &Engine,
    svc: &Service,
    ctx: &PlanCtx,
    log: &RunLog,
) -> Result<Planned, Error> {
    let mut planned = match &svc.kind {
        SvcKind::Process(spec) => process_plan(e, svc, spec, ctx, log).await?,
        SvcKind::Planned(p) => {
            // Bounded like a step: a planner that never answers must not hold the start (and every waiter) forever.
            // One that fetches something takes as long as that takes, and those who look see how far it is.
            let limit = crate::steps::STEP_LIMIT;
            let fetches = || {
                let fetches = p.fetches();
                if fetches {
                    e.nudge();
                }
                std::future::ready(fetches)
            };
            match unless_it_comes((limit, LOOK), p.plan(ctx), fetches).await {
                Some(planned) => planned.map_err(Error::Failed)?,
                None => {
                    return Err(Error::Failed(format!(
                        "planning \"{}\" did not finish within {}",
                        svc.name,
                        crate::spoken::duration(limit)
                    )));
                }
            }
        }
        SvcKind::Task(_) => {
            return Err(Error::Failed(format!("{} is a task", svc.name)));
        }
        SvcKind::Outside(o) => return Err(Error::Failed(o.not_ours())),
    };
    for p in &mut planned.plan.processes {
        crate::process::with_extra(&mut p.env, &e.stack().extra_env);
    }
    Ok(planned)
}

pub(crate) fn step_event(e: &Engine, name: &str, r: steps::Ran) {
    e.event(Event::new(Kind::Step, name).took(r.took).detail(r.detail));
}

/// A started unit, as [`register`] is given it: its handle, its log, and its processes' health channels.
struct Running {
    handle: Handle,
    log: RunLog,
    notify: Vec<crate::health::Channel>,
}

/// The unit runs: the machine records it (or, if the start was cancelled meanwhile, says to stop it), then it is
/// watched. Its generation.
fn register(
    e: &Engine,
    svc: &Service,
    boot: u64,
    p: &Planned,
    running: Running,
) -> Result<u64, Error> {
    let Running {
        handle,
        log,
        notify,
    } = running;
    let proxied = matches!(&svc.kind, SvcKind::Process(s) if s.proxied());
    let (always_on, idle_after) = idle_policy(p.supervised, proxied, svc.sleep);
    let unit = Unit {
        pids: handle.pids().to_vec(),
        backend: p.endpoint.backend.clone(),
        restart: p.restart,
        supervised: p.supervised,
        always_on,
        idle_after,
    };
    let (generation, ok, fx) = e.update(|c| {
        let r = c.m.register(&svc.name, boot, unit, Now::current());
        c.handles.insert(r.0, handle.clone());
        let live = c.live.entry(svc.name.clone()).or_default();
        live.endpoint = p.endpoint.clone();
        live.log = Some(log);
        live.supervised = p.supervised;
        live.health = p.plan.processes.first().and_then(|q| q.ready.clone());
        r
    });
    if ok {
        crate::health::follow(e, &svc.name, generation, &handle, notify);
    }
    doze_os::task::spawn(crate::stop::watch(
        e.clone(),
        svc.name.clone(),
        generation,
        handle,
    ));
    e.run(fx);
    if ok {
        Ok(generation)
    } else {
        Err(Error::Failed(format!(
            "{} was stopped while it was starting",
            svc.name
        )))
    }
}

/// `on_ready`: when it fails the command keeps running (the step is what is broken), but the instance is not ready.
async fn on_ready(
    e: &Engine,
    name: &str,
    boot: u64,
    log: &RunLog,
    started: Instant,
) -> Result<(), Error> {
    let steps = e.update(|c| {
        c.live
            .get(name)
            .and_then(|l| l.steps.as_ref())
            .map(|(r, _, at)| (r.clone(), at.clone()))
    });
    let Some((steps, at)) = steps.filter(|(s, _)| !s.is_empty()) else {
        return Ok(());
    };
    let ran = steps::run((e, name), (Moment::OnReady, &steps), &at, log, |r| {
        step_event(e, name, r)
    })
    .await;
    let Err(msg) = ran else {
        return Ok(());
    };
    let msg = e.shown(name).text(msg);
    let fx = e.update(|c| {
        c.m.on_ready_failed(name, boot, &msg, started.elapsed(), Now::current())
    });
    e.run(fx);
    Err(Error::Failed(format!("on_ready for \"{name}\": {msg}")))
}

/// Running but left not ready by a failed `on_ready`: run that again, and nothing else.
async fn rerun_on_ready(e: &Engine, name: &str, boot: u64) -> Result<Endpoint, Error> {
    let started = Instant::now();
    let log = e.update(|c| c.live.get(name).and_then(|l| l.log.clone()));
    let Some(log) = log else {
        // The machine hears it, so the start does not stay in flight.
        let msg = "it has no log to run on_ready against";
        let fx = e.update(|c| {
            c.m.on_ready_failed(name, boot, msg, started.elapsed(), Now::current())
        });
        e.run(fx);
        return Err(Error::Failed(format!("on_ready for \"{name}\": {msg}")));
    };
    on_ready(e, name, boot, &log, started).await?;
    let ep = e.update(|c| {
        c.live
            .get(name)
            .map(|l| l.endpoint.clone())
            .unwrap_or_default()
    });
    finish(e, name, boot, started, ep)
}

#[path = "boot_launch.rs"]
mod launch;
