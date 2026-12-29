//! What a command that shows no progress of its own (`wake`, `restart`, `sleep`, `task`) says while it waits: nothing for
//! the first seconds, then now and then what the daemon is at, or that it still waits.

use std::io::Write;
use std::time::{Duration, Instant};

/// What is over by then needs no words.
const AFTER: Duration = Duration::from_secs(5);
/// How often it is said again.
const EVERY: Duration = Duration::from_secs(10);

#[derive(Debug)]
pub(super) struct Told {
    what: String,
    from: Instant,
    last: Option<Instant>,
}

impl Told {
    /// Of `target`; empty: of everything.
    pub(super) fn of(target: &str) -> Told {
        let what = match target {
            "" => "everything".to_owned(),
            name => name.to_owned(),
        };
        Told {
            what,
            from: Instant::now(),
            last: None,
        }
    }

    /// Called between the steps of the wait, with what the start is `at` when the daemon says so.
    pub(super) fn poll(&mut self, err: &mut dyn Write, at: Option<&str>) {
        let so_far = self.from.elapsed();
        if so_far < AFTER || self.last.is_some_and(|last| last.elapsed() < EVERY) {
            return;
        }
        self.last = Some(Instant::now());
        let _ = match at {
            Some(at) => writeln!(err, "{}: {at}", self.what),
            None => writeln!(
                err,
                "still waiting for {}, {}s so far",
                self.what,
                so_far.as_secs()
            ),
        };
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_long_wait_says_what_for_now_and_then() {
        let mut told = Told::of("db");
        let mut err = Vec::new();
        told.poll(&mut err, None);
        assert!(err.is_empty(), "at once it says nothing");
        told.from = Instant::now().checked_sub(AFTER).unwrap();
        told.poll(&mut err, Some("running setup: x · 4s"));
        told.poll(&mut err, Some("running setup: x · 5s"));
        told.last = Instant::now().checked_sub(EVERY);
        told.poll(&mut err, None);
        let said = String::from_utf8(err).unwrap();
        assert_eq!(
            said,
            "db: running setup: x · 4s\nstill waiting for db, 5s so far\n"
        );
    }
}
