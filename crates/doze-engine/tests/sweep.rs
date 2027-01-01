//! The sweep at a daemon's start against real processes: it signals only what it can prove is the recorded tree, and
//! leaves everything else running with its record kept and its pid named. Unix only: on Windows a dead daemon's Job
//! objects end every tree it started, so there is nothing to sweep and nothing to prove.
#![cfg(unix)]

mod common;

use common::*;
use doze_engine::graph::Holds;
use doze_os::identity;
use doze_os::tree::Tree;
use std::time::Duration;

/// The pids the sweep stopped, and what it said.
async fn swept(run_dir: &std::path::Path) -> (Vec<u32>, String) {
    let run_dir = run_dir.to_owned();
    let done = tokio::task::spawn_blocking(move || {
        let mut said = Vec::new();
        let swept =
            doze_engine::pidfile::sweep(&run_dir, &Holds::default(), &mut |line| said.push(line));
        (swept, said.join("\n"))
    })
    .await;
    let (swept, said) = done.unwrap_or_default();
    (swept.iter().map(|s| s.pid).collect(), said)
}

/// A record that holds a pid and nothing to prove it with (a very old doze's) is never acted on: its process may be
/// anyone's. It is left running and its pid is named so a person can look, with what to do if it is theirs and if
/// it is not. It can never be proven, so it is named three times and then forgotten, not at every start for ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_record_with_the_pid_alone_is_never_signalled() {
    if !doze_os::process::sweep_needed() {
        return;
    }
    let d = Dir::new("pidalone");
    let run_dir = d.path().join("run");
    std::fs::create_dir_all(&run_dir).unwrap();
    let mut cmd = tokio::process::Command::new(HELPER);
    cmd.arg("ignore").stdin(std::process::Stdio::null());
    let leader = Tree::spawn(cmd).unwrap();
    let pid = leader.pid().unwrap();
    let record = run_dir.join("backend-old.pid");
    std::fs::write(&record, format!("{pid}\n")).unwrap();
    let (stopped, said) = swept(&run_dir).await;
    assert!(stopped.is_empty(), "{stopped:?}");
    assert!(record.exists(), "its record is kept for a later look");
    assert!(
        said.contains(&format!("pid {pid} may be left"))
            && said.contains(&format!("`ps -p {pid}`"))
            && said.contains(&format!("stop it with `kill {pid}`"))
            && said.contains("if it is not, there is nothing to do"),
        "{said}"
    );
    assert!(!said.contains("will not say it again"), "{said}");
    let (_, second) = swept(&run_dir).await;
    assert!(record.exists() && !second.contains("will not say it again"));
    let (stopped, third) = swept(&run_dir).await;
    let stayed = doze_os::process::alive(pid);
    let (_, fourth) = swept(&run_dir).await;
    drop(leader);
    assert!(stopped.is_empty(), "{stopped:?}");
    assert!(stayed, "a process that cannot be proven was signalled");
    assert!(third.contains("will not say it again"), "{third}");
    assert!(!record.exists(), "named three times, the record goes");
    assert!(fourth.is_empty(), "{fourth}");
}

/// A group left without its leader, as a stranger's is when it took a recorded number, started servers in its group
/// and exited. A record that names the group but whose token its member does not carry stops nothing; the same
/// record with the member's own token stops that member, alone.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_group_without_its_leader_is_signalled_only_by_its_token() {
    use std::os::unix::process::CommandExt;
    let d = Dir::new("strangers");
    let run_dir = d.path().join("run");
    std::fs::create_dir_all(&run_dir).unwrap();
    let child_file = d.file("child");
    let token = identity::new_token();
    let mut leader = std::process::Command::new(HELPER)
        .args(["grandchild", &child_file.to_string_lossy()])
        .env(identity::TREE_VAR, &token)
        .stdin(std::process::Stdio::null())
        .process_group(0)
        .spawn()
        .unwrap();
    let group = leader.id();
    assert!(eventually(Duration::from_secs(10), || pid_in(&child_file) > 0).await);
    let member = pid_in(&child_file);
    leader.kill().unwrap();
    leader.wait().unwrap();
    assert!(
        doze_os::process::alive(member),
        "the member outlives its leader"
    );
    let record = run_dir.join("backend-web.pid");
    let write = |token: &str| {
        let text = format!("{group}\n1\nterm 300\nmark gone-with-the-leader\ntree {token}\n");
        std::fs::write(&record, text).unwrap();
    };
    // Another tree's record: the number is the same, the token is not.
    write(&identity::new_token());
    let (stopped, said) = swept(&run_dir).await;
    assert!(stopped.is_empty(), "{stopped:?}");
    assert!(
        doze_os::process::alive(member),
        "a stranger's process was signalled"
    );
    assert!(record.exists());
    assert!(
        said.contains(&member.to_string()),
        "it names the pid: {said}"
    );
    // Its own tree's record: the member is proven, asked, and (it ignores that) killed at the end of its grace.
    write(&token);
    let (stopped, said) = swept(&run_dir).await;
    assert_eq!(
        stopped,
        [member],
        "it names what it signalled, not the dead leader"
    );
    assert!(said.contains(&format!("(pid {member})")), "{said}");
    assert!(all_gone(&[member]).await);
    assert!(
        !record.exists(),
        "nothing is left under it: the record goes"
    );
}

/// The sweep refuses while the engine runs anything (its own processes match their records).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_sweep_refuses_once_something_runs() {
    let d = Dir::new("sweepguard");
    let e = doze_engine::Engine::builder("t", d.path())
        .service(svc("w", listener(&d, 0)))
        .build()
        .unwrap();
    assert_eq!(
        e.reconcile(Default::default(), |_| {}).await.unwrap(),
        Vec::new(),
        "quiet: it sweeps"
    );
    e.wake("w", doze_engine::Cause::Command).await.unwrap();
    let pid = pid_of(&e, "w");
    assert!(e.reconcile(Default::default(), |_| {}).await.is_err());
    assert!(
        doze_os::process::alive(pid),
        "its own process is left alone"
    );
    e.shutdown().await;
    assert!(all_gone(&[pid]).await);
}

/// A leftover that takes longer to stop than a starting daemon may stay silent (ten seconds): the sweep says what it
/// is doing before it asks and every few seconds while it waits, so nobody takes the wait for a daemon that hangs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slow_leftover_is_said_while_it_is_waited_for() {
    if !doze_os::process::sweep_needed() {
        return;
    }
    use tokio::io::AsyncBufReadExt as _;
    let d = Dir::new("slowleft");
    let run_dir = d.path().join("run");
    let mut cmd = tokio::process::Command::new(HELPER);
    cmd.arg("ignore")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped());
    let mut leader = Tree::spawn(cmd).unwrap();
    let pid = leader.pid().unwrap();
    // It says so once it ignores being asked: before that a request would end it.
    let mut says = tokio::io::BufReader::new(leader.take_stdout().unwrap()).lines();
    assert!(says.next_line().await.unwrap().is_some());
    doze_engine::pidfile::Pids::new(&run_dir, "db")
        .write_records(&[doze_engine::pidfile::Record {
            pid,
            ask: doze_os::process::Ask::Terminate,
            grace: Duration::from_secs(11),
            token: leader.token().to_owned(),
        }])
        .unwrap();
    let (stopped, said) = swept(&run_dir).await;
    assert_eq!(stopped, [pid], "{said}");
    assert!(!said.contains("could not be proven"), "{said}");
    let lines: Vec<&str> = said.lines().collect();
    assert!(
        lines[0].starts_with("stopping 1 process a stopped daemon left behind")
            && lines[0].contains(&pid.to_string())
            && lines[0].contains("up to 11s"),
        "{said}"
    );
    let waiting = lines
        .iter()
        .filter(|l| l.starts_with("still waiting for pid"))
        .count();
    assert!(waiting >= 3, "{said}");
    let _ = tokio::time::timeout(Duration::from_secs(5), leader.wait()).await;
    assert!(all_gone(&[pid]).await);
}

/// One that is killed is not asked first: what it does when asked does not happen. The others are left to the sweep.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_is_killed_is_not_asked_and_the_others_run_on() {
    if !doze_os::process::sweep_needed() {
        return;
    }
    let d = Dir::new("killed");
    let run_dir = d.path().join("run");
    let mut trees = Vec::new();
    for name in ["db", "web"] {
        let up = d.file(&format!("{name}-up"));
        let script = format!(
            "trap 'echo asked > {}; exit 0' TERM; echo $$ > {}; while :; do sleep 0.05; done",
            d.file(name).display(),
            up.display()
        );
        let mut cmd = tokio::process::Command::new("/bin/sh");
        cmd.args(["-c", &script]).stdin(std::process::Stdio::null());
        let tree = Tree::spawn(cmd).unwrap();
        assert!(eventually(Duration::from_secs(10), || pid_in(&up) > 0).await);
        doze_engine::pidfile::Pids::new(&run_dir, name)
            .write_records(&[doze_engine::pidfile::Record {
                pid: tree.pid().unwrap(),
                ask: doze_os::process::Ask::Terminate,
                grace: Duration::from_secs(10),
                token: tree.token().to_owned(),
            }])
            .unwrap();
        trees.push(tree);
    }
    let dir = run_dir.clone();
    let killed = tokio::task::spawn_blocking(move || doze_engine::leftovers::kill(&dir, "db"));
    assert!(killed.await.unwrap());
    let left = doze_engine::leftovers::running(&run_dir);
    assert_eq!(left, [("web".to_owned(), trees[1].pid().unwrap())]);
    let (stopped, said) = swept(&run_dir).await;
    assert_eq!(stopped, [trees[1].pid().unwrap()], "{said}");
    assert!(!d.file("db").exists() && d.file("web").exists());
}

/// Four leftovers whose leaders go when asked and each leave a member that does not: the sweep takes the members up
/// and kills them at the end of the grace, all four side by side. It is never silent for longer than a starting
/// daemon may be (ten seconds), where waiting for one record after another would have been.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn several_stubborn_leftovers_never_make_the_sweep_fall_silent() {
    if !doze_os::process::sweep_needed() {
        return;
    }
    let d = Dir::new("stubborn");
    let run_dir = d.path().join("run");
    let (mut leaders, mut members) = (Vec::new(), Vec::new());
    for n in 0..4 {
        let file = d.file(&format!("child-{n}"));
        let mut cmd = tokio::process::Command::new(HELPER);
        cmd.args(["slowchild", &file.to_string_lossy()])
            .stdin(std::process::Stdio::null());
        let leader = Tree::spawn(cmd).unwrap();
        assert!(eventually(Duration::from_secs(10), || pid_in(&file) > 0).await);
        members.push(pid_in(&file));
        doze_engine::pidfile::Pids::new(&run_dir, &format!("db{n}"))
            .write_records(&[doze_engine::pidfile::Record {
                pid: leader.pid().unwrap(),
                ask: doze_os::process::Ask::Terminate,
                grace: Duration::from_secs(1),
                token: leader.token().to_owned(),
            }])
            .unwrap();
        leaders.push(leader);
    }
    // Each member says nothing when it starts ignoring: a moment for it to.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let dir = run_dir.clone();
    let times = tokio::task::spawn_blocking(move || {
        let mut times = vec![std::time::Instant::now()];
        doze_engine::pidfile::sweep(&dir, &Holds::default(), &mut |_| {
            times.push(std::time::Instant::now())
        });
        times.push(std::time::Instant::now());
        times
    })
    .await
    .unwrap();
    let longest = times.windows(2).map(|w| w[1] - w[0]).max().unwrap();
    assert!(
        longest < doze_engine::leftovers::SAY_EVERY + Duration::from_secs(1),
        "silent for {longest:?}"
    );
    for leader in &mut leaders {
        let _ = tokio::time::timeout(Duration::from_secs(5), leader.wait()).await;
    }
    assert!(all_gone(&members).await, "a member was left running");
    let left: Vec<_> = std::fs::read_dir(&run_dir).unwrap().flatten().collect();
    assert!(left.is_empty(), "{left:?}");
}

/// What another holds is asked only once that has gone, as a daemon's own stop does: an app that writes its last to a
/// database finds it there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_another_holds_is_asked_after_it() {
    use doze_engine::stack::{Need, When};
    let d = Dir::new("ordered");
    let (run_dir, ended) = (d.path().join("run"), d.file("ended"));
    let mut trees = Vec::new();
    for (name, slow) in [("db", "0"), ("web", "1")] {
        let up = d.file(name);
        let script = format!(
            "trap 'sleep {slow}; echo {name} >> {}; exit 0' TERM; echo $$ > {}; while :; do sleep 0.05; done",
            ended.display(),
            up.display()
        );
        let mut cmd = tokio::process::Command::new("/bin/sh");
        cmd.args(["-c", &script]).stdin(std::process::Stdio::null());
        let tree = Tree::spawn(cmd).unwrap();
        assert!(eventually(Duration::from_secs(10), || pid_in(&up) > 0).await);
        doze_engine::pidfile::Pids::new(&run_dir, name)
            .write_records(&[doze_engine::pidfile::Record {
                pid: tree.pid().unwrap(),
                ask: doze_os::process::Ask::Terminate,
                grace: Duration::from_secs(10),
                token: tree.token().to_owned(),
            }])
            .unwrap();
        trees.push(tree);
    }
    let needs = [Need {
        name: "db".into(),
        when: When::Started,
    }];
    let holds = Holds::of([("web", &needs[..]), ("db", &[][..])].into_iter());
    let stopped = tokio::task::spawn_blocking(move || {
        doze_engine::pidfile::sweep(&run_dir, &holds, &mut |_| {})
    })
    .await
    .unwrap();
    assert_eq!(stopped.len(), 2, "{stopped:?}");
    assert_eq!(std::fs::read_to_string(&ended).unwrap(), "web\ndb\n");
}

/// A leftover that stops when asked and is not reaped (its parent, the daemon that was killed, is gone, or is
/// slow to reap) leaves a group of processes that have exited. Nothing runs there: the sweep is done with it at
/// once, and does not wait out its grace for nothing.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_leftover_that_exits_unreaped_is_not_waited_for() {
    use std::os::unix::process::CommandExt;
    let d = Dir::new("unreaped");
    let run_dir = d.path().join("run");
    std::fs::create_dir_all(&run_dir).unwrap();
    let token = identity::new_token();
    let mut leader = std::process::Command::new(HELPER)
        .args(["exit", "0", "60000"])
        .env(identity::TREE_VAR, &token)
        .stdin(std::process::Stdio::null())
        .process_group(0)
        .spawn()
        .unwrap();
    let pid = leader.id();
    let mark = identity::mark(pid).unwrap();
    let record = run_dir.join("backend-db.pid");
    std::fs::write(
        &record,
        format!("{pid}\n1\nterm 20000\nmark {mark}\ntree {token}\n"),
    )
    .unwrap();
    let from = std::time::Instant::now();
    let (stopped, said) = swept(&run_dir).await;
    let took = from.elapsed();
    // Reaped only now: all through the sweep it had exited and waited.
    let ended = leader.wait().unwrap();
    assert_eq!(stopped, [pid], "{said}");
    assert!(!ended.success(), "it ended by the request to stop");
    assert!(
        took < Duration::from_secs(8),
        "waited {took:?} for a process that had exited"
    );
    assert!(!said.contains("killed"), "{said}");
    assert!(!record.exists());
}

/// A process nobody could find again after the daemon was killed is not left running: its start fails, and says why.
#[tokio::test(flavor = "multi_thread")]
async fn what_cannot_be_recorded_does_not_start() {
    if !doze_os::process::sweep_needed() {
        return;
    }
    let d = Dir::new("unrecorded");
    // A folder where the record goes.
    std::fs::create_dir_all(d.path().join("run/backend-app.pid/x")).unwrap();
    let spec = doze_engine::ProcessSpec::new(run(&["ignore"]), d.path());
    let e = doze_engine::Engine::builder("t", d.path())
        .service(svc("app", spec))
        .build()
        .unwrap();
    let why = e.wake("app", doze_engine::Cause::Command).await;
    let why = why.unwrap_err().to_string();
    assert!(why.contains("could not be recorded"), "{why}");
    assert_eq!(pid_of(&e, "app"), 0);
    e.shutdown().await;
}

/// Which process it was is not known, so it may run on: no second one starts on its data, until a person looked.
#[tokio::test(flavor = "multi_thread")]
async fn one_whose_record_does_not_read_does_not_start_a_second_time() {
    if !doze_os::process::sweep_needed() {
        return;
    }
    let d = Dir::new("unread");
    let sleeps =
        || doze_engine::ProcessSpec::new(["/bin/sleep", "60"].map(String::from).to_vec(), d.path());
    let e = doze_engine::Engine::builder("t", d.path())
        .service(svc("db", sleeps()))
        .service(svc("app", sleeps()))
        .build()
        .unwrap();
    let run_dir = e.stack().run_dir();
    std::fs::create_dir_all(&run_dir).unwrap();
    let record = run_dir.join("backend-db.pid");
    std::fs::write(&record, "").unwrap();
    let (say, said) = std::sync::mpsc::channel();
    e.reconcile(Default::default(), move |line| say.send(line).unwrap())
        .await
        .unwrap();
    let said: String = said.iter().collect();
    assert!(said.contains("Until then it does not start"), "{said:?}");
    let why = e.wake("db", doze_engine::Cause::Command).await.unwrap_err();
    let why = why.to_string();
    assert!(
        why.contains("may still run") && why.contains("then delete"),
        "{why}"
    );
    e.wake("app", doze_engine::Cause::Command).await.unwrap();
    std::fs::remove_file(&record).unwrap();
    e.wake("db", doze_engine::Cause::Command).await.unwrap();
    e.shutdown().await;
}
