#![allow(clippy::unwrap_used)]

use super::*;
use std::net::TcpListener;

/// A look can start a program, which has what this process holds until it runs: a daemon's lock that a test lets go of too.
static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

const KEY: &str = "80 port \"web\" of site";

fn folder(tag: &str) -> (PathBuf, RunDir) {
    let dir = std::env::temp_dir().join(format!("dzd-ports-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let run = RunDir::of(&dir);
    std::fs::create_dir_all(run.path()).unwrap();
    (dir, run)
}

fn looks(given: &[(&str, u16)], runs: bool) -> PortsHere {
    PortsHere {
        given: given.iter().map(|(k, p)| ((*k).to_owned(), *p)).collect(),
        runs,
        look: true,
    }
}

fn one() -> doze_config::Config {
    let mut cfg = doze_config::Config::default();
    cfg.moved_ports.insert(KEY.into(), 8081);
    cfg
}

/// This process as the stack's daemon, for as long as it is there.
fn daemon(run: &RunDir) -> crate::DaemonLock {
    let held = crate::entry::daemon_lock(run).unwrap();
    let pid = std::process::id();
    let mark = doze_os::identity::mark(pid).unwrap_or_default();
    crate::entry::write_holder(&held, &format!("{pid} {mark}")).unwrap();
    held
}

#[test]
fn what_a_daemon_gave_is_its_own_while_it_runs_and_liked_after() {
    let _turn = crate::lock(&TURN);
    let (dir, run) = folder("given");
    assert_eq!(here(&dir), looks(&[], false), "nothing ran");
    record(&run, &one()).unwrap();
    assert_eq!(here(&dir), looks(&[(KEY, 8081)], false), "it is gone");
    let held = daemon(&run);
    assert_eq!(here(&dir), looks(&[(KEY, 8081)], true));
    record(&run, &doze_config::Config::default()).unwrap();
    assert_eq!(here(&dir), looks(&[], true), "it gave none");
    // One that keeps no such record has them at the first by number.
    std::fs::remove_file(file(&run)).unwrap();
    assert_eq!(here(&dir), PortsHere::default());
    drop(held);
    let _ = std::fs::remove_dir_all(&dir);
}

/// After a power cut the pid file stays, and its number is another program's: here this one's.
#[test]
fn a_pid_file_that_was_left_is_no_daemon() {
    let _turn = crate::lock(&TURN);
    let (dir, run) = folder("left");
    ctl::write_pid(&run).unwrap();
    assert_eq!(here(&dir), looks(&[], false));
    let _ = std::fs::remove_dir_all(&dir);
}

/// What is there of it may be any part. With a daemon it is not known what that gave; without one it is of no use.
#[test]
fn a_record_that_is_not_whole_is_none() {
    let _turn = crate::lock(&TURN);
    let (dir, run) = folder("part");
    record(&run, &one()).unwrap();
    let whole = std::fs::read(file(&run)).unwrap();
    let cut = [0, 5, whole.len() - 5, whole.len() - 1];
    for n in cut {
        std::fs::write(file(&run), whole.get(..n).unwrap()).unwrap();
        assert_eq!(here(&dir), looks(&[], false), "{n}");
        let held = daemon(&run);
        assert_eq!(here(&dir), PortsHere::default(), "{n}");
        drop(held);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A program that has a port at `at`. On a Mac it does not listen there, which its firewall may ask the person about; the
/// port is as much in use.
fn holds(at: SocketAddr) -> std::io::Result<(Box<dyn std::any::Any>, u16)> {
    if cfg!(target_os = "macos") && !at.ip().is_loopback() {
        let s = match at.is_ipv4() {
            true => tokio::net::TcpSocket::new_v4()?,
            false => tokio::net::TcpSocket::new_v6()?,
        };
        s.set_reuseaddr(true)?;
        s.bind(at)?;
        let port = s.local_addr()?.port();
        return Ok((Box::new(s), port));
    }
    let held = TcpListener::bind(at)?;
    let port = held.local_addr()?.port();
    Ok((Box::new(held), port))
}

#[test]
fn a_port_that_is_listened_at_is_someones() {
    let _turn = crate::lock(&TURN);
    let one = (doze_bind::LOOPBACK, 0).into();
    let all: SocketAddr = (Ipv4Addr::UNSPECIFIED, 0).into();
    let six: SocketAddr = (Ipv6Addr::UNSPECIFIED, 0).into();
    let mut free = 0;
    for at in [one, all, six, doze_bind::localhost::beside(0)] {
        // A machine may have no IPv6.
        let Ok((held, port)) = holds(at) else {
            continue;
        };
        // One that does not listen answers nobody, so a list from before it was there does not do.
        for protocol in [Transport::Tcp, Transport::Both] {
            assert!(has(Listens::now(), port, protocol), "{at}");
            let whole = !cfg!(target_os = "macos") || at.ip().is_loopback();
            assert!(!whole || someone_has(port, protocol), "{at}");
        }
        drop(held);
        free += u8::from(!someone_has(port, Transport::Tcp));
    }
    assert!(free > 0, "none is free again");
    let held = UdpSocket::bind(one).unwrap();
    let port = held.local_addr().unwrap().port();
    assert!(someone_has(port, Transport::Udp));
}

/// Two that look at one port, and a program that starts there, are not in each other's way.
#[test]
fn to_look_at_a_port_is_in_nobodys_way() {
    let _turn = crate::lock(&TURN);
    // None that the system gives to the other end of somebody's connection.
    let free = |p: &u16| TcpListener::bind((doze_bind::LOOPBACK, *p)).is_ok();
    let port = (20_000..30_000).find(free).unwrap();
    let looks = || (0..20).any(|_| someone_has(port, Transport::Tcp));
    let seen = std::thread::scope(|s| {
        let all: Vec<_> = (0..8).map(|_| s.spawn(looks)).collect();
        all.into_iter()
            .map(|t| t.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(seen, [false; 8], "they took each other for a program");
    if Listens::now().is_none() {
        // This system says nothing at all, so the looks have the port for some microseconds each.
        return;
    }
    let starts = std::thread::scope(|s| {
        (0..8).for_each(|_| drop(s.spawn(looks)));
        (0..200)
            .filter(|_| TcpListener::bind((doze_bind::LOOPBACK, port)).is_err())
            .count()
    });
    assert_eq!(starts, 0, "a program could not start");
}

/// One that is there for a moment is nobody.
#[test]
fn a_port_that_is_taken_for_a_moment_is_free() {
    let _turn = crate::lock(&TURN);
    let one: SocketAddr = (doze_bind::LOOPBACK, 0).into();
    let held = TcpListener::bind(one).unwrap();
    let port = held.local_addr().unwrap().port();
    let gone = std::thread::spawn(move || {
        std::thread::sleep(BETWEEN / 3);
        drop(held);
    });
    // It may have gone before the first look on a busy machine; it is not there at the second.
    assert!(!someone_has(port, Transport::Tcp));
    gone.join().unwrap();
}
