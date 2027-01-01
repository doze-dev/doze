//! The CPU time that a process and everything it started have used so far: two of these say how much worked in between,
//! however short its programs lived. A process that has ended is in the figure of the one that waited for it.

use super::{MOST, native::Reader};
use std::collections::BTreeSet;
use std::time::Duration;

/// The CPU time of `root` and all under it, with the ones of them that have ended. `None` when `root` is gone, or where
/// the system does not say.
#[must_use]
pub fn spent(root: u32) -> Option<Duration> {
    let reader = Reader::new()?;
    let mut total = reader.spent(root)?;
    let mut seen = BTreeSet::from([root]);
    let mut todo = reader.children(root);
    while let Some(pid) = todo.pop() {
        if seen.len() >= MOST || !seen.insert(pid) {
            continue;
        }
        if let Some(ns) = reader.spent(pid) {
            total = total.saturating_add(ns);
            todo.extend(reader.children(pid));
        }
    }
    Some(Duration::from_nanos(total))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// A shell whose work is all done by programs that have ended: what they used counts, and one that waits uses none.
    #[test]
    fn what_ended_children_used_is_counted() {
        let work = "i=0; while [ $i -lt 200000 ]; do i=$((i+1)); done";
        let mut busy = std::process::Command::new("/bin/sh")
            .args([
                "-c",
                &format!("/bin/sh -c '{work}'; /bin/sh -c '{work}'; sleep 30; :"),
            ])
            .spawn()
            .unwrap();
        let mut idle = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        // Over when the shell's only child is the `sleep`, whose time does not move.
        let mut used = Duration::ZERO;
        for _ in 0..600 {
            std::thread::sleep(Duration::from_millis(50));
            let now = spent(busy.id()).unwrap();
            if now == used && now > Duration::from_millis(50) {
                break;
            }
            used = now;
        }
        let rests = spent(idle.id()).unwrap();
        for c in [&mut busy, &mut idle] {
            let _ = c.kill();
            let _ = c.wait();
        }
        assert!(used > Duration::from_millis(50), "{used:?}");
        assert!(rests < Duration::from_millis(50), "{rests:?}");
        assert_eq!(spent(idle.id()), None, "gone");
    }
}
