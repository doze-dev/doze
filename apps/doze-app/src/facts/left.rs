//! What stacks left behind (Go `serve/leftovers.go`): the one look at the machine, shared by Needs you (its counts)
//! and Settings › Machine (the list, each with its way to clear it). Things are left behind when a stack goes down,
//! so it looks again when the running stacks change (and once more shortly after, past whatever was still exiting),
//! every few seconds only while the list is on screen, and otherwise seldom. The look is `doze_desk::settings::leftovers::{gather, find}`, run off the UI thread, and only reads:
//! the home's folders, the routes record. What a person is asked about is cleared by Settings alone, one click at a time;
//! what needs no asking is `strays`'.
//!
//! What starts or stops is out of step for a moment, so nothing is said to be left behind before two looks in a row found
//! it, nor before the app has its first list of stacks.
//!
//! A fixture's stacks are made up, so this machine's processes are not theirs to judge: a fixture finds none (its
//! Settings shows a staged machine instead).

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use doze_desk::StackView;
use doze_desk::settings::Leftover;
use doze_desk::settings::leftovers;
use gpui::{AsyncApp, Context, WeakEntity};

use super::strays::{self, Strays};
use super::{Facts, Mode};
use crate::aside::Aside as _;

/// How soon the machine is looked at again while the list shows, and after the stacks changed.
const SOON: Duration = Duration::from_secs(15);

/// How often otherwise, for what nothing announces.
const SELDOM: Duration = Duration::from_secs(5 * 60);

/// One finished look.
pub(crate) struct Look {
    at: Instant,
    /// What it was taken of: the stacks running then, and how often it had been asked for again.
    of: (u64, u64),
    /// The stacks had changed since the look before it, so one more follows soon.
    settling: bool,
    /// All it found.
    raw: Vec<Leftover>,
    /// Those of them that the look before it had found too.
    found: Vec<Leftover>,
    /// What killed daemons left running, seen for the first time.
    strays: Strays,
}

impl Look {
    /// What there is to say; `None` while this look alone found something, which only the next one makes sure of.
    fn said(&self) -> Option<Vec<Leftover>> {
        (!self.found.is_empty() || self.raw.is_empty()).then(|| self.found.clone())
    }
}

/// Which stacks run, as one number.
fn running(stacks: &[StackView]) -> u64 {
    let mut h = DefaultHasher::new();
    for s in stacks {
        (&s.dir, s.running).hash(&mut h);
    }
    h.finish()
}

/// Whether to look again: `age` since the last look, whether what it was of has `changed`, and whether someone wants
/// it soon (the list is on screen, or the look before followed a change).
fn due(age: Duration, changed: bool, soon: bool) -> bool {
    changed || age >= if soon { SOON } else { SELDOM }
}

impl Facts {
    /// What stacks left behind, as last found (`None` while it is still looking); looks again when that is due.
    /// `stacks`: those of a hub that has looked at the disk ([`doze_desk::Hub::has_looked`]), else `None`: no look is taken.
    /// `on_screen`: the list itself is showing.
    pub(crate) fn leftovers(
        &mut self,
        home: &Path,
        stacks: Option<&[StackView]>,
        on_screen: bool,
        cx: &mut Context<Self>,
    ) -> Option<Vec<Leftover>> {
        if matches!(self.mode, Mode::Fixture) {
            return Some(Vec::new());
        }
        let stacks = stacks?;
        let of = (running(stacks), self.left_stale);
        let wanted = self
            .left
            .as_ref()
            .is_none_or(|l| due(l.at.elapsed(), l.of != of, on_screen || l.settling));
        if wanted && !self.left_asked {
            self.left_asked = true;
            let home = PathBuf::from(home);
            let admin = doze_os::privilege::admin_supported();
            let before = self.left.as_ref().map(|l| l.strays.clone());
            let job = cx.background_executor().aside(move || {
                let m = leftovers::gather(&home, admin);
                let strays = strays::sweep(&m, &before.unwrap_or_default());
                (leftovers::find(&m), strays)
            });
            cx.spawn(async move |this: WeakEntity<Facts>, cx: &mut AsyncApp| {
                let (raw, strays) = job.await;
                let _ = this.update(cx, |f, cx| {
                    f.left_asked = false;
                    let before = f.left.as_ref().map_or(&[][..], |l| &l.raw);
                    let found = leftovers::found_twice(before, &raw);
                    let changed = f.left.as_ref().is_none_or(|l| l.found != found);
                    // Another look soon settles what only this one found.
                    let settling = f.left.as_ref().is_none_or(|l| l.of != of)
                        || found.len() != raw.len()
                        || !strays.is_empty();
                    f.left = Some(Look {
                        at: Instant::now(),
                        of,
                        settling,
                        raw,
                        found,
                        strays,
                    });
                    // A look Settings asked for ends its "looking…" even when nothing changed.
                    let wanted = std::mem::take(&mut f.left_wanted);
                    if changed || wanted {
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        self.left.as_ref().and_then(Look::said)
    }

    /// A look is under way.
    pub(crate) fn looking_left(&self) -> bool {
        self.left_asked
    }

    /// Has the next call look again (after a clear); what was found stays until the new answer.
    pub(crate) fn forget_leftovers(&mut self) {
        self.left_wanted = true;
        self.left_stale += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "Nothing" is said only when nothing was found: one look that found something is still looking.
    #[test]
    fn what_one_look_found_is_neither_said_nor_denied() {
        let of = |id: &str| Leftover {
            id: id.into(),
            ..Leftover::default()
        };
        let look = |raw: &[Leftover], found: &[Leftover]| Look {
            at: Instant::now(),
            of: (0, 0),
            settling: false,
            raw: raw.to_vec(),
            found: found.to_vec(),
            strays: Vec::new(),
        };
        let (a, b) = (of("dir:/a"), of("dir:/b"));
        assert_eq!(look(&[], &[]).said(), Some(Vec::new()));
        assert_eq!(look(std::slice::from_ref(&a), &[]).said(), None);
        let one = std::slice::from_ref(&a);
        assert_eq!(look(&[a.clone(), b], one).said(), Some(one.to_vec()));
    }

    #[test]
    fn it_looks_on_a_change_soon_on_screen_and_seldom_otherwise() {
        let s = Duration::from_secs;
        assert!(due(s(0), true, false));
        assert!(!due(s(14), false, true) && due(s(15), false, true));
        assert!(!due(s(299), false, false) && due(s(300), false, false));
    }
}
