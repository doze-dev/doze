//! Which database clients are on this machine, for the lines ⌘K offers to copy: looked for on a thread of their own, as a
//! folder of PATH may be on a disk that hangs, and known from then on.

use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::apart::{self, lock};

/// The clients a line is written for ([`super::client_line`]).
const CLIENTS: [&str; 5] = ["psql", "redis-cli", "valkey-cli", "mongosh", "mysql"];

/// How often: one is installed now and then.
const EVERY: Duration = Duration::from_secs(30);

static HERE: LazyLock<Arc<Here>> = LazyLock::new(Arc::default);

/// What was found.
#[derive(Default)]
struct Here(Mutex<Seen>);

#[derive(Default)]
struct Seen {
    at: Option<Instant>,
    /// It is being looked for now. One look that hangs is the only one.
    looks: bool,
    found: Vec<&'static str>,
}

impl Here {
    /// Has them looked for again by `there` when that is due.
    fn look(self: &Arc<Self>, every: Duration, there: fn(&str) -> bool) {
        let mut seen = lock(&self.0);
        if seen.looks || seen.at.is_some_and(|at| at.elapsed() < every) {
            return;
        }
        let own = Arc::clone(self);
        seen.looks = apart::start("doze-desk clients", move || {
            crate::drawing::not_here("PATH is searched");
            let found = CLIENTS.into_iter().filter(|c| there(c)).collect();
            *lock(&own.0) = Seen {
                at: Some(Instant::now()),
                looks: false,
                found,
            };
        });
    }

    fn has(&self, prog: &str) -> bool {
        lock(&self.0).found.contains(&prog)
    }
}

/// Looks for them again when that is due, and waits for nothing.
pub(crate) fn look() {
    HERE.look(EVERY, |c| doze_os::which::which(c).is_some());
}

/// Whether `prog` was found when it was last looked.
pub(crate) fn has(prog: &str) -> bool {
    HERE.has(prog)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static ASKED: AtomicUsize = AtomicUsize::new(0);
    static DEAD: Mutex<()> = Mutex::new(());

    fn hangs(prog: &str) -> bool {
        ASKED.fetch_add(1, Ordering::SeqCst);
        drop(DEAD.lock());
        prog == "psql"
    }

    /// A folder of PATH on a disk that hangs: who looks goes on, no second look is begun, and it is found once the disk
    /// answers. The hub's one thread that finds stacks waited there for good.
    #[test]
    fn a_path_that_hangs_holds_up_nobody() {
        let here = Arc::<Here>::default();
        let disk = DEAD.lock().unwrap();
        let began = Instant::now();
        while ASKED.load(Ordering::SeqCst) == 0 {
            here.look(Duration::ZERO, hangs);
            assert!(began.elapsed() < Duration::from_secs(10));
        }
        here.look(Duration::ZERO, hangs);
        assert_eq!(ASKED.load(Ordering::SeqCst), 1, "one look at a time");
        assert!(!here.has("psql"));
        drop(disk);
        while !here.has("psql") {
            assert!(began.elapsed() < Duration::from_secs(10));
            std::thread::yield_now();
        }
        assert!(!here.has("mysql"));
    }
}
