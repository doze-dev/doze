//! The module test harness on the echo module and its real engine: boot the published example in a sandbox, talk to
//! the engine on the backend the harness granted (a socket on Unix, loopback TCP on Windows), stop it gracefully.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use doze_module_proto::msg::instance::Address;
use doze_module_test::{Booted, Harness};
use doze_os::tree::Stopped;
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

fn harness() -> Harness {
    let engine = PathBuf::from(env!("CARGO_BIN_EXE_doze-module-echo-engine"));
    Harness {
        program: env!("CARGO_BIN_EXE_doze-module-echo").into(),
        engine: "echo".into(),
        bin_dir: engine.parent().unwrap().to_path_buf(),
        full: "2.0.0".into(),
    }
}

/// One line out, the same line back, over whatever backend the instance was given.
async fn echo_once(b: &Booted, text: &str) -> String {
    let line = format!("{text}\n");
    let mut got = String::new();
    match b.backend().expect("a main backend") {
        Address::Tcp(addr) => {
            let mut s = BufReader::new(tokio::net::TcpStream::connect(addr).await.unwrap());
            s.get_mut().write_all(line.as_bytes()).await.unwrap();
            s.read_line(&mut got).await.unwrap();
        }
        #[cfg(unix)]
        Address::Unix(path) => {
            let mut s = BufReader::new(tokio::net::UnixStream::connect(path).await.unwrap());
            s.get_mut().write_all(line.as_bytes()).await.unwrap();
            s.read_line(&mut got).await.unwrap();
        }
        #[cfg(not(unix))]
        Address::Unix(_) => panic!("a socket backend on a system without Unix sockets"),
    }
    got.trim_end().to_string()
}

fn all_graceful(stops: &[(String, std::io::Result<Stopped>)]) -> bool {
    !stops.is_empty()
        && stops
            .iter()
            .all(|(_, r)| matches!(r, Ok(Stopped::Graceful(st)) if st.success()))
}

#[tokio::test(flavor = "current_thread")]
async fn the_published_example_boots_answers_and_stops_gracefully() {
    let booted = harness().boot_example().await.unwrap();
    assert!(booted.fresh, "a new sandbox provisions fresh");
    assert_eq!(echo_once(&booted, "hello").await, "hello");
    let stops = booted.stop(Duration::from_secs(10)).await;
    assert!(all_graceful(&stops), "{stops:?}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_block_with_settings_and_channels_boots() {
    let hcl = "echo \"chat\" {\n  version = \"2\"\n  greeting = \"hi\"\n  buffer = 32\n  settings = { mode = \"fast\" }\n  channel \"a\" { size = 4 }\n}\n";
    let booted = harness().boot(hcl).await.unwrap();
    assert_eq!(booted.instance.name, "chat");
    assert_eq!(echo_once(&booted, "with channels").await, "with channels");
    assert!(all_graceful(&booted.stop(Duration::from_secs(10)).await));
}

#[tokio::test(flavor = "current_thread")]
async fn a_bad_block_fails_with_the_field_that_is_wrong() {
    let hcl = "echo \"bad\" {\n  version = \"2\"\n  channel \"a\" { size = 0 }\n}\n";
    let e = harness().boot(hcl).await.unwrap_err();
    assert!(
        e.contains("at least one message") && e.contains("Index(0)"),
        "{e}"
    );
}

/// The echo engine reports a condition when told to (its process has `notify`): the harness reads it as the core
/// does, and its clear, and nothing is left once the instance stops.
#[tokio::test(flavor = "current_thread")]
async fn the_engine_reports_what_is_wrong_and_clears_it() {
    use doze_module_proto::msg::health::{Fix, Level};
    let booted = harness().boot_example().await.unwrap();
    assert!(booted.health().now().is_empty(), "nothing wrong at first");
    echo_once(&booted, "health bad disk_full the disk is full").await;
    echo_once(&booted, "health warn data_large data passed 20 GB").await;
    let now = booted
        .health()
        .wait(|c| c.len() == 2, Duration::from_secs(10))
        .await
        .unwrap();
    assert_eq!(
        now.iter()
            .map(|c| (c.id.as_str(), c.level, c.title.as_str()))
            .collect::<Vec<_>>(),
        [
            ("disk_full", Some(Level::Bad), "the disk is full"),
            ("data_large", Some(Level::Warn), "data passed 20 GB")
        ],
        "worst first"
    );
    assert_eq!(now[0].fix, Some(Fix::Restart));
    echo_once(&booted, "health clear disk_full").await;
    booted
        .health()
        .wait(
            |c| c.len() == 1 && c[0].id == "data_large",
            Duration::from_secs(10),
        )
        .await
        .unwrap();
    assert!(all_graceful(&booted.stop(Duration::from_secs(10)).await));
}

/// Takes `addr` for the squatter, trying again for a while when another program holds it (another test's probe,
/// which lets go at once). `None` when it stayed held all along: then that program is the squatter, which the test
/// is as well served by.
fn squat_on(addr: &str) -> Option<std::net::TcpListener> {
    for _ in 0..100 {
        match std::net::TcpListener::bind(addr) {
            Ok(l) => return Some(l),
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => panic!("cannot bind {addr}: {e}"),
        }
    }
    None
}

/// The race `free_port` cannot close: another program takes the main backend's port after the harness probed it and
/// before the engine binds it. The engine cannot bind and exits; the harness boots again on fresh ports. Ready on the
/// engine's own "listening" line, not a connect, which the squatter's listener would answer. The squatter's own bind
/// can lose the port to yet another program the same way, so it tries again for a while ([`squat_on`]), and the port
/// the engine must not end on is the one granted, whoever holds it.
#[tokio::test(flavor = "current_thread")]
async fn a_port_taken_between_the_probe_and_the_bind_is_booted_again_on_another() {
    use std::sync::{Arc, Mutex};
    let hcl = "echo \"raced\" {\n  version = \"2\"\n  settings = { ready = \"log\" }\n}\n";
    let how = doze_module_test::Boot {
        tcp: true,
        template: false,
    };
    type Squat = (String, Option<std::net::TcpListener>);
    let squat: Arc<Mutex<Option<Squat>>> = Arc::default();
    let held = Arc::clone(&squat);
    let booted = harness()
        .boot_meanwhile(hcl, how, move |inst| {
            let Address::Tcp(addr) = &inst.listeners["main"].backend else {
                panic!("a TCP backend was asked for");
            };
            *held.lock().unwrap() = Some((addr.clone(), squat_on(addr)));
        })
        .await
        .unwrap();
    let taken = squat.lock().unwrap().as_ref().unwrap().0.clone();
    let Some(Address::Tcp(now)) = booted.backend() else {
        panic!("a TCP backend was asked for");
    };
    assert_ne!(now, taken, "booted again on another port");
    assert_eq!(echo_once(&booted, "raced").await, "raced");
    assert!(all_graceful(&booted.stop(Duration::from_secs(10)).await));
}
