use super::*;
use std::sync::{Arc, Mutex};

/// The way to a stack's daemon that does `ask`.
fn asks(ask: Arc<super::super::Ask>) -> Stacks {
    Stacks {
        ask,
        tell: Arc::new(|_| {}),
    }
}

/// What a stack's daemon is asked for one request of a key.
fn asked(verb: StackVerb) -> Vec<StackVerb> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let to = Arc::clone(&seen);
    let stacks = asks(Arc::new(move |ask: &Routed| {
        to.lock().unwrap().push(ask.verb);
        Ok(())
    }));
    let ask = Routed {
        name: "market-db-1".into(),
        stack: "market".into(),
        block: "db".into(),
        verb,
    };
    turn(&stacks, &ask).unwrap();
    seen.lock().unwrap().clone()
}

#[test]
fn a_stacks_restart_is_its_off_then_on_and_a_refused_off_is_not_turned_on() {
    for refuse in [false, true] {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let to = Arc::clone(&seen);
        let stacks = asks(Arc::new(move |ask: &Routed| {
            to.lock().unwrap().push(ask.verb);
            if refuse { Err("no".into()) } else { Ok(()) }
        }));
        let of = |verb| Routed {
            name: "market-db-1".into(),
            stack: "market".into(),
            block: "db".into(),
            verb,
        };
        let mut said = false;
        let done = turn_over(&stacks, (&of(StackVerb::Off), &of(StackVerb::On)), || {
            said = true;
        });
        let expected: &[StackVerb] = if refuse {
            &[StackVerb::Off]
        } else {
            &[StackVerb::Off, StackVerb::On, StackVerb::Wake]
        };
        assert_eq!(
            (done.is_err(), said, seen.lock().unwrap().as_slice()),
            (refuse, true, expected)
        );
    }
}

#[test]
fn a_sleep_is_not_followed_by_a_wake() {
    assert_eq!(asked(StackVerb::Sleep), [StackVerb::Sleep]);
    assert_eq!(asked(StackVerb::On), [StackVerb::On, StackVerb::Wake]);
}

/// Every stop of a group's is waited for on the way out, not only that they were handed on: an engine that has not
/// answered them gets its whole time.
#[test]
fn leaving_waits_for_each_stop_of_a_group() {
    let dir = std::env::temp_dir().join(format!("dz-leave-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let socket = dir.join("e.sock");
    // It takes every call and never says a word.
    let silent = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let (tx, _rx) = super::super::inbox::channel();
    let engine = Engine::start(
        &Options {
            socket,
            log: dir.join("engine.log"),
            inv: doze_containers_view::Invocation::DZC,
            version: "0".into(),
            color: false,
            zone: None,
            stacks: asks(Arc::new(|_| Ok(()))),
        },
        tx,
    );
    let from = Instant::now();
    engine.leave();
    assert!(
        from.elapsed() < TOLD,
        "nothing was asked: {:?}",
        from.elapsed()
    );
    let stops = ["a", "b"].map(|id| Cmd::Stop(id.into()));
    engine.ask(Cmd::Together(stops.into()));
    let from = Instant::now();
    engine.leave();
    assert!(from.elapsed() >= TOLD, "{:?}", from.elapsed());
    drop(silent);
    std::fs::remove_dir_all(&dir).unwrap();
}
