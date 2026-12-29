//! One app per doze home (Go `app.go`): the first launch holds a lock and listens on `desk/app.sock`; a second launch
//! finds the lock held, hands its arguments (a folder, `--show NAME`, a `doze://` link) to the first over the socket,
//! and exits. The first opens its window and goes where the arguments say.
//!
//! The second waits until the first has taken them, which is when the connection is closed, but never longer than
//! [`WITHIN`]: a first one that hangs is said, not waited for.
#![allow(
    clippy::disallowed_methods,
    reason = "before the app starts, and the listening thread"
)]

use std::io::{BufRead, BufReader, Read as _, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use async_channel::{Receiver, Sender};
use doze_os::fs::Lock;
use doze_os::local::{LocalListener, LocalStream};

/// The first launch's hold on the home: the lock, and the arguments later launches send.
pub(crate) struct First {
    _lock: Lock,
    pub(crate) args: Receiver<Handed>,
}

/// What a later launch asks for. Whoever sent it is told that it was taken when this is dropped.
#[derive(Debug)]
pub(crate) struct Handed {
    pub(crate) args: Vec<String>,
    _taken: Sender<()>,
}

/// How long the app that runs may take to do what a later launch asks: one that still starts takes a few seconds.
const WITHIN: Duration = Duration::from_secs(10);

impl std::fmt::Debug for First {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("First").finish_non_exhaustive()
    }
}

/// What this launch is.
#[derive(Debug)]
pub(crate) enum Launch {
    /// The only one: run the app.
    First(First),
    /// Another holds the home; the arguments went to it.
    Forwarded,
}

fn paths(home: &Path) -> (PathBuf, PathBuf) {
    use doze_projects::app;
    (app::lock(home), app::socket(home))
}

/// Takes the home, or hands `args` to the app that has it.
///
/// # Errors
///
/// When the lock cannot be made, or another app holds it and cannot be reached.
pub(crate) fn claim(home: &Path, args: &[String]) -> std::io::Result<Launch> {
    let (lock, sock) = paths(home);
    if let Some(dir) = lock.parent() {
        doze_os::fs::create_private(dir)?;
    }
    // Held by another: hand over. An app starting (or a probe of the lock by `open`) may hold it a moment before its
    // socket listens, so the two are tried again for up to a second before giving up.
    let start = std::time::Instant::now();
    let held = loop {
        if let Some(held) = doze_os::fs::try_lock(&lock)? {
            break held;
        }
        match send(&sock, args) {
            Ok(()) => return Ok(Launch::Forwarded),
            Err(e) if hangs(&e) || start.elapsed() > Duration::from_secs(1) => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    // A socket left by an app that died goes: the lock says nobody listens on it.
    let _ = std::fs::remove_file(&sock);
    let listener = LocalListener::bind(&sock)?;
    let (tx, rx) = async_channel::unbounded();
    let _ = std::thread::Builder::new()
        .name("doze-app single".into())
        .spawn(move || serve(&listener, &tx));
    Ok(Launch::First(First {
        _lock: held,
        args: rx,
    }))
}

/// Sends `args` to the app listening on `sock`.
fn send(sock: &Path, args: &[String]) -> std::io::Result<()> {
    send_within(sock, args, WITHIN)
}

/// On a thread of its own: each step, the connect too, may wait for as long as the other does nothing.
fn send_within(sock: &Path, args: &[String], limit: Duration) -> std::io::Result<()> {
    let line = serde_json::to_string(args).map_err(std::io::Error::other)?;
    let (sock, (tx, rx)) = (sock.to_owned(), std::sync::mpsc::channel());
    let ask = move || {
        let mut s = LocalStream::connect(&sock)?;
        s.write_all(line.as_bytes())?;
        s.write_all(b"\n")?;
        // Its end says that they were taken; how it ends does not matter.
        let _ = s.read(&mut [0]);
        Ok(())
    };
    std::thread::Builder::new()
        .name("doze-app hand over".into())
        .spawn(move || tx.send(ask()))?;
    rx.recv_timeout(limit).unwrap_or_else(|_| {
        Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "Doze runs already, but does not answer. Quit it by force, then open it again",
        ))
    })
}

/// Whether `e` says that the app runs and hangs: asking again would only wait again.
fn hangs(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::TimedOut
}

/// Hands `args` to the app that holds the home, when one does (`doze-app open`); `false` when none does, and then
/// nothing is held: the launch that follows takes the home itself.
///
/// # Errors
///
/// When the lock cannot be read, or the app that holds it cannot be reached.
pub(crate) fn hand_over(home: &Path, args: &[String]) -> std::io::Result<bool> {
    let (lock, sock) = paths(home);
    // The socket first: a listening app is asked without touching its lock (a probe of the lock would hold it for a
    // moment, and an app starting then would lose it).
    match send(&sock, args) {
        Ok(()) => return Ok(true),
        Err(e) if hangs(&e) => return Err(e),
        Err(_) => {}
    }
    if !lock.exists() || doze_os::fs::try_lock(&lock)?.is_some() {
        return Ok(false);
    }
    // Held, not listening: an app that is starting (it binds the socket just after it takes the lock), or one that is
    // quitting (its socket gone, its lock not yet). A lock is also held a moment longer than its app holds it when a
    // process the app forked has not yet replaced itself: the child shares the lock until its exec closes it. So the
    // lock is tried again too, and when it comes free nobody holds the home. A starting app that finds the lock taken
    // by this probe tries again itself (`claim`).
    let start = std::time::Instant::now();
    loop {
        let e = match send(&sock, args) {
            Ok(()) => return Ok(true),
            Err(e) => e,
        };
        if doze_os::fs::try_lock(&lock)?.is_some() {
            return Ok(false);
        }
        if hangs(&e) || start.elapsed() > Duration::from_secs(1) {
            return Err(e);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Hears each launch that connects, on a thread of its own: one that hangs before it has said what it wants keeps no other
/// from being heard.
fn serve(listener: &LocalListener, tx: &Sender<Handed>) {
    while let Ok(s) = listener.accept() {
        if tx.is_closed() {
            return;
        }
        let tx = tx.clone();
        let _ = std::thread::Builder::new()
            .name("doze-app launch".into())
            .spawn(move || hear(s, &tx));
    }
}

/// Reads the one line of arguments, and keeps the connection until they were taken.
fn hear(s: LocalStream, tx: &Sender<Handed>) {
    let (mut line, mut s) = (String::new(), BufReader::new(s));
    if s.read_line(&mut line).is_ok()
        && let Ok(args) = serde_json::from_str::<Vec<String>>(&line)
    {
        let (taken, done) = async_channel::bounded(1);
        let _ = tx.send_blocking(Handed {
            args,
            _taken: taken,
        });
        let _ = done.recv_blocking();
    }
}

#[cfg(test)]
mod tests {
    use super::{Launch, claim};

    #[test]
    fn a_second_launch_hands_its_arguments_to_the_first() {
        let home = std::env::temp_dir().join(format!("doze-app-single-{}", std::process::id()));
        let first = claim(&home, &[]).unwrap();
        let Launch::First(f) = first else {
            panic!("the first launch is first")
        };
        let args = vec!["doze://shop/db".to_string(), "--show".into(), "api".into()];
        let (at, asked) = (home.clone(), args.clone());
        let second = std::thread::spawn(move || claim(&at, &asked).unwrap());
        assert_eq!(f.args.recv_blocking().unwrap().args, args);
        assert!(matches!(second.join().unwrap(), Launch::Forwarded));
        drop(f);
        let _ = std::fs::remove_dir_all(&home);
    }

    /// The app has the lock and the socket, and does nothing: it is said, in time, and what it was asked is not taken for
    /// done.
    #[test]
    fn an_app_that_hangs_is_said_and_not_waited_for() {
        let home = std::env::temp_dir().join(format!("doze-app-hangs-{}", std::process::id()));
        let Launch::First(f) = claim(&home, &[]).unwrap() else {
            panic!("the first launch is first")
        };
        let sock = super::paths(&home).1;
        // One that connected and says nothing keeps no other from being heard.
        let _silent = super::LocalStream::connect(&sock).unwrap();
        let limit = std::time::Duration::from_millis(300);
        let began = std::time::Instant::now();
        let e = super::send_within(&sock, &["/code/shop".into()], limit).unwrap_err();
        assert!(super::hangs(&e) && e.to_string().contains("does not answer"));
        assert!(began.elapsed() < std::time::Duration::from_secs(5));
        assert_eq!(f.args.recv_blocking().unwrap().args, ["/code/shop"]);
        drop(f);
        let _ = std::fs::remove_dir_all(&home);
    }
}

#[cfg(test)]
mod hand_over_tests {
    #![allow(clippy::unwrap_used)]
    use super::{Launch, claim, hand_over};

    #[test]
    fn open_hands_over_to_a_running_app_and_says_when_there_is_none() {
        let home = std::env::temp_dir().join(format!("doze-app-handover-{}", std::process::id()));
        let none = vec!["/code/shop".to_string()];
        assert!(!hand_over(&home, &none).unwrap(), "no app: nothing held");
        let Ok(Launch::First(f)) = claim(&home, &[]) else {
            unreachable!("the first launch is first")
        };
        let (at, asked) = (home.clone(), none.clone());
        let over = std::thread::spawn(move || hand_over(&at, &asked).unwrap());
        assert_eq!(f.args.recv_blocking().unwrap().args, none);
        assert!(over.join().unwrap());
        // The app quits: its lock goes with it, and its socket (here the listening thread outlives the drop, so the
        // socket is taken away as the process's exit would).
        drop(f);
        let _ = std::fs::remove_file(home.join("desk/app.sock"));
        assert!(
            !hand_over(&home, &none).unwrap(),
            "the app quit: its lock is free"
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_lock_freed_while_open_waits_means_no_app() {
        // The app has quit, but its lock is still held a moment: as a process it forked holds it until its exec. Here
        // a second hold stands in for that child's; `open` must then see the lock come free, not wait out the socket.
        let home =
            std::env::temp_dir().join(format!("doze-app-handover-late-{}", std::process::id()));
        std::fs::create_dir_all(home.join("desk")).unwrap();
        let held = doze_os::fs::try_lock(&home.join("desk/app.lock"))
            .unwrap()
            .unwrap();
        let free = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(150));
            drop(held);
        });
        let said = hand_over(&home, &["/code/shop".to_string()]);
        free.join().unwrap();
        assert!(!said.unwrap(), "the lock came free: no app holds the home");
        let _ = std::fs::remove_dir_all(&home);
    }
}
