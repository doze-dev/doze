//! Whether connections go through to an instance that is awake: no, while its data is new and somebody may still act on
//! the old one (a shared container's, `crate::share`). Every other instance has no gate, and nothing here is asked of it.
//!
//! A connection that comes while the gate is shut is ended at once, never kept waiting, and one from before ends when it
//! shuts: whoever connects again afterwards knows, or can know, what it finds.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct State {
    open: bool,
    /// How many times it was shut.
    shut: u64,
}

/// The gates, by instance. Copies are the same ones.
#[derive(Debug, Clone, Default)]
pub struct Gates(Arc<Mutex<BTreeMap<String, watch::Sender<State>>>>);

/// Which shutting of a gate somebody means: it opens only what nobody shut again since.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Turn(u64);

/// A connection that came while the gate was open, or to an instance that has none.
#[derive(Debug, Default)]
pub struct Pass(Option<(watch::Receiver<State>, u64)>);

impl Gates {
    /// `name` has a gate from now on.
    pub fn put(&self, name: &str, open: bool) {
        let state = State { open, shut: 0 };
        crate::lock(&self.0).insert(name.to_owned(), watch::Sender::new(state));
    }

    /// `name` has none any more.
    pub fn take(&self, name: &str) {
        crate::lock(&self.0).remove(name);
    }

    /// Shuts it, and ends every connection through it.
    pub fn shut(&self, name: &str) {
        if let Some(gate) = crate::lock(&self.0).get(name) {
            gate.send_modify(|s| {
                s.open = false;
                s.shut += 1;
            });
        }
    }

    /// Opens it, unless it was shut again since `turn`.
    pub fn open(&self, name: &str, turn: Turn) {
        if let Some(gate) = crate::lock(&self.0).get(name) {
            gate.send_modify(|s| s.open = s.open || s.shut == turn.0);
        }
    }

    /// The last shutting of it; `None`: it has no gate.
    pub fn turn(&self, name: &str) -> Option<Turn> {
        self.now(name).map(|s| Turn(s.shut))
    }

    /// Whether connections go through.
    pub fn is_open(&self, name: &str) -> bool {
        self.now(name).is_none_or(|s| s.open)
    }

    fn now(&self, name: &str) -> Option<State> {
        crate::lock(&self.0).get(name).map(|g| *g.borrow())
    }

    /// Comes back once it is open, or is no more.
    pub async fn opened(&self, name: &str) {
        let gate = crate::lock(&self.0).get(name).map(watch::Sender::subscribe);
        if let Some(mut gate) = gate {
            let _ = gate.wait_for(|s| s.open).await;
        }
    }

    /// A connection to `name` has come; `None`: the gate is shut.
    pub fn arrive(&self, name: &str) -> Option<Pass> {
        let gate = crate::lock(&self.0).get(name).map(watch::Sender::subscribe);
        let Some(gate) = gate else {
            return Some(Pass(None));
        };
        let now = *gate.borrow();
        now.open.then_some(Pass(Some((gate, now.shut))))
    }
}

impl Pass {
    /// Whether the gate was never shut since it came.
    pub fn good(&self) -> bool {
        let Pass(gate) = self;
        gate.as_ref()
            .is_none_or(|(g, turn)| g.borrow().shut == *turn)
    }

    /// Comes back once the gate was shut since it came.
    pub async fn ended(&mut self) {
        if let Pass(Some((gate, turn))) = self {
            let turn = *turn;
            if gate.wait_for(|s| s.shut != turn).await.is_ok() {
                return;
            }
        }
        std::future::pending::<()>().await;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::time::Duration;

    async fn over(p: &mut Pass) -> bool {
        tokio::time::timeout(Duration::from_millis(20), p.ended())
            .await
            .is_ok()
    }

    #[tokio::test]
    async fn who_came_before_it_was_shut_does_not_go_through_after() {
        let gates = Gates::default();
        let mut none = gates.arrive("app").unwrap();
        gates.put("db", true);
        let mut early = gates.arrive("db").unwrap();
        gates.shut("db");
        let first = gates.turn("db").unwrap();
        assert!(gates.arrive("db").is_none() && !gates.is_open("db"));
        assert!(!early.good() && over(&mut early).await);
        // Shut again: who knew of the first time alone opens nothing.
        gates.shut("db");
        let second = gates.turn("db").unwrap();
        gates.open("db", first);
        assert!(!gates.is_open("db"));
        gates.open("db", second);
        gates.opened("db").await;
        assert!(!early.good(), "it is from before");
        let mut late = gates.arrive("db").unwrap();
        assert!(late.good() && !over(&mut late).await);
        // An instance without a gate is asked nothing.
        assert!(none.good() && !over(&mut none).await);
        gates.take("db");
        assert!(gates.is_open("db") && !over(&mut late).await);
    }
}
