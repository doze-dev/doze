//! What a client knows of its request when the daemon goes away: never begun, or perhaps done.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use doze_control::{Client, Error, Frame, Hello, Op, PROTO_VERSION, Request, codec, fault};
use doze_os::local::{LocalListener, LocalStream};
use std::io::{BufRead, BufReader, Write};
use std::net::Shutdown;
use std::time::Duration;

/// The first of what `daemon` does with a client whose hello it has read, and what the client's requests came to.
fn asked(
    tag: &str,
    daemon: impl FnOnce(&mut LocalStream, &mut BufReader<LocalStream>) + Send + 'static,
    client: impl FnOnce(Client),
) {
    let at = std::env::temp_dir().join(format!("dzc-{tag}-{}.sock", std::process::id()));
    let listener = LocalListener::bind(&at).unwrap();
    let served = std::thread::spawn(move || {
        let mut w = listener.accept().unwrap();
        let mut r = BufReader::new(w.try_clone().unwrap());
        r.read_line(&mut String::new()).unwrap();
        daemon(&mut w, &mut r);
    });
    client(Client::socket(&at));
    served.join().unwrap();
    let _ = std::fs::remove_file(&at);
}

fn say(w: &mut LocalStream, f: &Frame) {
    w.write_all(&codec::encode(f).unwrap()).unwrap();
}

fn hello() -> Frame {
    Frame {
        hello: Some(Hello {
            proto: PROTO_VERSION,
            ..Hello::default()
        }),
        ..Frame::default()
    }
}

fn reset() -> Request {
    Request::on(Op::Reset, "db")
}

#[test]
fn a_daemon_that_says_it_leaves_never_began_what_it_did_not_answer() {
    let daemon = |w: &mut LocalStream, r: &mut BufReader<LocalStream>| {
        say(w, &hello());
        r.read_line(&mut String::new()).unwrap();
        say(w, &Frame::leaving("it ends"));
    };
    asked("left", daemon, |c| {
        let c = c.dial().unwrap();
        // One that waits for its answer, and one that is asked after.
        for _ in 0..2 {
            let e = c.call(reset()).unwrap_err();
            assert_eq!(e.code(), Some(fault::LEAVING));
            assert!(e.not_begun() && e.to_string() == "it ends");
        }
    });
}

#[test]
fn a_daemon_that_leaves_before_its_hello_says_so() {
    let daemon = |w: &mut LocalStream, _: &mut BufReader<LocalStream>| {
        say(w, &Frame::leaving("it ends"));
    };
    asked("early", daemon, |c| {
        assert!(c.dial().unwrap_err().not_begun());
    });
}

/// Killed, it says nothing: a request it may have taken may be done, and one asked after that is not.
#[test]
fn a_connection_that_is_cut_tells_what_was_sent_from_what_was_not() {
    let daemon = |w: &mut LocalStream, r: &mut BufReader<LocalStream>| {
        say(w, &hello());
        r.read_line(&mut String::new()).unwrap();
    };
    asked("cut", daemon, |c| {
        let c = c.dial().unwrap();
        let e = c.call(reset()).unwrap_err();
        assert!(matches!(e, Error::Closed(_)) && !e.not_begun(), "{e:?}");
        let e = c.call(reset()).unwrap_err();
        assert!(matches!(e, Error::NotSent(_)) && e.not_begun(), "{e:?}");
        assert!(e.is_unreachable());
    });
}

/// A daemon that ends its side first still sees the client hang up, while the client keeps its connection. macOS refuses a
/// `shutdown` both ways then, and tells the daemon nothing.
#[test]
fn a_daemon_that_ended_its_side_sees_the_client_hang_up() {
    let (ended, over) = std::sync::mpsc::channel::<()>();
    let (seen, sees) = std::sync::mpsc::channel();
    let daemon = move |w: &mut LocalStream, r: &mut BufReader<LocalStream>| {
        // Before the ends: macOS takes no option after both.
        w.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        say(w, &hello());
        w.shutdown(Shutdown::Write).unwrap();
        over.recv().unwrap();
        let _ = seen.send(r.read_line(&mut String::new()).map_err(|e| e.kind()));
    };
    asked("half", daemon, |c| {
        let c = c.dial().unwrap();
        while c.closed().is_none() {
            std::thread::sleep(Duration::from_millis(1));
        }
        c.close();
        ended.send(()).unwrap();
        assert_eq!(sees.recv().unwrap(), Ok(0));
        drop(c);
    });
}

/// Dials, and goes on only once the daemon has said its last and closed.
#[derive(Debug)]
struct Late(std::path::PathBuf);

impl doze_control::conn::Dialer for Late {
    fn dial(&self) -> std::io::Result<Box<dyn doze_control::conn::Conn>> {
        let listener = LocalListener::bind(&self.0)?;
        let conn = LocalStream::connect(&self.0)?;
        let mut daemon = listener.accept()?;
        say(&mut daemon, &Frame::leaving("it ends"));
        Ok(Box::new(conn))
    }
}

#[test]
fn the_last_words_of_a_daemon_that_has_hung_up_are_heard() {
    let at = std::env::temp_dir().join(format!("dzc-late-{}.sock", std::process::id()));
    let e = Client::new(Late(at.clone())).dial().unwrap_err();
    let _ = std::fs::remove_file(&at);
    assert_eq!(e.code(), Some(fault::LEAVING), "{e:?}");
    assert!(e.to_string().contains("it ends"), "{e}");
}
