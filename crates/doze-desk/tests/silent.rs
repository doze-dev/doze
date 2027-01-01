//! A daemon that hangs is told from one that has nothing to say, on a real socket.
#![cfg(unix)]
#![allow(clippy::disallowed_methods, reason = "a test draws for nobody")]
#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::{Home, daemon, until, wait};
use doze_control::fixture::{FixtureDaemon, Script};
use doze_control::{Event, Frame, Op, Response, Verb};
use doze_desk::{Clock, Error, Hub, StackKey};
use std::time::{Duration, SystemTime};

const AFTER: Duration = Duration::from_millis(200);

/// A daemon that says who it is and then nothing, and a hub that asks after a short silence.
fn quiet(tag: &str) -> Option<(FixtureDaemon, Home, StackKey, Hub)> {
    let script = Script {
        status: Response {
            ok: true,
            stack: "shop".into(),
            ..Response::default()
        },
        hold: true,
        ..Script::default()
    };
    let d = daemon(tag, script)?;
    let home = Home::new();
    let key = home.stack("shop-1", &d);
    let mut o = home.options();
    o.ask_after = AFTER;
    o.clock = Clock::system();
    let hub = Hub::start(o);
    until(&hub, &key, "live", |s| s.name == "shop");
    Some((d, home, key, hub))
}

/// How often it was asked whether it is there. Not by its status, which waits for the containers' engine: an engine that
/// hangs would have every stack said not to answer.
fn asked(d: &FixtureDaemon) -> usize {
    let all = d.requests();
    let of = |op: Op| all.iter().filter(|r| r.known_op() == Some(op)).count();
    assert!(of(Op::Status) <= 1, "the first time, for what the stack is");
    of(Op::Holding)
}

#[test]
fn a_quiet_daemon_is_asked_now_and_then_and_stays_live() {
    let Some((d, _home, key, hub)) = quiet("calm") else {
        return;
    };
    wait("asked", || asked(&d) == 1);

    std::thread::sleep(AFTER * 3);
    assert_eq!(asked(&d), 1, "its answer counts");
    let live = |hub: &Hub| hub.stack(&key).unwrap().link.is_live();
    assert!(live(&hub));
    // Nobody is asked for a window nobody sees; showing it asks once more.
    hub.set_visible(false);
    std::thread::sleep(AFTER * 12);
    assert_eq!(asked(&d), 1);
    hub.set_visible(true);
    wait("asked again", || asked(&d) == 2);
    assert!(live(&hub));
}

/// It was well when it was asked, says nothing and freezes: that shows all the same, while the window stays open.
#[test]
fn a_quiet_daemon_that_freezes_after_its_answer_is_said_to_hang() {
    let Some((d, home, key, hub)) = quiet("later") else {
        return;
    };
    wait("asked", || asked(&d) == 1);
    until(&hub, &key, "live", |s| s.link.is_live());
    let mute = doze_control::fixture::temp_socket("mute-later");
    let _mute = std::os::unix::net::UnixListener::bind(&mute).unwrap();
    home.route(&key, &mute);
    std::thread::sleep(Duration::from_secs(9));
    until(&hub, &key, "not answering", |s| {
        s.daemon_lost(SystemTime::now())
    });
    let _ = std::fs::remove_file(mute);
}

#[test]
fn a_daemon_that_hangs_is_said_to_with_the_time_and_its_next_word_ends_that() {
    let Some((d, home, key, hub)) = quiet("hung") else {
        return;
    };
    // What a suspended process looks like: the connection it has stays open, a new one is never answered.
    let mute = doze_control::fixture::temp_socket("mute");
    let _mute = std::os::unix::net::UnixListener::bind(&mute).unwrap();
    home.route(&key, &mute);
    let last = hub.stack(&key).unwrap().link.last_frame;
    // It has five seconds to answer in.
    std::thread::sleep(Duration::from_secs(3));
    let s = until(&hub, &key, "not answering", |s| {
        s.daemon_lost(SystemTime::now())
    });
    assert_eq!(s.link.down_since, last, "since its last word");
    let b = doze_desk::overview::banner(&s, SystemTime::now());
    assert_eq!((b.ok, b.since), (false, last));
    let woke = hub.verb(&key, Verb::Wake, "api");
    assert!(matches!(woke, Err(Error::NotResponding)));

    let word = Frame {
        topic: "journal".into(),
        event: Some(Event {
            seq: 1,
            kind: "wake".into(),
            instance: "api".into(),
            ..Event::default()
        }),
        ..Frame::default()
    };
    d.push(&word);
    until(&hub, &key, "live", |s| s.link.is_live());
    let subscribed = d.requests().into_iter();
    let n = subscribed.filter(|r| r.known_op() == Some(Op::Subscribe));
    assert_eq!(n.count(), 1, "on the connection it had");
    let _ = std::fs::remove_file(mute);
}
