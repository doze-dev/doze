use super::*;
use std::sync::{Arc, Mutex};

/// What a stack's daemon is asked for one request of a key.
fn asked(verb: StackVerb) -> Vec<StackVerb> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let to = Arc::clone(&seen);
    let stacks = Stacks(Arc::new(move |ask: &Routed| {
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
fn a_sleep_is_not_followed_by_a_wake() {
    assert_eq!(asked(StackVerb::Sleep), [StackVerb::Sleep]);
    assert_eq!(asked(StackVerb::On), [StackVerb::On, StackVerb::Wake]);
}
