//! The plan executor (promoted from `doze-module-test::run`, which now uses this one): the processes of a plan start in
//! `after` order as doze-os trees, each gated on its readiness check, then its hooks; a failure stops what already
//! started, in reverse. What runs is then one [`Unit`]: if any of its processes exits, the rest are stopped (Go's
//! `Composite`), and every process's whole tree goes with it (Go's `StartTree`).

use crate::cut_short::CutShort;
use crate::elsewhere::Pace;
use crate::logs::RunLog;
use crate::lost_ports::LostPorts;
use crate::pidfile::Pids;
use crate::ready::{self, NotReady, Readiness};
use crate::stranger::{Answer, Other};
use doze_module_proto::msg::run::{Plan, Process, StopHow};
use doze_os::listener::Started;
use doze_os::tree::Tree;
use std::future::Future;
use std::pin::Pin;
use std::process::{ExitStatus, Stdio};
use std::task::Poll;
use std::time::Duration;

/// The running processes of one plan, in start order.
#[derive(Debug, Default)]
pub struct Unit {
    procs: Vec<(Process, Tree)>,
    /// Where its processes print; closed once they are all stopped.
    log: Option<RunLog>,
    /// Where its short commands are recorded (a module's stop command among them).
    pids: Option<Pids>,
    /// The processes a stop had to kill, and how long each had been given.
    killed: Vec<Killed>,
    /// The health channels of its processes with `notify`, until the engine takes them to read.
    notify: Vec<crate::health::Channel>,
    /// It runs, but its owner says it was not ready in its time, and what was missing.
    late: Option<String>,
    /// It is ready, and another program is who answers at its port.
    answered_by: Option<Other>,
}

/// The start order: each process after the ones it names; an unknown name or a cycle is an error (Go's `orderSpecs`,
/// a depth-first visit in declaration order).
pub fn order(plan: &Plan) -> Result<Vec<&Process>, String> {
    let mut out: Vec<&Process> = Vec::new();
    let mut on_stack: Vec<&str> = Vec::new();
    for p in &plan.processes {
        visit(plan, &p.name, &mut on_stack, &mut out)?;
    }
    Ok(out)
}

fn visit<'a>(
    plan: &'a Plan,
    name: &'a str,
    on_stack: &mut Vec<&'a str>,
    out: &mut Vec<&'a Process>,
) -> Result<(), String> {
    let Some(p) = plan.processes.iter().find(|p| p.name == name) else {
        return Err(format!("spawn spec depends on unknown spec \"{name}\""));
    };
    if on_stack.contains(&name) {
        return Err(format!("spawn spec dependency cycle at \"{name}\""));
    }
    if out.iter().any(|d| d.name == name) {
        return Ok(());
    }
    on_stack.push(name);
    for a in &p.after {
        visit(plan, a, on_stack, out)?;
    }
    on_stack.pop();
    out.push(p);
    Ok(())
}

/// Spawns one process, its output pumped into `log`; in a plan of several, each line says which one printed it
/// (`o:<name>`, as Go).
fn spawn_one(
    p: &Process,
    log: &RunLog,
    several: bool,
) -> Result<(Tree, Option<crate::health::Channel>), String> {
    let mut cmd = doze_os::start::async_program(crate::short::program_in(&p.program, Some(&p.env)));
    cmd.args(&p.args)
        .envs(&p.env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(d) = &p.dir {
        cmd.current_dir(d);
    }
    // A process that reports its health gets a channel of its own in place of a null stdin (minor 6).
    let pending = if p.notify {
        let ch = doze_os::channel::attach(&mut cmd);
        Some(ch.map_err(|e| format!("a health channel for \"{}\": {e}", p.name))?)
    } else {
        None
    };
    let mut tree = Tree::spawn(cmd).map_err(|e| format!("starting \"{}\": {e}", p.name))?;
    let notify = pending
        .zip(tree.pid())
        .map(|(pending, pid)| crate::health::Channel {
            process: p.name.clone(),
            pid,
            pending,
        });
    let part = if several {
        format!(":{}", p.name)
    } else {
        String::new()
    };
    log.attach(&mut tree, &part);
    Ok((tree, notify))
}

/// Runs a hook (program and arguments) in the process's folder and environment, its output into the log as `s:hook`;
/// a failure quotes that output (Go's `<name> hook "<line>": exit status 1: <output>`).
async fn run_hook(
    p: &Process,
    hook: &[String],
    log: &RunLog,
    (pids, cut): (Option<&Pids>, Option<&CutShort>),
) -> Result<(), String> {
    let capture = crate::logs::Capture::default();
    let stream = format!("{}hook", doze_logstore::STEP_PREFIX);
    let short = crate::short::Short {
        argv: hook,
        env: Some(&p.env),
        dir: p.dir.as_deref().map(std::path::Path::new),
        out: Some((log, &stream)),
        capture: Some(&capture),
        cut,
    };
    let ran = crate::short::run(short, crate::steps::STEP_LIMIT, pids).await;
    ran.map_err(|e| {
        let out = capture.text();
        let line = hook.join(" ");
        let msg = format!("{} hook \"{line}\": {e}", p.name);
        match out.trim() {
            "" => msg,
            out => format!("{msg}: {out}"),
        }
    })
}

/// Why a plan did not start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartError {
    pub message: String,
    /// A readiness check ran out of time (Go's `fault.Timeout`).
    pub timeout: bool,
    /// The `$PORT` the engine gave the process that died, taken by something else before the process could bind it
    /// (`ports::lost`): the start is worth making again on another port.
    pub lost_port: Option<u16>,
}

impl From<String> for StartError {
    fn from(message: String) -> StartError {
        StartError {
            message,
            timeout: false,
            lost_port: None,
        }
    }
}

/// Starts every process of `plan`, each ready (within `budget`) before the next, running its hooks after it. With
/// `pids`, each process is recorded as it is spawned and each hook or exec probe while it runs (a host killed during
/// a slow start must leave nothing unrecorded). On any failure, what started is stopped again and the error quotes the
/// log's last lines.
pub async fn start(
    plan: &Plan,
    log: &RunLog,
    budget: Duration,
    pids: Option<&Pids>,
) -> Result<Unit, StartError> {
    start_granted(plan, log, budget, pids, Of::default())
        .await
        .map(Starting::ready)
}

/// What the engine's own starts say beside the plan ([`start_granted`]).
#[derive(Default, Clone, Copy)]
pub struct Of<'o, 'a> {
    /// The loopback port the engine granted the plan (its endpoint's `127.0.0.1:N`): with `$PORT`, the only port whose
    /// loss makes [`StartError::lost_port`]. Ports the process's arguments merely name (a dependency's
    /// `--db 127.0.0.1:5432`) are not the engine's grant and are never "lost" (#190).
    pub granted: Option<u16>,
    /// Who says when its process is ready in place of its check, for a plan of one whose readiness something else owns:
    /// one that is late then is not stopped, and the unit says so ([`Unit::late`]).
    pub owner: Option<&'o dyn Readiness>,
    /// Where a start that is dropped halfway leaves what it had started; without it that is killed.
    pub left: Option<&'a GivenUp>,
    /// Where it leaves a hook that ran then.
    pub cut: Option<&'a CutShort>,
    /// The ports that earlier tries of this start lost.
    pub lost: Option<&'o LostPorts>,
}

impl std::fmt::Debug for Of<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Of")
            .field("granted", &self.granted)
            .field("owned", &self.owner.is_some())
            .field("left", &self.left)
            .field("cut", &self.cut)
            .field("lost", &self.lost)
            .finish()
    }
}

/// [`start`], with what the engine knows `of` it.
pub async fn start_granted<'a>(
    plan: &Plan,
    log: &RunLog,
    budget: Duration,
    pids: Option<&Pids>,
    of: Of<'_, 'a>,
) -> Result<Starting<'a>, StartError> {
    let Of {
        granted,
        owner,
        left,
        cut,
        lost,
    } = of;
    let lost = (lost, std::time::SystemTime::now());
    let ordered = order(plan)?;
    if ordered.is_empty() {
        return Err(StartError::from("spawn plan has no specs".to_string()));
    }
    let unit = Unit {
        log: Some(log.clone()),
        pids: pids.cloned(),
        ..Unit::default()
    };
    let mut unit = Starting::new(unit, left);
    let several = ordered.len() > 1;
    for p in ordered {
        let tree = match spawn_one(p, log, several) {
            Ok((t, notify)) => {
                unit.notify.extend(notify);
                t
            }
            Err(e) => {
                unit.stop(Grace::Declared).await;
                return Err(e.into());
            }
        };
        unit.procs.push((p.clone(), tree));
        if let Some(rec) = pids {
            // One that a later daemon could not find would run on, and a second be started on its data.
            if let Err(why) = rec.write_records(&unit.records()) {
                unit.stop(Grace::Declared).await;
                return Err(why.into());
            }
        }
        match gate(
            &mut unit,
            p,
            log,
            budget,
            (pids, cut),
            (owner, granted, lost),
        )
        .await
        {
            Ok(by) => unit.answered_by = by.or(unit.answered_by.take()),
            Err(Gate::Failed(e)) => {
                unit.stop(Grace::Declared).await;
                return Err(e);
            }
            // Left to run: it may be in the middle of setting itself up.
            Err(Gate::NotReady(e @ NotReady::Late(_))) if !several => {
                unit.late = Some(not_ready(&p.name, &e, "", log));
            }
            Err(Gate::NotReady(e)) => {
                // Asked before the stop, while the app is still up to be looked at (Go's order).
                let hint = trap_hint(&mut unit, p, &e).await;
                // Stopped first, as Go's `stopAll`: the pumps drain and the run closes, so the quote has the process's
                // last words, a line without its newline included.
                unit.stop(Grace::Declared).await;
                return Err(StartError {
                    message: not_ready(&p.name, &e, &hint, log),
                    timeout: e.timed_out(),
                    // Of one whose readiness another engine owns, that engine has the port, and another start is given the
                    // same: a container that is still up would be "started again" for nothing.
                    lost_port: owner.is_none().then(|| lost_port(p, &e, granted)).flatten(),
                });
            }
        }
    }
    Ok(unit)
}

/// The ports lost before, and when this try began.
type Lost<'a> = (Option<&'a LostPorts>, std::time::SystemTime);

/// Why a process did not pass its gate.
enum Gate {
    /// Its check did not pass: quoted once the unit is stopped.
    NotReady(NotReady),
    Failed(StartError),
}

async fn gate(
    unit: &mut Unit,
    p: &Process,
    log: &RunLog,
    budget: Duration,
    (pids, cut): (Option<&Pids>, Option<&CutShort>),
    (owner, granted, lost): (Option<&dyn Readiness>, Option<u16>, Lost<'_>),
) -> Result<Option<Other>, Gate> {
    // One of its processes may answer for another.
    let trees: Vec<Started> = unit.procs.iter().filter_map(|(_, t)| started(t)).collect();
    let Some((_, tree)) = unit.procs.last_mut() else {
        return Err(Gate::Failed(StartError::from(
            "nothing started".to_string(),
        )));
    };
    let elsewhere = says_elsewhere(p, tree.pid());
    // Whose readiness something else owns has its port from there.
    let at = crate::stranger::asked_at(p.ready.as_ref(), given_ports(p, granted));
    let at = at.filter(|_| owner.is_none());
    let mut alive = || matches!(tree.running(), Ok(true));
    let ready = async {
        let until = std::time::Instant::now() + budget;
        loop {
            let left = until.saturating_duration_since(std::time::Instant::now());
            let check = p.ready.as_ref();
            match ready::wait_owned(owner, check, left, Some(log), pids, &mut alive).await {
                Err(NotReady::Timeout(_)) => return Err(NotReady::Timeout(budget)),
                said => said?,
            }
            let Some(port) = at else {
                return Ok(None);
            };
            match crate::stranger::answered(port, p, &trees, lost, &mut alive).await? {
                Answer::Its => return Ok(None),
                Answer::Other(by) => return Ok(Some(by)),
                Answer::Gone => {}
            }
        }
    };
    tokio::pin!(ready);
    let by = tokio::select! {
        biased;
        ready = &mut ready => ready,
        () = elsewhere => ready.await,
    }
    .map_err(Gate::NotReady)?;
    for hook in &p.hooks {
        run_hook(p, hook, log, (pids, cut))
            .await
            .map_err(|e| Gate::Failed(e.into()))?;
    }
    Ok(by)
}

fn started(tree: &Tree) -> Option<Started> {
    Some(Started {
        pid: tree.pid()?,
        token: tree.token().to_owned(),
    })
}

/// Says once that `p`, which is waited for at the port doze gave it, listens on others. It never comes back for one that does
/// not, nor for one whose check asks for something else.
async fn says_elsewhere(p: &Process, pid: Option<u32>) {
    use doze_module_proto::msg::run::Ready;
    let port = crate::porttrap::env_port(&p.env);
    let at_port = match &p.ready {
        Some(Ready::Tcp(at) | Ready::Http(at)) => at.contains(&format!(":{port}")),
        _ => false,
    };
    let Some(pid) = pid.filter(|_| port != 0 && at_port) else {
        return std::future::pending().await;
    };
    let said = crate::porttrap::elsewhere(pid, port, Pace::USUAL).await;
    tracing::warn!("{} is not ready yet: {said}", p.name);
}

fn not_ready(name: &str, e: &NotReady, hint: &str, log: &RunLog) -> String {
    let mut msg = match e {
        // Its owner's own sentence, which begins `not ready within`.
        NotReady::Late(why) => format!("{name} {why}"),
        _ => format!("{name} not ready: {e}"),
    };
    if !hint.is_empty() {
        msg.push_str(". ");
        msg.push_str(hint);
    }
    // Go quotes the newest run's last 200 lines.
    let tail = log.recent(200).join("\n");
    let tail = tail.trim();
    if !tail.is_empty() {
        msg.push('\n');
        msg.push_str(tail);
    }
    msg
}

/// The port trap's hint for a process whose check timed out while it still ran with a `$PORT` doze gave it.
async fn trap_hint(unit: &mut Unit, p: &Process, e: &NotReady) -> String {
    let port = crate::porttrap::env_port(&p.env);
    if port == 0 || !matches!(e, NotReady::Timeout(_)) {
        return String::new();
    }
    let Some((_, tree)) = unit.procs.last_mut() else {
        return String::new();
    };
    let Some(pid) = tree.pid().filter(|_| matches!(tree.running(), Ok(true))) else {
        return String::new();
    };
    match crate::porttrap::listening(pid).await {
        Some(ports) => crate::porttrap::hint(&p.name, port, &ports),
        None => String::new(),
    }
}

/// The port a process that died while starting (or in whose place another program answered) was given, when something else holds it now (asked once its tree
/// is stopped, so the holder is not the process): it lost the race between the engine's probe and its own bind.
/// An app is given `$PORT`; a module's engine is given its granted address in its arguments (echo's
/// `--listen tcp:127.0.0.1:N`), which went unchecked: an engine whose port was taken failed its start instead of
/// being started again (daemon_catalog on macOS, merge-queue run 46120552141). That grant is passed in (`granted`),
/// not read back from the arguments, which can name other addresses too.
fn lost_port(p: &Process, e: &NotReady, granted: Option<u16>) -> Option<u16> {
    if !matches!(
        e,
        NotReady::ExitedDuringStartup | NotReady::ExitedImmediately | NotReady::Taken(_)
    ) {
        return None;
    }
    given_ports(p, granted).find(|&port| crate::ports::lost(port))
}

/// The ports a process was given: its `$PORT`, and the port the engine granted its plan.
fn given_ports(p: &Process, granted: Option<u16>) -> impl Iterator<Item = u16> {
    let env = Some(crate::porttrap::env_port(&p.env)).filter(|&port| port != 0);
    let granted = granted.filter(|&port| port != 0 && Some(port) != env);
    env.into_iter().chain(granted)
}

#[path = "exec_given_up.rs"]
mod given_up;
pub use given_up::{GivenUp, Starting};
#[path = "exec_stop.rs"]
mod stopping;
pub use stopping::{Grace, Killed, MAX_STOP_GRACE, STOP_GRACE, Why};

impl Unit {
    /// The first process's pid (the unit's, as Go's `Composite.PID`).
    pub fn pid(&self) -> u32 {
        self.procs.first().and_then(|(_, t)| t.pid()).unwrap_or(0)
    }

    /// The health channels of its processes with `notify` (once): the engine reads them while the unit runs.
    pub fn take_notify(&mut self) -> Vec<crate::health::Channel> {
        std::mem::take(&mut self.notify)
    }

    /// Every process as the pidfile records it: its pid, and how a later sweep should ask it to stop. A stop command is
    /// not recorded (the sweep asks such a process with SIGTERM).
    pub fn records(&self) -> Vec<crate::pidfile::Record> {
        self.procs
            .iter()
            .filter_map(|(p, t)| {
                let ask = match p.stop {
                    Some(StopHow::Interrupt) => doze_os::process::Ask::Interrupt,
                    _ => doze_os::process::Ask::Terminate,
                };
                Some(crate::pidfile::Record {
                    pid: t.pid()?,
                    ask,
                    grace: Grace::Declared.of(p),
                    token: t.token().to_owned(),
                })
            })
            .collect()
    }

    /// What was missing, when it runs but was not ready in its time.
    pub fn late(&self) -> Option<&str> {
        self.late.as_deref()
    }

    /// The program that answers at its port, when that is another and may do so for it.
    pub fn answered_by(&self) -> Option<&Other> {
        self.answered_by.as_ref()
    }

    /// The pids of every process, for the pidfile sweep.
    pub fn pids(&self) -> Vec<u32> {
        self.procs.iter().filter_map(|(_, t)| t.pid()).collect()
    }

    /// Waits until any process exits; how it ended.
    pub async fn wait_any(&mut self) -> std::io::Result<ExitStatus> {
        let mut waits: Vec<Pin<Box<dyn Future<Output = std::io::Result<ExitStatus>> + Send + '_>>> =
            self.procs
                .iter_mut()
                .map(|(_, t)| Box::pin(t.wait()) as _)
                .collect();
        if waits.is_empty() {
            return Err(std::io::Error::other("an empty unit"));
        }
        std::future::poll_fn(|cx| {
            for w in &mut waits {
                if let Poll::Ready(r) = w.as_mut().poll(cx) {
                    return Poll::Ready(r);
                }
            }
            Poll::Pending
        })
        .await
    }

    /// Kills every tree now (after an exit: whatever the exited process left behind goes too).
    pub fn kill(&mut self) {
        // A reaped leader's group id may belong to someone else now: only trees whose leader is not reaped.
        for (_, t) in self
            .procs
            .iter_mut()
            .rev()
            .filter(|(_, t)| t.pid().is_some())
        {
            let _ = t.kill();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(name: &str, after: &[&str]) -> Process {
        Process {
            name: name.into(),
            program: "x".into(),
            args: vec![],
            env: Default::default(),
            dir: None,
            after: after.iter().map(|s| (*s).to_string()).collect(),
            ready: None,
            hooks: vec![],
            stop: None,
            stop_grace_ms: None,
            notify: false,
        }
    }

    /// A module engine's port is its grant, not `$PORT`: both count as the port it was given; other loopback
    /// addresses in its arguments do not.
    #[test]
    fn the_ports_given_are_port_and_the_grant() {
        let mut p = proc("engine", &[]);
        p.args = vec![
            "--listen".into(),
            "tcp:127.0.0.1:24680".into(),
            "--other".into(),
            "unix:/tmp/x".into(),
        ];
        p.env.insert("PORT".into(), "13579".into());
        assert_eq!(
            given_ports(&p, Some(24680)).collect::<Vec<_>>(),
            [13579, 24680]
        );
        assert_eq!(given_ports(&p, None).collect::<Vec<_>>(), [13579]);
    }

    /// An engine that died because the port it was granted in its arguments is held by something else is worth
    /// starting again; one whose port is free, or that timed out, is not.
    #[test]
    fn a_granted_port_taken_meanwhile_is_lost() {
        let port = crate::ports::free_port().unwrap();
        let mut p = proc("engine", &[]);
        p.args = vec!["--listen".into(), format!("tcp:127.0.0.1:{port}")];
        let g = Some(port);
        assert_eq!(lost_port(&p, &NotReady::ExitedDuringStartup, g), None);
        let _thief = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
        assert_eq!(lost_port(&p, &NotReady::ExitedDuringStartup, g), Some(port));
        assert_eq!(lost_port(&p, &NotReady::ExitedImmediately, g), Some(port));
    }

    /// An app whose arguments name a dependency's address (`--db 127.0.0.1:N`, held by the dependency) did not lose
    /// its port when it dies starting: that address is not its grant, so it is not started again (#190).
    #[test]
    fn a_dependency_address_in_the_arguments_is_not_a_lost_port() {
        let db = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let db_port = db.local_addr().unwrap().port();
        let own = crate::ports::free_port().unwrap();
        let mut p = proc("app", &[]);
        p.args = vec!["--db".into(), format!("127.0.0.1:{db_port}")];
        p.env.insert("PORT".into(), own.to_string());
        assert_eq!(
            lost_port(&p, &NotReady::ExitedDuringStartup, Some(own)),
            None
        );
        assert_eq!(lost_port(&p, &NotReady::ExitedImmediately, None), None);
    }

    #[test]
    fn order_follows_after_in_declaration_order() {
        let plan = Plan {
            processes: vec![proc("c", &["b"]), proc("a", &[]), proc("b", &["a"])],
        };
        let names: Vec<_> = order(&plan)
            .unwrap()
            .iter()
            .map(|p| p.name.clone())
            .collect();
        assert_eq!(names, ["a", "b", "c"]);
    }

    #[test]
    fn order_names_the_cycle_and_the_unknown() {
        let cyc = Plan {
            processes: vec![proc("a", &["b"]), proc("b", &["a"])],
        };
        assert_eq!(
            order(&cyc).err().unwrap(),
            "spawn spec dependency cycle at \"a\""
        );
        let unknown = Plan {
            processes: vec![proc("a", &["zz"])],
        };
        assert_eq!(
            order(&unknown).err().unwrap(),
            "spawn spec depends on unknown spec \"zz\""
        );
    }
}
