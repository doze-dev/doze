//! Whose program answers at a port, asked of the system with real listeners: this test's process stands for the other
//! program, and for the tree when it is named as its first.
#![allow(clippy::unwrap_used, clippy::panic)]
#![cfg(any(target_os = "macos", target_os = "linux"))]

use doze_os::listener::{Started, Whose, whose};
use std::net::TcpListener;

/// A process of its own that listens nowhere.
struct Idle(std::process::Child);

impl Idle {
    fn new() -> Idle {
        Idle(
            std::process::Command::new("/bin/sleep")
                .arg("60")
                .spawn()
                .unwrap(),
        )
    }
}

impl Drop for Idle {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The tests here run one after another: on macOS a program that one of them starts can go away with a socket that another
/// makes at that moment.
static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn alone() -> std::sync::MutexGuard<'static, ()> {
    ALONE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn tree(pid: u32) -> Vec<Started> {
    let token = "none".to_owned();
    vec![Started { pid, token }]
}

/// Set for this test's own program where it is to listen, as another process.
const LISTEN_AT: &str = "DOZE_TEST_LISTEN_AT";

/// Not a test of its own: the other process of the ones below.
#[test]
fn listens_where_it_is_told() {
    let Ok(at) = std::env::var(LISTEN_AT) else {
        return;
    };
    // What another test starts at this moment has every socket of its parent until it runs its own program.
    let free = (0..500).find_map(|_| {
        std::thread::sleep(std::time::Duration::from_millis(10));
        TcpListener::bind(&at).ok()
    });
    let _held = free.unwrap();
    std::thread::sleep(std::time::Duration::from_secs(60));
}

/// Another process that listens `at`, with `token` in its environment.
fn elsewhere(at: &str, token: &str) -> Idle {
    let mut c = std::process::Command::new(std::env::current_exe().unwrap());
    c.args(["--exact", "listens_where_it_is_told"]);
    c.env(LISTEN_AT, at).env(doze_os::identity::TREE_VAR, token);
    Idle(c.stdout(std::process::Stdio::null()).spawn().unwrap())
}

/// What `whose` says once it is no longer `not`, or that after ten seconds.
fn settled(not: Whose, look: impl Fn() -> Whose) -> Whose {
    for _ in 0..500 {
        if look() != not {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    look()
}

/// A server that put itself in the background is under its first process no more.
#[test]
fn one_that_carries_the_token_is_its_own() {
    let _alone = alone();
    let port = TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .unwrap()
        .port();
    let its = elsewhere(&format!("127.0.0.1:{port}"), "abc");
    let first = Idle::new();
    let look = |token: &str| {
        let token = token.to_owned();
        whose(
            port,
            &[Started {
                pid: first.0.id(),
                token,
            }],
        )
    };
    assert_eq!(settled(Whose::Unsaid, || look("abc")), Whose::Its);
    assert_eq!(look("other"), Whose::Other(its.0.id()));
}

/// At one port of a Mac one program can listen at every address and another at 127.0.0.1, which gets the connections there.
#[cfg(target_os = "macos")]
#[test]
fn the_one_at_the_nearer_address_is_the_one_that_answers() {
    let _alone = alone();
    let l = TcpListener::bind("0.0.0.0:0").unwrap();
    let port = l.local_addr().unwrap().port();
    drop(l);
    let its = elsewhere(&format!("0.0.0.0:{port}"), "abc");
    let look = || whose(port, &tree(its.0.id()));
    assert_eq!(settled(Whose::Unsaid, look), Whose::Its);
    let near = TcpListener::bind(("127.0.0.1", port)).unwrap();
    assert_eq!(look(), Whose::Other(std::process::id()));
    drop(near);
    assert_eq!(look(), Whose::Its);
}

#[test]
fn the_one_that_listens_is_told_from_the_one_that_does_not() {
    let _alone = alone();
    let me = std::process::id();
    let idle = Idle::new();
    for host in ["127.0.0.1", "0.0.0.0", "::"] {
        let Ok(l) = TcpListener::bind((host, 0)) else {
            assert_eq!(host, "::", "this machine has IPv4");
            continue;
        };
        let port = l.local_addr().unwrap().port();
        assert_eq!(whose(port, &tree(me)), Whose::Its, "{host}");
        assert_eq!(whose(port, &tree(idle.0.id())), Whose::Other(me), "{host}");
        drop(l);
        let gone = (0..500).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            whose(port, &tree(idle.0.id())) == Whose::Unsaid
        });
        assert!(gone, "{host}");
    }
}

/// A child has its parent's socket too, for a moment after every fork; of one that is not told whose it is nothing follows
/// while the parent is known.
#[test]
fn a_child_with_the_same_socket_hides_nobody() {
    let _alone = alone();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let same = std::os::fd::OwnedFd::from(l.try_clone().unwrap());
    // macOS shows no environment of its own programs.
    let mut child = std::process::Command::new("/bin/sleep");
    let child = Idle(child.arg("60").stdin(same).spawn().unwrap());
    let idle = Idle::new();
    let said = whose(port, &tree(idle.0.id()));
    let either = [std::process::id(), child.0.id()].map(Whose::Other);
    assert!(either.contains(&said), "{said:?}");
}

/// How long the two looks take, for who changes them: `--ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn how_long_a_look_takes() {
    let _alone = alone();
    let me = std::process::id();
    let idle = Idle::new();
    for host in ["127.0.0.1", "0.0.0.0"] {
        let l = TcpListener::bind((host, 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        for (what, root) in [("its", me), ("another's", idle.0.id())] {
            let t = std::time::Instant::now();
            for _ in 0..50 {
                let _ = std::hint::black_box(whose(port, &tree(root)));
            }
            println!("{host} {what}: {:?}", t.elapsed() / 50);
        }
    }
}
