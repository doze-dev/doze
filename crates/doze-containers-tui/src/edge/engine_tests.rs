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
