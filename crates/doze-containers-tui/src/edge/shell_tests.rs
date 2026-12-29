//! An engine that stops answering, before a shell opens or while it runs: the part of it, for the child process that
//! `gone_tests` puts on a terminal of its own.
#![allow(clippy::unwrap_used, clippy::panic)]

use super::super::terminal::Screen;
use super::super::{Options, inbox};
use super::*;
use doze_containers_client::control::{Frame, FrameBody, Greeting, Request};
use doze_containers_client::wire;
use std::io::{BufRead, BufReader, Read as _};
use std::os::unix::net::UnixListener;

fn line_of(from: &mut impl BufRead) -> Vec<u8> {
    let mut line = Vec::new();
    from.read_until(b'\n', &mut line).unwrap();
    line
}

/// Answers a hello, and the one request for a shell; nothing after.
fn answers_the_shell_only(engine: &UnixListener) {
    for conn in engine.incoming() {
        let mut conn = conn.unwrap();
        std::thread::spawn(move || {
            let mut from = BufReader::new(conn.try_clone().unwrap());
            line_of(&mut from);
            let hello = Greeting::client("", "0");
            conn.write_all(&wire::encode(&hello).unwrap()).unwrap();
            let asked = line_of(&mut from);
            if let Ok(Request { id, op }) = wire::decode::<Request>(&asked)
                && matches!(op, Op::ContainerExec(_))
            {
                let ticket = StreamTicket("t".into());
                let body = FrameBody::Ok(Answer::Stream(ticket));
                conn.write_all(&wire::encode(&Frame { id, body }).unwrap())
                    .unwrap();
            }
            let _ = from.read_to_end(&mut Vec::new());
        });
    }
}

/// Opens a shell whose engine never answers (`asked`), or stops answering once the shell is there (`carried`). Ends the
/// process with 7 when the person got back.
pub(in crate::edge) fn child(at: &str, o: &Options) -> ! {
    let engine = UnixListener::bind(&o.socket).unwrap();
    let carried = at == "carried";
    std::thread::spawn(move || {
        if carried {
            answers_the_shell_only(&engine);
        }
        std::thread::sleep(Duration::from_secs(60));
        drop(engine);
    });
    let view: doze_containers_client::control::ContainerView =
        serde_json::from_value(serde_json::json!({
            "id": "a1", "name": "web", "image": "nginx", "phase": "running",
            "image_digest": format!("sha256:{}", "ab".repeat(32)),
            "created_ms": 0, "request": {}, "sleep": {"rule": "default"},
        }))
        .unwrap();
    let (tx, rx) = inbox::channel();
    let started = Engine::start(o, tx);
    let mut model = Model::new(o.inv, doze_containers_view::Os::Mac, "0", false, 0);
    model.known.containers = Container::all(vec![view]);
    let screen = Screen::enter().unwrap();
    let done = screen.lend(|| open(&started, &mut model, &rx, "a1"));
    drop(screen);
    std::process::exit(if done.is_err() == carried { 7 } else { 8 });
}
