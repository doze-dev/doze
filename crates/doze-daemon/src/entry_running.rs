//! What the daemon runs beside serving (the module pool's reaper), and its stop: the engine's shutdown, in a hurry
//! when it is asked to stop a second time, and the lines it says on the way.

use crate::catalog::Catalog;
use crate::say::say;
use std::sync::Arc;

/// Stops module processes nothing has called for a while: sleeps until the first could be due (the pool's idle limit
/// with none running), not on a fixed 30 s tick. The floor keeps a pass that stops nothing from repeating at once.
pub(super) async fn reap_modules(catalog: Arc<Catalog>) {
    const FLOOR: std::time::Duration = std::time::Duration::from_secs(1);
    loop {
        let wait = catalog.pool.next_reap().await.max(FLOOR);
        tokio::time::sleep(wait).await;
        catalog.pool.reap_idle().await;
    }
}

/// Stops what a daemon of this stack that was killed left running, and says what it found. Each leftover is asked to
/// stop and given its grace, so a database writes what it holds; the new daemon then starts each from its data, as
/// after any stop. A leftover is never kept running: its output went to the dead daemon, and an app was reached on a
/// port only that daemon knew.
pub(super) async fn stop_leftovers(stack: &super::Assembled) {
    let (engine, cfg) = (&stack.engine, &stack.cfg);
    // Each line reaches the log as it is said: whoever started this daemon waits on its log, and a database that
    // takes its time to stop must not look like a daemon that hangs.
    let (run, of) = (engine.stack().run_dir(), cfg.clone());
    let order = move || crate::left_running::order(&run, &of);
    let (holds, silent) = doze_os::task::apart("look", order)
        .await
        .unwrap_or_default();
    if let Some(why) = &silent {
        say(format_args!(
            "{why}: what a stopped daemon left behind is stopped all at once"
        ));
    }
    if silent.is_none() {
        let ran = doze_engine::leftovers::recorded(&engine.stack().run_dir());
        let all = known_before(cfg, &stack.containers).await;
        first_starts_left(all, &ran, cfg.data_dir.as_ref()).await;
    }
    match engine
        .reconcile(holds, |line| say(format_args!("{line}")))
        .await
    {
        Ok(swept) if swept.is_empty() => {}
        Ok(swept) => say(format_args!("{}", leftovers_said(&swept))),
        Err(e) => say(format_args!("{e}")),
    }
}

/// The containers that a daemon before this one could have run: the stack's, and of the one for shared containers, whose stack
/// has none, those of its record.
async fn known_before(
    cfg: &doze_config::Config,
    own: &crate::container::Containers,
) -> Vec<Arc<crate::container::ContainerPlanner>> {
    if !crate::share::is_host(cfg) {
        return own.now().iter().cloned().collect();
    }
    let cfg = cfg.clone();
    let read = move || crate::share::of_record(&cfg, cfg.data_dir.as_ref());
    doze_os::task::apart("look", read).await.unwrap_or_default()
}

/// Of what a killed daemon had started, a first start that is not finished goes on, where the rest of it is stopped: cut off, it
/// would leave a part of a set-up. The process beside the container is killed, which the container does not notice; asked to
/// stop, it would put it to sleep. This daemon then finds the container awake and takes it up (`container::truth`), and serves
/// meanwhile. One that it could not go on with as it is has some time to finish instead.
///
/// `all`: its containers; `ran`: the blocks that it had processes of; `dir`: the stack's data folder.
async fn first_starts_left(
    all: Vec<Arc<crate::container::ContainerPlanner>>,
    ran: &std::collections::BTreeSet<String>,
    dir: &std::path::Path,
) {
    let mut each = tokio::task::JoinSet::new();
    for p in all.into_iter().filter(|p| ran.contains(&p.want().block)) {
        let (dir, run) = (
            dir.to_owned(),
            crate::ctl::RunDir::of(dir).path().to_owned(),
        );
        each.spawn(doze_os::task::apart("look", move || {
            let over = || crate::stopping::is_asked(&dir, std::process::id());
            let mut line = |l: String| say(format_args!("{l}"));
            if p.goes_on() && doze_engine::leftovers::kill(&run, &p.want().block) {
                line(format!(
                    "{}{}",
                    p.want().block,
                    crate::container::LEFT_GOES_ON
                ));
                return;
            }
            p.left_alone(crate::container::LEFT_WAITS, &over, &mut line);
        }));
    }
    while each.join_next().await.is_some() {}
}

/// Finishes the resets an earlier daemon was stopped in the middle of, and answers those that outlast the wait
/// (`crate::resets_owed`).
pub(super) async fn finish_resets(
    engine: &doze_engine::Engine,
    containers: &[Arc<crate::container::ContainerPlanner>],
) -> Vec<crate::resets_owed::Unfinished> {
    // First: a reset that was asked for later deletes what is put back here.
    let mut line = |l: String| say(format_args!("{l}"));
    crate::restores::at_start(engine, containers, crate::resets_owed::START, &mut line).await;
    crate::resets_owed::finish(engine, containers, crate::resets_owed::START, &mut line).await
}

/// What a sweep did, in one sentence.
pub(crate) fn leftovers_said(swept: &[doze_engine::pidfile::Swept]) -> String {
    let killed = swept.iter().filter(|s| s.killed).count();
    let n = swept.len();
    let what = if n == 1 { "process" } else { "processes" };
    let tail = match killed {
        0 => String::new(),
        k => format!("; {k} did not stop when asked and had to be killed (SIGKILL)"),
    };
    format!("stopped {n} {what} that a doze daemon which was killed had left running{tail}")
}

/// The engine's shutdown. A stop that is asked for again changes nothing: a second `doze down`, or a system that shuts down
/// and says so twice, must not cut a database short. Only `doze down --now` does ([`crate::stopping`]): what still runs is
/// stopped at once, and what has not exited 2 s later is killed.
pub(super) async fn shut_down(
    engine: &doze_engine::Engine,
    containers: &crate::container::Containers,
    mut stop: doze_os::signal::Stop,
    told: &crate::stopping::Stopping,
) {
    if told.is_told_now() {
        crate::container::stop_soon(&containers.now()).await;
    }
    let shutdown = engine.shutdown();
    tokio::pin!(shutdown);
    let mut hurried = false;
    loop {
        // Biased, the shutdown first: a `--now` that is there already must not hurry before the shutdown has made its own
        // first stops.
        tokio::select! {
            biased;
            () = &mut shutdown => return,
            _ = stop.next() => say(format_args!("asked to stop again: it is stopping already")),
            () = told.told_now(), if !hurried => {
                hurried = true;
                say(format_args!("told to stop now: stopping everything still running at once"));
                engine.hurry();
                let all = containers.now();
                doze_os::task::spawn(async move { crate::container::cut_short(&all).await });
            }
        }
    }
}

/// What the daemon keeps doing while it serves: recent meter readings, and stopping a module instance's containers
/// when the instance stops (`crate::container::for_modules`).
pub(super) fn watch(
    d: &crate::Daemon,
) -> (tokio::task::JoinHandle<()>, tokio::task::JoinHandle<()>) {
    (
        d.keep_meters(),
        crate::container::for_modules::stop_with_instances(d),
    )
}

/// The stack's containers made ready in the background, unless nobody asked for this daemon (`crate::asleep`), and followed
/// while it runs: those its stack takes out of the run stopped, and its picture of each held to the engine's
/// (`crate::container::truth`).
pub(super) fn start_containers(
    engine: &doze_engine::Engine,
    containers: &crate::container::Containers,
) -> [tokio::task::JoinHandle<()>; 3] {
    if !crate::asleep::is() {
        crate::container::prepare_all(&containers.now());
    }
    [
        crate::container::pulling::tell_of_images(engine, containers),
        crate::container::keep_off_stopped(engine, containers),
        crate::container::follow_engine(engine, containers),
    ]
}

/// After the engine's shutdown: no instance is taken out of the run any more, and every container the engine still has
/// up is stopped, since no front door is left to wake it (`crate::container`'s settle table); so is every container a
/// module instance started on the built-in engine.
///
/// Each has its own stop time, and one that the containers engine does not answer for is given up (`container::engine`).
/// `doze down --now` waits for none of it: the engine is asked for all of them at once, which is what stops them, and has
/// [`ASKED_WITHIN`] to take that in.
pub(super) async fn settle_containers(
    watching: [tokio::task::JoinHandle<()>; 3],
    containers: &crate::container::Containers,
    (d, owned): (&crate::Daemon, tokio::task::JoinHandle<()>),
    told: &crate::stopping::Stopping,
) {
    for w in watching {
        w.abort();
    }
    told.waits_for(crate::stopping::THE_ENGINES);
    let all = containers.now();
    let owners = crate::container::for_modules::owners(d);
    let up = crate::container::StillUp::of(&all, owners);
    let run = d.inner.engine.stack().run_dir();
    let stop = stop_containers(&all, &up, (d, owned), told);
    up.handed_over(
        &run,
        &crate::container::engine_socket(&d.engine().stack().home),
        stop,
    )
    .await;
}

async fn stop_containers(
    all: &[Arc<crate::container::ContainerPlanner>],
    up: &crate::container::StillUp,
    (d, owned): (&crate::Daemon, tokio::task::JoinHandle<()>),
    told: &crate::stopping::Stopping,
) {
    let in_order = async {
        crate::container::stop_all_left(all, up).await;
        crate::container::for_modules::stop_all(d, owned, up).await;
    };
    tokio::select! {
        biased;
        () = in_order => return,
        () = told.told_now() => {}
    }
    say(format_args!(
        "told to stop now: the containers engine is asked to stop what it still has up, and not waited for"
    ));
    // Another round: one whose turn had not come is asked for now, too.
    let modules = crate::container::for_modules::stop_all_now(d, up);
    let asked = async { tokio::join!(modules, crate::container::stop_all_left(all, up)) };
    // One that is still being stopped then is killed, as is every process of the stack.
    let cut = async {
        crate::container::cut_short(all).await;
        std::future::pending::<()>().await;
    };
    let _ = tokio::time::timeout(ASKED_WITHIN, async {
        tokio::select! {
            _ = asked => {}
            () = cut => {}
        }
    })
    .await;
}

/// How long the containers engine is given to take in what it is asked by a daemon that was told to stop now.
const ASKED_WITHIN: std::time::Duration = std::time::Duration::from_secs(3);

/// The soft limit on open files the daemon asks for (at most the hard limit; macOS caps it at 10,240 anyway).
#[cfg(unix)]
const OPEN_FILES: u64 = 8192;

/// Raises the soft limit on open files, as kafka and aws do. macOS starts a program from a terminal at 256, and the
/// control socket alone may hold 128 connections and 16 being turned away, besides the daemon's logs, its pipes to each
/// process and its front door's listeners. The processes it starts inherit the raised limit. A limit that cannot be
/// raised is said, and the daemon goes on.
pub(super) fn raise_open_files() {
    #[cfg(unix)]
    if let Err(e) = rlimit::increase_nofile_limit(OPEN_FILES) {
        say(format_args!(
            "the limit on open files could not be raised: {e}"
        ));
    }
}

#[cfg(all(test, unix))]
#[path = "entry_running_tests.rs"]
mod tests;
