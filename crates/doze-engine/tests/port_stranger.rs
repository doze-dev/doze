//! Another program has the port an app was given, before the app listens there, and answers the app's readiness check: it is
//! told from the app, and a start is given up only on evidence that it is a stranger.
#![allow(clippy::unwrap_used, clippy::panic)]
#![cfg(any(target_os = "macos", target_os = "linux"))]

mod common;

use common::*;
use doze_engine::{Cause, Engine, Probe, ProcessSpec, State};
use std::net::TcpListener;
use std::path::Path;
use std::time::{Duration, Instant};

/// An app that says its port in a file, and in its first start does `first` once it is told to go on. Every
/// later start listens at its port.
fn app(d: &Dir, first: &str) -> ProcessSpec {
    let script = format!(
        "printf %s \"${{PORT:-0}}\" > port; echo up >> starts; \
         if [ -e first ]; then exec '{HELPER}' listen 0; fi; touch first; \
         until [ -e go ]; do sleep 0.02; done; {first}"
    );
    let run = ["/bin/sh", "-c", &script].map(str::to_owned).to_vec();
    ProcessSpec::new(run, d.path()).port(1)
}

const ENDS: &str = "echo 'bind: address already in use'; exit 1";
/// Neither listens nor ends.
const STAYS: &str = "exec /bin/sleep 600";

fn moves_to(port: u16) -> String {
    format!("PORT={port} exec '{HELPER}' listen 0")
}

struct Start {
    e: Engine,
    wake: tokio::task::JoinHandle<Result<String, String>>,
    /// The port the first start was given.
    port: u16,
}

async fn start(d: &Dir, spec: ProcessSpec) -> Start {
    let e = Engine::builder("t", d.path())
        .service(svc("alpha", spec))
        .build()
        .unwrap();
    let wake = tokio::spawn({
        let e = e.clone();
        async move {
            let woke = e.wake("alpha", Cause::Command).await;
            woke.map(|ep| ep.backend).map_err(|e| e.to_string())
        }
    });
    let told = || read(&d.file("port")).is_some();
    assert!(eventually(Duration::from_secs(10), told).await);
    let port = read(&d.file("port")).unwrap();
    Start { e, wake, port }
}

/// Lets the app's first start go on.
fn go(d: &Dir) {
    std::fs::write(d.file("go"), "").unwrap();
}

fn read(file: &Path) -> Option<u16> {
    std::fs::read_to_string(file).ok()?.trim().parse().ok()
}

/// The helper under another name, listening at a port: a program that is not this test's.
struct Other(std::process::Child);

impl Other {
    fn new(d: &Dir, name: &str, port: u16, env: &[(&str, &str)]) -> Other {
        let at = d.file(name);
        std::fs::copy(HELPER, &at).unwrap();
        let mut c = std::process::Command::new(&at);
        c.args(["listen", "0"]).env("PORT", port.to_string());
        c.envs(env.iter().copied())
            .stdout(std::process::Stdio::null());
        let other = Other(c.spawn().unwrap());
        let up = || std::net::TcpStream::connect(("127.0.0.1", port)).is_ok();
        for _ in 0..500 {
            if up() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(up(), "{name} listens");
        go(d);
        other
    }
}

impl Drop for Other {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// It is ready at another port than the first, by one more start, and stays up.
async fn started_again_elsewhere(d: &Dir, s: Start, what: &str) {
    let backend = s.wake.await.unwrap().unwrap();
    let second = read(&d.file("port")).unwrap();
    assert_ne!(s.port, second, "{what}: on another port");
    assert_eq!(backend, format!("127.0.0.1:{second}"), "{what}");
    assert_eq!(lines(&d.file("starts")), 2, "{what}: started again once");
    let pid = pid_of(&s.e, "alpha");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(pid_of(&s.e, "alpha"), pid, "{what}: and it stays up");
    let v = s.e.get("alpha").unwrap();
    assert!(v.conditions.is_empty(), "{what}: {:?}", v.conditions);
    s.e.shutdown().await;
}

/// Its own end shows that it wanted the port itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_app_that_ends_for_it_is_started_on_another_port() {
    for (tag, probe) in [("tcp", Probe::Tcp), ("http", Probe::Http("/".into()))] {
        let d = Dir::new(&format!("stranger-ends-{tag}"));
        let s = start(&d, app(&d, ENDS).ready(probe)).await;
        let _other = Other::new(&d, "other-app", s.port, &[]);
        started_again_elsewhere(&d, s, tag).await;
    }
}

/// So does its moving on to another port, as Vite does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_app_that_moves_on_is_started_on_another_port() {
    let d = Dir::new("stranger-moves");
    let to = doze_engine::ports::free_port().unwrap();
    let s = start(&d, app(&d, &moves_to(to))).await;
    let _other = Other::new(&d, "other-app", s.port, &[]);
    started_again_elsewhere(&d, s, "moved").await;
}

/// The app's server runs apart from it, with nothing on it that says whose it is, and the app itself listens at a port of
/// its own: twice in a row that is no chance.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_that_runs_apart_from_its_app_is_the_apps() {
    let d = Dir::new("stranger-apart");
    let own = doze_engine::ports::free_port().unwrap();
    let script = format!(
        "echo \"$PORT\" >> ports; \
         perl -e 'use POSIX; exit if fork; POSIX::setsid(); %ENV = (PORT => $ENV{{PORT}}); exec @ARGV' '{HELPER}' listen 0; \
         PORT={own} exec '{HELPER}' listen 0"
    );
    let run = ["/bin/sh", "-c", &script].map(str::to_owned).to_vec();
    let e = Engine::builder("t", d.path())
        .service(svc("alpha", ProcessSpec::new(run, d.path()).port(1)))
        .build()
        .unwrap();
    let woke = e.wake("alpha", Cause::Command).await;
    let ports = std::fs::read_to_string(d.file("ports")).unwrap();
    let ports: Vec<u16> = ports.lines().map(|l| l.parse().unwrap()).collect();
    let listens = |port: u16| std::net::TcpStream::connect(("127.0.0.1", port)).is_ok();
    let left = ports.first().copied().unwrap();
    let ended = eventually(Duration::from_secs(5), || !listens(left)).await;
    let v = e.get("alpha").unwrap();
    let last = ports.last().copied().unwrap();
    let serves = listens(last);
    e.shutdown().await;
    for port in &ports {
        if let doze_os::listener::Whose::Other(pid) = doze_os::listener::whose(*port, &[]) {
            doze_os::process::kill(pid).unwrap();
        }
    }
    assert_eq!(woke.unwrap().backend, format!("127.0.0.1:{last}"));
    assert_eq!(ports.len(), 2, "started again once");
    let said = format!("port {last} is answered by doze-engine-helper (pid ");
    let titles: Vec<&str> = v.conditions.iter().map(|c| c.title.as_str()).collect();
    assert!(
        titles.len() == 1 && titles[0].starts_with(&said),
        "{titles:?}"
    );
    assert!(serves, "what serves now is left");
    assert!(ended, "what the first start left is ended");
}

/// Another block's program listens for nobody else.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn another_blocks_program_is_a_stranger() {
    let d = Dir::new("stranger-block");
    let s = start(&d, app(&d, STAYS)).await;
    let env = [("DOZE_TREE", "of another"), ("DATA", "/of/another")];
    let _other = Other::new(&d, "other-app", s.port, &env);
    started_again_elsewhere(&d, s, "another block's").await;
}

/// One that is to have its own port is not started on another: who has it is said.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn who_took_a_port_of_the_apps_own_is_named() {
    let d = Dir::new("stranger-direct");
    let port = doze_engine::ports::free_port().unwrap();
    let to = doze_engine::ports::free_port().unwrap();
    let mut spec = app(&d, &moves_to(to)).port(port).ready(Probe::Tcp);
    spec.direct = true;
    let other = Other::new(&d, "other-app", port, &[]);
    let s = start(&d, spec).await;
    let why = s.wake.await.unwrap().unwrap_err();
    let said = format!(
        "alpha not ready: port {port}, where it is to listen, is taken by other-app (pid {})",
        other.0.id()
    );
    assert!(why.contains(&said), "{why}");
    s.e.shutdown().await;
}

/// Another doze that tries the port for itself has it for a moment.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_that_only_tried_the_port_is_waited_out() {
    let d = Dir::new("stranger-passing");
    let s = start(&d, app(&d, &format!("exec '{HELPER}' listen 0"))).await;
    let held = TcpListener::bind(("127.0.0.1", s.port)).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    drop(held);
    assert!(!s.wake.is_finished(), "the app does not listen yet");
    go(&d);
    let at = format!("127.0.0.1:{}", s.port);
    assert_eq!(s.wake.await.unwrap(), Ok(at));
    assert_eq!(lines(&d.file("starts")), 1);
    s.e.shutdown().await;
}

/// A tunnel, a helper: nobody's name decides whether a right setup starts. It is said, and when the app ends, said again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_that_may_listen_for_the_app_is_let_and_said() {
    let d = Dir::new("stranger-tunnel");
    let s = start(&d, app(&d, STAYS).restart(slow_restart())).await;
    let other = Other::new(&d, "my-tunnel", s.port, &[]);
    let at = format!("127.0.0.1:{}", s.port);
    assert_eq!(s.wake.await.unwrap(), Ok(at));
    assert_eq!(lines(&d.file("starts")), 1);
    let v = s.e.get("alpha").unwrap();
    let said = format!(
        "port {} is answered by my-tunnel (pid {}), not by alpha",
        s.port,
        other.0.id()
    );
    let titles: Vec<&str> = v.conditions.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(titles, [said.as_str()]);
    // The port a person knows is the other one: the detail says how the two belong together.
    let passed = format!("doze passes 1 on to {}, and there my-tunnel (pid ", s.port);
    assert!(v.conditions[0].detail.starts_with(&passed), "{v:?}");
    assert!(v.state.running(), "{v:?}");
    doze_os::process::kill(v.pid).unwrap();
    let crashed = || s.e.get("alpha").is_some_and(|v| v.state == State::Crashing);
    assert!(eventually(Duration::from_secs(5), crashed).await);
    let v = s.e.get("alpha").unwrap();
    assert!(v.last_error.starts_with(&format!("{said} (")), "{v:?}");
    assert!(v.conditions.is_empty(), "gone with its process: {v:?}");
    s.e.shutdown().await;
}

/// `docker run -p $PORT:80` as an app's run line: Docker's own program has the port, and that is as everybody expects.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_forwards_for_a_container_engine_needs_no_word() {
    let d = Dir::new("stranger-forward");
    let s = start(&d, app(&d, STAYS)).await;
    let _other = Other::new(&d, "docker-proxy", s.port, &[]);
    let t = Instant::now();
    let at = format!("127.0.0.1:{}", s.port);
    assert_eq!(s.wake.await.unwrap(), Ok(at));
    assert!(
        t.elapsed() < Duration::from_millis(900),
        "{:?}",
        t.elapsed()
    );
    let v = s.e.get("alpha").unwrap();
    assert!(v.conditions.is_empty(), "{:?}", v.conditions);
    s.e.shutdown().await;
}

/// The last thing an app said is why it ended, as far as doze can tell.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_end_is_said_with_the_apps_last_line() {
    let d = Dir::new("stranger-last-line");
    let script = "sleep 1; echo starting; echo 'cannot read prices.json'; echo; exit 3";
    let run = ["/bin/sh", "-c", script].map(str::to_owned).to_vec();
    let spec = ProcessSpec::new(run, d.path()).restart(slow_restart());
    let e = Engine::builder("t", d.path())
        .service(svc("alpha", spec))
        .build()
        .unwrap();
    e.wake("alpha", Cause::Command).await.unwrap();
    let crashed = || e.get("alpha").is_some_and(|v| v.state == State::Crashing);
    assert!(eventually(Duration::from_secs(5), crashed).await);
    let v = e.get("alpha").unwrap();
    let want = "exited with status 3: cannot read prices.json; restarting (1/5)";
    assert!(v.last_error.starts_with(want), "{v:?}");
    e.shutdown().await;
}

fn slow_restart() -> doze_engine::Restart {
    doze_engine::Restart {
        backoff: Duration::from_secs(60),
        ..quick_restart(5)
    }
}
