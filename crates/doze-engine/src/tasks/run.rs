//! A task's run (Go's `runTask`): it is an instance like any other, so what it needs is woken and held while it runs, its
//! output is a log run and its start and end are journal events; what differs is that it decides whether it has to run,
//! ends `done`, and records how it went in the applied state.
//!
//! A stop while it runs asks the command to stop (SIGTERM, then the kill after the grace), and the run ends as Go's
//! does: `failed` in the journal and in the record ("was stopped"); the instance is asleep, as any cancelled start is.
//!
//! One deliberate difference from Go: the record is dropped just before the command starts, so a run the daemon never
//! saw end (it was killed) leaves none and the task runs again at its next trigger. Go kept the previous record, which
//! could say `done` for a migration that stopped half way.

use super::{Ask, TaskSpec, why_run};
use crate::applied::{Applied, TaskRecord};
use crate::engine::Engine;
use crate::error::Error;
use crate::events::Cause;
use crate::lifecycle::Now;
use crate::logs::RunLog;
use crate::machine::Cancel;
use crate::stack::{Endpoint, Kind, When};
use std::collections::BTreeMap;
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// What cancels a start (a stop, `off`, the shutdown).
type CancelRx = watch::Receiver<Option<Cancel>>;

/// How a run's command ended.
enum Ended {
    /// Exited 0.
    Done,
    /// Exited otherwise: its code (-1 for a signal or an overrun).
    Exit(i32),
    /// Stopped by a cancel: how it ended once asked.
    Stopped(String),
}

/// `fut`, unless the start is cancelled first (`None`; a cancel already sent wins at once).
async fn unless_cancelled<T>(cancel: &mut CancelRx, fut: impl Future<Output = T>) -> Option<T> {
    tokio::select! {
        biased;
        _ = cancel.wait_for(Option::is_some) => None,
        v = fut => Some(v),
    }
}

/// A start cancelled before its command ran: asleep, and its waiters hear the cancel's reason (`boot::spawn`).
fn cancelled_early(e: &Engine, name: &str, boot: u64) -> Error {
    let fx = e.update(|c| c.m.boot_cancelled(name, boot, Now::current()));
    e.run(fx);
    Error::Failed(String::new())
}

/// How many of a failed run's last lines its error quotes (Go's).
const QUOTE: usize = 10;

/// One read-modify-write of the state file at a time.
static RECORDS: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(crate) fn records_lock() -> std::sync::MutexGuard<'static, ()> {
    RECORDS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The tasks at work when the data they run against was deleted, each with why what it does no longer counts: the
/// run writes it in its own record when it ends ([`Engine::end_run`]), over which nothing else writes.
#[derive(Debug, Default)]
pub(crate) struct Renewed(std::sync::Mutex<std::collections::BTreeMap<String, String>>);

impl Renewed {
    fn all(&self) -> std::sync::MutexGuard<'_, std::collections::BTreeMap<String, String>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// What a run that has no `timeout` may take.
const NO_LIMIT: Duration = Duration::from_secs(7 * 24 * 3600);

impl Engine {
    /// Whether `name` is a task.
    pub fn is_task(&self, name: &str) -> bool {
        self.service(name)
            .is_ok_and(|s| matches!(s.kind, Kind::Task(_)))
    }

    /// Runs task `name` now, whatever its state (`doze task <name>`); a run already in flight is joined.
    pub async fn run_task(&self, name: &str) -> Result<(), Error> {
        if !self.is_task(name) {
            self.service(name)?;
            return Err(Error::Failed(format!("{name} is not a task")));
        }
        // A start already in flight is joined; if it decided not to run (up to date), it did not count a run, and the
        // forced run comes after it. The count is the machine's, not the record: a state file that
        // cannot be read or written must not run the task again. Bounded: each round either runs it or
        // joins another start.
        for _ in 0..3 {
            // A joined run that had already decided before this round shows in its record instead.
            let before = (self.update(|c| c.m.runs(name)), self.task_record(name));
            self.wake_inner(name, Cause::Command, When::Healthy, true)
                .await?;
            if (self.update(|c| c.m.runs(name)), self.task_record(name)) != before {
                return Ok(());
            }
        }
        Err(Error::Failed(format!(
            "{name} did not run: other starts kept deciding it was up to date"
        )))
    }

    /// The tasks of the run that need `name`, directly or through other tasks: what they did may be in its data.
    pub fn tasks_needing(&self, name: &str) -> Vec<String> {
        let stack = self.stack();
        let mut all = super::needing(&stack.nodes, name);
        all.retain(|t| stack.service(t).is_some());
        all.into_iter().collect()
    }

    /// The data of `name` is deleted, or is about to be and nothing starts on it: every task that ran against it runs again at its next trigger, whatever its
    /// record says; one at work now too, however it ends. Answers those that do so by themselves (a `manual` one only
    /// when asked for). It is on the disk once this answers.
    pub fn data_is_new(&self, name: &str) -> std::io::Result<Vec<String>> {
        let stack = self.stack();
        let (all, path) = (&stack.nodes, &stack.state_file);
        let _held = records_lock();
        let mut a = Applied::load(path)?;
        let again = super::ran_against(all, name, &a.tasks, |t| self.task_at_work(t)).again;
        let mut changed = false;
        for t in super::needing(all, name) {
            let why = format!("{name}'s data is new");
            if let Some(rec) = a.tasks.get_mut(&t) {
                rec.stale.clone_from(&why);
                changed = true;
            }
            if self.task_at_work(&t) {
                self.inner.renewed.all().insert(t, why);
            }
        }
        if changed {
            a.save(path)?;
        }
        Ok(again)
    }

    /// The tasks that ran against the data of `name`: `data_is_new` would answer its `again`. It reads the state file.
    pub fn tasks_ran_against(&self, name: &str) -> std::io::Result<super::RanAgainst> {
        let records = {
            let _held = records_lock();
            Applied::load(&self.stack().state_file)?.tasks
        };
        let at_work = |t: &str| self.task_at_work(t);
        let stack = self.stack();
        Ok(super::ran_against(&stack.nodes, name, &records, at_work))
    }

    /// What is awake and needs one of `tasks`, and is no task: it goes on without them, and they run when it is
    /// started again.
    pub fn awake_needing(&self, tasks: &[String]) -> Vec<String> {
        let stack = self.stack();
        let needs = |n: &super::Node| !n.task && n.needs.iter().any(|t| tasks.contains(t));
        let awake = |n: &&String| self.get(n).is_some_and(|i| i.state.running());
        let all = stack.nodes.iter().filter(|(_, n)| needs(n));
        all.map(|(name, _)| name).filter(awake).cloned().collect()
    }

    /// Task `name`'s run is under way: it has no record until it ends.
    fn task_at_work(&self, name: &str) -> bool {
        self.get(name)
            .is_some_and(|i| i.state == crate::state::State::Booting)
    }

    /// Records how a run of `name` ended, and with it that the data it ran against was deleted under it.
    fn end_run(&self, name: &str, mut rec: TaskRecord) {
        // Both under the lock `data_is_new` holds: it finds the run at work, or its record.
        let _held = records_lock();
        rec.stale = self.inner.renewed.all().remove(name).unwrap_or_default();
        self.keep_record(name, Some(rec));
    }

    /// How task `name` last ran.
    pub fn task_record(&self, name: &str) -> Option<TaskRecord> {
        let _held = records_lock();
        Applied::load(&self.stack().state_file)
            .ok()
            .and_then(|a| a.tasks.get(name).cloned())
    }

    /// Records (or, with `None`, forgets) how task `name` ran, keeping the rest of the state.
    pub fn set_task_record(&self, name: &str, rec: Option<TaskRecord>) {
        let _held = records_lock();
        self.keep_record(name, rec);
    }

    /// The same, for who has to know that it is written down.
    ///
    /// # Errors
    /// The state cannot be read or written.
    pub fn record_task(&self, name: &str, rec: Option<TaskRecord>) -> std::io::Result<()> {
        let _held = records_lock();
        self.try_record(name, rec)
    }

    /// The same, with the records' lock held.
    fn keep_record(&self, name: &str, rec: Option<TaskRecord>) {
        if let Err(err) = self.try_record(name, rec) {
            tracing::warn!("cannot record task \"{name}\": {err}");
        }
    }

    fn try_record(&self, name: &str, rec: Option<TaskRecord>) -> std::io::Result<()> {
        let path = &self.stack().state_file;
        let mut a = Applied::load(path)?;
        match rec {
            Some(r) => a.tasks.insert(name.into(), r),
            None => a.tasks.remove(name),
        };
        a.save(path)
    }
}

/// Start `boot` of task `name`: whether it has to run, then its needs, then its command. `force`: `doze task`. It
/// watches `cancel` itself, so a command already running is asked to stop rather than dropped.
pub(crate) async fn run(
    e: &Engine,
    name: &str,
    boot: u64,
    cause: &Cause,
    force: bool,
    mut cancel: CancelRx,
) -> Result<Endpoint, Error> {
    let decided = unless_cancelled(&mut cancel, decide(e, name, boot, cause, force)).await;
    match decided {
        None => Err(cancelled_early(e, name, boot)),
        Some(Err(err)) => Err(err),
        Some(Ok(None)) => Ok(Endpoint::default()),
        Some(Ok(Some((svc, ts, why, hash)))) => {
            let mut run = Run {
                e,
                name,
                boot,
                started: Instant::now(),
                ran_at: now_rfc3339(),
                why,
                hash,
                data: BTreeMap::new(),
            };
            run.go(&svc, &ts, cancel).await
        }
    }
}

/// Set when dropped: what a blocking hash watches to give up once the decide that wanted it is gone.
#[derive(Default)]
struct Abandon(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl Drop for Abandon {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Whether task `name` has to run: its service, spec, why and inputs hash when it does (it is then `booting`, its wake
/// journalled), `None` when it does not.
async fn decide(
    e: &Engine,
    name: &str,
    boot: u64,
    cause: &Cause,
    force: bool,
) -> Result<Option<(crate::stack::Service, Box<TaskSpec>, String, String)>, Error> {
    let svc = e.service(name)?.clone();
    let Kind::Task(ts) = &svc.kind else {
        return Err(Error::Failed(format!("{name} is not a task")));
    };
    let hash = if ts.inputs.is_empty() {
        String::new()
    } else {
        let (dir, globs) = (ts.dir.clone(), ts.inputs.clone());
        // A stop drops this future mid-hash; the guard tells the blocking read to give up rather than finish a large
        // input on a thread nothing waits for (and that the daemon's exit would wait for).
        let abandon = Abandon::default();
        let flag = abandon.0.clone();
        let hashed = doze_os::task::blocking(move || {
            super::inputs::hash_unless(&dir, &globs, &flag).map(|(h, _)| h)
        });
        match hashed.await {
            Ok(Some(h)) => h,
            Ok(None) => return Err(Error::Failed(format!("task \"{name}\" was stopped"))),
            Err(err) => {
                // Go fails the task when its inputs cannot be read.
                let fx = e.update(|c| c.m.task_skipped(name, boot, Now::current()));
                e.run(fx);
                return Err(Error::Failed(format!(
                    "task \"{name}\": reading its inputs: {err}"
                )));
            }
        }
    };
    let needed_by = match cause {
        Cause::Dependency(by) => Some(by.as_str()),
        _ => None,
    };
    let ask = if force { Ask::Forced } else { Ask::Needed };
    let last = e.task_record(name);
    let has_inputs = !ts.inputs.is_empty();
    // Up to date by its inputs, but what it makes is gone (a clean, a deleted build): it runs, or what runs the output
    // would fail to start. A manual task is still only run when asked.
    let why = why_run(ask, ts.manual, has_inputs, &hash, last.as_ref(), needed_by).or_else(|| {
        let missing = ts.missing_output().filter(|_| !ts.manual)?;
        let by = needed_by
            .map(|b| format!(" (needed by {b})"))
            .unwrap_or_default();
        Some(format!("{missing} is missing{by}"))
    });
    let why = match why {
        None if !ts.manual => match new_data(e, &svc, last.as_ref()).await {
            Ok(new) => new.map(|need| {
                let by = needed_by.map(|b| format!(" (needed by {b})"));
                format!("{need}'s data is new{}", by.unwrap_or_default())
            }),
            Err(err) => {
                let fx = e.update(|c| c.m.task_skipped(name, boot, Now::current()));
                e.run(fx);
                let words = format!("task \"{name}\": {err}");
                return Err(err.passed_on(words));
            }
        },
        why => why,
    };
    let Some(why) = why else {
        let fx = e.update(|c| c.m.task_skipped(name, boot, Now::current()));
        e.run(fx);
        return Ok(None);
    };
    let fx = e.update(|c| c.m.task_runs(name, boot, cause.clone(), &why));
    if fx.is_empty() {
        // Cancelled before it ran: nothing is dropped or started, the start ends asleep, and the
        // cancel says why (`boot::spawn`).
        return Err(cancelled_early(e, name, boot));
    }
    e.run(fx);
    tracing::info!("running task \"{name}\" ({why})…");
    let ts = ts.clone();
    Ok(Some((svc, ts, why, hash)))
}

/// What the task needs, itself or through other tasks, whose data is not what it last ran against (`last`). What is known without waking anything decides
/// when it is what the task ran against; otherwise it is woken to be sure, so that a run is for data that is there.
async fn new_data(
    e: &Engine,
    svc: &crate::stack::Service,
    last: Option<&TaskRecord>,
) -> Result<Option<String>, Error> {
    let then = last.map(|r| &r.data).cloned().unwrap_or_default();
    let mut now = BTreeMap::new();
    let stack = e.stack();
    for (name, o) in stack.outside_of(svc) {
        let known = o.data().await.unwrap_or_default();
        let data = if !known.is_empty() && then.get(name) == Some(&known) {
            known
        } else {
            let ready = o.ready().await;
            ready.map_err(|e| e.fails(name, |why| why.to_owned()))?.data
        };
        now.insert(name.to_owned(), data);
    }
    Ok(super::other_data(&then, &now).map(str::to_owned))
}

/// Wakes what the task needs, and says which data it then has in front of it, of what it needs itself and of what it needs
/// through other tasks.
async fn data_in_front(
    e: &Engine,
    svc: &crate::stack::Service,
    boot: u64,
) -> Result<BTreeMap<String, String>, Error> {
    let mut data = crate::boot::wake_needs(e, svc, boot).await?.data;
    let stack = e.stack();
    for (name, o) in stack.outside_of(svc) {
        if !data.contains_key(name) {
            let ready = o.ready().await;
            let ready = ready.map_err(|e| e.fails(name, |why| why.to_owned()))?;
            data.insert(name.to_owned(), ready.data);
        }
    }
    Ok(data)
}

/// One run that has to happen.
struct Run<'a> {
    e: &'a Engine,
    name: &'a str,
    boot: u64,
    started: Instant,
    ran_at: String,
    why: String,
    hash: String,
    /// Which data it has in front of it, known once what it needs is awake.
    data: BTreeMap<String, String>,
}

impl Run<'_> {
    async fn go(
        &mut self,
        svc: &crate::stack::Service,
        ts: &TaskSpec,
        mut cancel: CancelRx,
    ) -> Result<Endpoint, Error> {
        // What was deleted before this run woke what it needs, it does not run against.
        self.e.inner.renewed.all().remove(self.name);
        let needs = data_in_front(self.e, svc, self.boot);
        match unless_cancelled(&mut cancel, needs).await {
            // Its wake is journalled: its end is too (Go's `fail` on a cancelled `bootDeps`).
            None => return Err(self.stopped("while what it needs was starting")),
            Some(r) => self.data = r.map_err(|err| self.fail(err, 0))?,
        }
        let log = RunLog::begin(self.e.logs(), self.name).map_err(|err| {
            let msg = format!("opening the log for \"{}\": {err}", self.name);
            self.fail(Error::Failed(msg), 0)
        })?;
        // From here the command runs: a run the daemon never sees end leaves no record (the module doc).
        self.e.set_task_record(self.name, None);
        let ended = exec(self.e, self.name, ts, &log, cancel).await;
        log.close().await;
        match ended {
            Ok(Ended::Done) => Ok(self.done()),
            Ok(Ended::Stopped(how)) => Err(self.stopped(&format!("({how})"))),
            Ok(Ended::Exit(code)) => {
                let mut msg = format!("task \"{}\" failed: exit {code}", self.name);
                for line in log.recent(QUOTE) {
                    msg.push('\n');
                    msg.push_str(&line);
                }
                Err(self.fail(Error::Failed(msg), code))
            }
            Err(err) => {
                let msg = format!("task \"{}\": {err}", self.name);
                Err(self.fail(Error::Failed(msg), 0))
            }
        }
    }

    fn record(&self, result: &str, exit_code: i32) -> TaskRecord {
        TaskRecord {
            result: result.into(),
            exit_code,
            took_ms: i64::try_from(self.started.elapsed().as_millis()).unwrap_or(i64::MAX),
            ran_at: self.ran_at.clone(),
            why: self.why.clone(),
            inputs: self.hash.clone(),
            data: self.data.clone(),
            stale: String::new(),
        }
    }

    fn fail(&self, err: Error, code: i32) -> Error {
        let (name, boot) = (self.name, self.boot);
        let err = self.e.shown(name).error(err);
        self.e.end_run(name, self.record("failed", code));
        let took = self.started.elapsed();
        let fx = self
            .e
            .update(|c| c.m.task_failed(name, boot, &err, took, Now::current()));
        self.e.run(fx);
        err
    }

    /// Go's end of a run a stop cut short: recorded and journalled `failed`, "was stopped" and `how`; asleep in the table.
    fn stopped(&self, how: &str) -> Error {
        let (name, boot) = (self.name, self.boot);
        let msg = format!("task \"{name}\" was stopped {how}");
        self.e.end_run(name, self.record("failed", 0));
        let took = self.started.elapsed();
        let fx = self
            .e
            .update(|c| c.m.task_stopped(name, boot, &msg, took, Now::current()));
        self.e.run(fx);
        Error::Failed(msg)
    }

    fn done(&self) -> Endpoint {
        let (name, boot) = (self.name, self.boot);
        self.e.end_run(name, self.record("done", 0));
        let took = self.started.elapsed();
        let fx = self
            .e
            .update(|c| c.m.task_done(name, boot, took, Now::current()));
        self.e.run(fx);
        tracing::info!("task \"{name}\" done in {}", crate::spoken::duration(took));
        Endpoint::default()
    }
}

/// Runs the task's command to its end, its output into `log`; a cancel asks it to stop (SIGTERM, the kill after the
/// grace). `Err`: it could not start.
async fn exec(
    e: &Engine,
    name: &str,
    ts: &TaskSpec,
    log: &RunLog,
    mut cancel: CancelRx,
) -> Result<Ended, String> {
    let (prog, args) = ts.run.split_first().ok_or("an empty run line")?;
    let mut env = std::collections::BTreeMap::new();
    if let Some(f) = &ts.env_file {
        let vars = crate::env_at_start::read(e, name, f);
        let Some(vars) = unless_cancelled(&mut cancel, vars).await else {
            return Ok(Ended::Stopped("while its env_file was read".into()));
        };
        env = vars?.ok_or_else(|| {
            format!(
                "env_file {} does not exist; create it (often by copying .env.example), or remove env_file from the block",
                f.display()
            )
        })?;
    }
    env.extend(ts.env.clone());
    crate::process::with_extra(&mut env, &e.stack().extra_env);
    let mut cmd = doze_os::start::async_program(crate::short::program_in(prog, Some(&env)));
    cmd.args(args)
        .envs(&env)
        .current_dir(&ts.dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut tree = doze_os::tree::Tree::spawn(cmd).map_err(|err| err.to_string())?;
    let pids = e.pids(name);
    let _recorded = tree.pid().map(|pid| pids.short(pid, tree.token()));
    log.attach(&mut tree, "");
    let limit = ts.timeout.unwrap_or(NO_LIMIT);
    let waited = unless_cancelled(&mut cancel, tokio::time::timeout(limit, tree.wait())).await;
    match waited {
        Some(Ok(Ok(st))) if st.success() => Ok(Ended::Done),
        Some(Ok(Ok(st))) => Ok(Ended::Exit(st.code().unwrap_or(-1))),
        Some(Ok(Err(err))) => Err(err.to_string()),
        Some(Err(_)) => {
            let _ = tree.kill();
            let _ = tokio::time::timeout(Duration::from_secs(2), tree.wait()).await;
            Ok(Ended::Exit(-1))
        }
        None => {
            let how = match tree
                .stop(&doze_os::tree::Stop::Terminate, crate::exec::STOP_GRACE)
                .await
            {
                Ok(doze_os::tree::Stopped::Graceful(st) | doze_os::tree::Stopped::Forced(st)) => {
                    doze_os::process::exit_text(&st)
                }
                Err(err) => format!("stopping it: {err}"),
            };
            Ok(Ended::Stopped(how))
        }
    }
}

/// Now as RFC 3339 with nanoseconds, in UTC (Go wrote local time with its offset; both read either).
fn now_rfc3339() -> String {
    doze_journal::go_time(time::OffsetDateTime::now_utc())
}
