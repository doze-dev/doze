//! The unary ops (Go's `server.go` dispatch and `daemon/handler.go`): each answers with one [`Response`]. Each runs
//! as a task on the daemon's runtime, and to its end: a client that goes away does not abort a wake (Go ran them on
//! the daemon's context). Nothing here may block a worker (there are two, and they supervise every service): disk work
//! goes to the blocking threads.

use crate::Daemon;
use crate::container::Asked;
use crate::view::{self, go_duration};
use doze_control::{Op, Response, Timestamp, fault};
use doze_engine::{Cause, Error};

/// What `logs` reads when the request does not say (Go's `logBacklog`).
const LOG_BACKLOG: usize = 200;
/// The most lines one `logs` answer, or one instance's backlog in a follow, carries, whatever it asks for: the app
/// asks for 400 (`doze_desk::BACKLOG`), the CLI for what `--tail` says (200 when it does not). The store keeps 10 MiB
/// per instance, so a run rarely has more; an answer holds them all in memory, and a blocking thread reads them.
pub(crate) const LOG_MOST: usize = 10_000;

pub(crate) async fn answer(d: &Daemon, req: &doze_control::Request) -> Response {
    let Some(op) = req.known_op() else {
        return failed(&format!("unknown op: {}", req.op), "");
    };
    // A read changes nothing, and is answered also while the daemon ends.
    if reads(op) || matches!(op, Op::ShareStop | Op::GiveWay) {
        return act(d, op, req).await;
    }
    let Some(_inside) = d.inner.door.enter() else {
        return failed(crate::share::leaving(d), fault::LEAVING);
    };
    let done = asked(d, op, req).await;
    // It was told to stop meanwhile, and that is why, or may be: the next daemon says how it is.
    if !done.ok && twice(op) && d.inner.door.is_shut() {
        return failed(crate::share::leaving(d), fault::LEAVING);
    }
    done
}

async fn asked(d: &Daemon, op: Op, req: &doze_control::Request) -> Response {
    if d.inner.host.is_some() && !req.db.is_empty() {
        let mut done = match crate::share::of_its_own(d, op, req).await {
            Some(done) => done,
            None => act(d, op, req).await,
        };
        done.error = crate::share::in_its_words(&req.db, &done.error);
        return done;
    }
    act(d, op, req).await
}

async fn act(d: &Daemon, op: Op, req: &doze_control::Request) -> Response {
    let done = match op {
        Op::Status => return status(d).await,
        Op::Reach => return crate::not_ours::reach(d).await,
        Op::Logs => return logs(d, req).await,
        Op::Up => up(d, &req.db).await,
        Op::Boot | Op::Wake => wake(d, &req.db).await,
        Op::Down | Op::Sleep => down(d, &req.db).await,
        Op::Restart => restart(d, &req.db).await,
        Op::Task => d.engine().run_task(&req.db).await,
        Op::KeepAwake | Op::Pin => pin(d, &req.db),
        Op::Off | Op::On => off(d, &req.db, op == Op::Off).await,
        Op::Apply => d.engine().sync(target(&req.db)).await.map(|_| ()),
        Op::Destroy => d.engine().destroy(target(&req.db)).await,
        Op::Reset => return crate::admin::reset(d, &req.db, req.agreed.clone()).await,
        Op::ResetPlan => return crate::reset_plan::answer(d, &req.db).await,
        Op::Data => return crate::data::answer(d, &req.names).await,
        Op::Holding => return crate::hold::holding(d, &req.input),
        Op::Release => return crate::hold::release(d, &req.input).await,
        Op::AsItIs => return crate::admin::as_it_is(d, &req.db).await,
        Op::Judge => return crate::judge::judge(d, &req.db).await,
        Op::Restored => return crate::restores::restored(d).await,
        Op::Resources => return crate::admin::resources(d, &req.db).await,
        Op::Admin => return crate::admin::admin(d, req).await,
        Op::Plan => return plan(d, &req.db).await,
        Op::Lint => return crate::lint::lint(d, &req.input).await,
        Op::Outputs => return crate::not_ours::outputs(d).await,
        Op::Value => return crate::blocks::value(d, req).await,
        Op::Children => return crate::blocks::children(d, req).await,
        Op::Reread => return crate::reread::reread(d).await,
        Op::ShareJoin | Op::ShareReady | Op::ShareKeep | Op::ShareQuiet => {
            return crate::share::answer(d, op, req.share.as_ref()).await;
        }
        Op::ShareStop => return crate::share::stop(d, req.build.as_ref()),
        Op::GiveWay => return crate::came_back::give_way(d),
        Op::Remove => return crate::share::remove(d, req).await,
        // Streams and cancel are the session's.
        Op::Subscribe | Op::Events | Op::Cancel | Op::Hold => {
            return failed(&format!("unknown op: {}", req.op), "");
        }
    };
    match done {
        Ok(()) => Response {
            ok: true,
            ..Response::default()
        },
        Err(err) => failed(&err.to_string(), code(&err)),
    }
}

/// The ops that may be asked of the next daemon although this one began them: done twice they are as done once. What
/// deletes or runs something is not one, and its failure is told as it is.
fn twice(op: Op) -> bool {
    matches!(
        op,
        Op::Up
            | Op::Boot
            | Op::Wake
            | Op::Down
            | Op::Sleep
            | Op::Restart
            | Op::Off
            | Op::On
            | Op::ShareJoin
            | Op::ShareReady
            | Op::ShareKeep
            | Op::ShareQuiet
    )
}

/// The ops that change nothing.
fn reads(op: Op) -> bool {
    matches!(
        op,
        Op::Status
            | Op::Reach
            | Op::Logs
            | Op::Resources
            | Op::Data
            | Op::Holding
            | Op::Release
            | Op::Plan
            | Op::Lint
            | Op::Outputs
            | Op::Value
            | Op::Children
            | Op::Subscribe
            | Op::Events
            | Op::Cancel
    )
}

fn target(db: &str) -> Option<&str> {
    (!db.is_empty()).then_some(db)
}

/// Go's `fault` kind for an engine error; `failed` is left out on the wire.
pub(crate) fn code(err: &Error) -> &'static str {
    match err {
        Error::NotDeclared { .. } => fault::NOT_FOUND,
        Error::Timeout(_) => fault::TIMEOUT,
        _ => "",
    }
}

pub(crate) fn failed(error: &str, code: &str) -> Response {
    Response {
        ok: false,
        error: error.into(),
        code: code.into(),
        ..Response::default()
    }
}

pub(crate) async fn status(d: &Daemon) -> Response {
    d.look_at_names().await;
    let e = d.engine();
    let mut views = view::snapshot(e, &d.labels(), &d.inner.containers.now(), &d.around());
    crate::meters::fill(d, &mut views).await;
    // A `stat` per client: on a blocking thread.
    let owned = d.clone();
    let filled = doze_os::task::blocking(move || {
        crate::client::fill_paths(&owned, &mut views);
        views
    })
    .await;
    // Not an empty list said to be the stack: an error the caller shows.
    let views = match filled {
        Ok(v) => v,
        // It never began: this daemon was told to stop. Whoever asks for shared containers asks the next one.
        Err(e) if e.is_cancelled() && d.inner.host.is_some() => {
            return failed(crate::share::leaving(d), fault::LEAVING);
        }
        Err(e) => return failed(&format!("reading the instances failed: {e}"), ""),
    };
    Response {
        ok: true,
        listen: d.inner.info.listen.clone(),
        idle_timeout: e
            .stack()
            .idle_timeout
            .map_or(doze_control::GoDuration(0), go_duration),
        stack: e.stack().name.clone(),
        dir: d.inner.info.dir.clone(),
        loaded: d
            .inner
            .info
            .loaded
            .map_or_else(Timestamp::zero, Timestamp::from_system_time),
        reread: d.reread_at(),
        instances: views,
        ..Response::default()
    }
}

/// What `apply` would change (the `plan` op).
async fn plan(d: &Daemon, db: &str) -> Response {
    match d.engine().plan(target(db)).await {
        Ok(planned) => Response {
            ok: true,
            changes: planned
                .into_iter()
                .flat_map(|(instance, changes)| {
                    changes
                        .into_iter()
                        .map(move |(c, o)| doze_control::ChangeView {
                            instance: instance.clone(),
                            change: c.as_str().into(),
                            kind: o.kind,
                            name: o.name,
                        })
                })
                .collect(),
            ..Response::default()
        },
        Err(err) => failed(&err.to_string(), code(&err)),
    }
}

pub(crate) fn paused(d: &Daemon, name: &str) -> bool {
    d.label(name).is_some_and(|l| l.paused)
}

pub(crate) async fn wake(d: &Daemon, name: &str) -> Result<(), Error> {
    if name.is_empty() {
        // No name is every one, as for sleep: the app's Wake all and the palette's "Wake everything" send it. It was
        // refused as an undeclared instance "", so Sleep all had no way back but a wake per service.
        return up(d, "").await;
    }
    if paused(d, name) {
        return Err(Error::Failed(format!(
            "instance \"{name}\" is disabled (enabled = false); enable it in the config to wake it"
        )));
    }
    crate::reopen::taken(d).await;
    aligned(d, name).await;
    woken(d, name).await
}

/// `name` awake. One that a backup or a restore keeps off is not told to be turned on.
async fn woken(d: &Daemon, name: &str) -> Result<(), Error> {
    loop {
        return match d.engine().wake(name, Cause::Command).await {
            Ok(_) => Ok(()),
            Err(Error::Off(off)) if crate::hold::over(d, &off).await => continue,
            Err(err @ Error::Off(_)) => Err(crate::hold::kept(d, name).map_or(err, Error::Failed)),
            Err(err) => Err(err),
        };
    }
}

/// A container block's instance brought to the engine's phase, looked at now, before a verb decides anything on it:
/// the stack keeps no awake or asleep of its own for it (`crate::container::truth`). Nothing for any other block.
pub(crate) async fn aligned(d: &Daemon, name: &str) {
    crate::container::align(d.engine(), &d.inner.containers.now(), name, true).await;
}

/// Go's `Up`: one instance, or every one the config has not paused, in the config's order.
async fn up(d: &Daemon, name: &str) -> Result<(), Error> {
    // The system's resolver agreeing with the zone first: a stale "no such name" crashes an app at boot.
    crate::settle::settle(d).await;
    crate::reopen::taken(d).await;
    if !name.is_empty() {
        aligned(d, name).await;
        return woken(d, name).await;
    }
    let names: Vec<String> = d
        .engine()
        .stack()
        .services
        .iter()
        .map(|s| s.name.clone())
        .filter(|n| !paused(d, n))
        .collect();
    for n in names {
        aligned(d, &n).await;
        woken(d, &n).await?;
    }
    Ok(())
}

async fn down(d: &Daemon, name: &str) -> Result<(), Error> {
    if let Some(kept) = &d.inner.kept {
        kept.put_to_sleep(d.engine(), name).await;
    }
    let waiting = &d.inner.waiting;
    waiting.put_to_sleep(name).await;
    let done = stopped(d, name).await;
    waiting.put_to_sleep(name).await;
    if let Some(kept) = &d.inner.kept {
        kept.slept(d.engine(), name);
    }
    done
}

async fn stopped(d: &Daemon, name: &str) -> Result<(), Error> {
    if name.is_empty() {
        d.engine().stop_all(Cause::Command).await;
        for p in d.inner.containers.now().iter() {
            checked(d, &p.want().block, Asked::Sleep).await?;
        }
        return Ok(());
    }
    // What the engine has it doing decides the rest (`checked`): asleep there is done; awake there, whatever the
    // stack's instance said, it is put to sleep there. Never a no-op on the stack's own picture.
    d.engine().stop(name, Cause::Command).await?;
    checked(d, name, Asked::Sleep).await
}

/// A container block's sleep or off, checked in the engine: the verb is done when the engine says so, not when the
/// stack's own picture does (`crate::container::truth`).
async fn checked(d: &Daemon, name: &str, asked: Asked) -> Result<(), Error> {
    crate::container::after_verb(d.engine(), &d.inner.containers.now(), name, asked)
        .await
        .map_err(Error::Failed)
}

async fn restart(d: &Daemon, name: &str) -> Result<(), Error> {
    crate::reopen::taken(d).await;
    aligned(d, name).await;
    d.engine().stop(name, Cause::Command).await?;
    woken(d, name).await
}

fn pin(d: &Daemon, name: &str) -> Result<(), Error> {
    if name.is_empty() {
        return Err(Error::Failed("keepawake needs an instance name".into()));
    }
    let pinned = d.engine().toggle_pin(name)?;
    if let Some(kept) = &d.inner.kept {
        kept.pinned(name, pinned);
    }
    Ok(())
}

/// `doze off` and `doze on`. Each holds the name while it runs, as a reset does: an on during work on
/// the instance's data would put it back into the run under the work, and an off would be undone at its end, so
/// both are refused then, with what is under way.
pub(crate) async fn off(d: &Daemon, name: &str, off: bool) -> Result<(), Error> {
    if name.is_empty() {
        return Err(Error::Failed("off and on need an instance name".into()));
    }
    let doing = if off { "turned off" } else { "turned on" };
    let _held = d.claim(name, doing).map_err(Error::Failed)?;
    let half = crate::admin::half_reset(d, name);
    // Of one that a reset left half done: what the person says now is what it goes back to.
    {
        let mut before = crate::lock(&d.inner.before_reset);
        if half.is_some() || before.contains_key(name) {
            before.insert(name.to_owned(), off);
        }
    }
    if let Some(why) = half.filter(|_| !off) {
        return Err(Error::Failed(format!("{name} is not turned on: {why}")));
    }
    d.engine().set_off(name, off).await?;
    if let Some(kept) = &d.inner.kept {
        kept.off(name, off);
    }
    if let Some(shares) = &d.inner.shares {
        shares.keep_off(name, off).await.map_err(Error::Failed)?;
    }
    if off {
        return checked(d, name, Asked::Off).await;
    }
    Ok(())
}

/// Go's `LogLines`: the last lines of one run (the latest when `run` is 0), as frames and as plain lines.
async fn logs(d: &Daemon, req: &doze_control::Request) -> Response {
    let e = d.engine();
    let name = req.db.as_str();
    if e.stack().service(name).is_none() {
        let err = Error::NotDeclared {
            name: name.into(),
            config: e.stack().config_name.clone(),
        };
        return failed(&err.to_string(), fault::NOT_FOUND);
    }
    let n = usize::try_from(req.tail)
        .ok()
        .filter(|n| *n > 0)
        .unwrap_or(LOG_BACKLOG)
        .min(LOG_MOST);
    // Read from disk: on a blocking thread.
    let (store, inst, run) = (e.logs().clone(), name.to_owned(), req.run);
    let tail = match doze_os::task::blocking(move || store.tail(&inst, run, n)).await {
        Ok(t) => t,
        Err(err) => return failed(&err.to_string(), ""),
    };
    match tail {
        Ok(lines) => {
            let log: Vec<_> = lines.iter().map(crate::topics::log_frame).collect();
            Response {
                ok: true,
                lines: log.iter().map(|l| l.line.clone()).collect(),
                log,
                ..Response::default()
            }
        }
        Err(err) => failed(&err.to_string(), ""),
    }
}
