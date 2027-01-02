//! What `bench --check` holds a run to: the frames a window left alone may draw, and the memory the app may hold with
//! that window still, hidden after use, and closed.
//!
//! Memory over its limit is read once more, [`AGAIN`] later, before the run fails: the system takes some of it back in
//! its own time. Nothing is judged while the display sleeps: the system then keeps drawables that the window gave up.

use std::time::Duration;

use gpui::AsyncApp;

use super::Watch;
use super::measure::{drawables, footprint};

/// From a reading over its limit to the second one: longer than the driver keeps its ~150 MB after a frame.
const AGAIN: Duration = Duration::from_secs(15);

/// The memory allowed in one state of the window.
pub(super) struct Memory {
    /// The state, as the readings and a failure name it.
    pub(super) state: &'static str,
    /// Megabytes of footprint.
    pub(super) footprint: Option<f64>,
    /// Window drawables held. A count, so one too many is seen where the footprint's margin hides it.
    pub(super) drawables: Option<usize>,
}

/// What one look at the process found.
#[derive(Debug, Clone, Copy, Default)]
struct Held {
    footprint: Option<f64>,
    drawables: Option<usize>,
}

impl Memory {
    fn read(footprint_too: bool, drawables_too: bool) -> Held {
        Held {
            footprint: footprint_too.then(footprint).flatten(),
            drawables: drawables_too.then(drawables).flatten().map(|d| d.count),
        }
    }

    /// What `held` is over, in words. A reading that failed counts: a limit nobody can read would hold nothing.
    fn over(&self, held: Held) -> Vec<String> {
        let mut over = Vec::new();
        match (self.footprint, held.footprint) {
            (Some(limit), Some(mb)) if mb > limit => over.push(format!(
                "{} footprint {mb:.0} MB over the limit of {limit:.0} MB",
                self.state
            )),
            (Some(_), None) => over.push(format!("{} footprint could not be read", self.state)),
            _ => {}
        }
        match (self.drawables, held.drawables) {
            (Some(limit), Some(n)) if n > limit => over.push(format!(
                "{} window holds {n} drawables, {limit} allowed",
                self.state
            )),
            (Some(_), None) => over.push(format!("{} drawables could not be read", self.state)),
            _ => {}
        }
        over
    }

    /// Reads the process and returns what it is over, twice in a row.
    pub(super) async fn broken(&self, cx: &mut AsyncApp) -> Vec<String> {
        let (f, d) = (self.footprint.is_some(), self.drawables.is_some());
        if !f && !d {
            return Vec::new();
        }
        for last in [false, true] {
            let held = cx
                .background_executor()
                .spawn(async move { Memory::read(f, d) })
                .await;
            println!(
                "held {} footprint_mb {} drawables {}",
                self.state,
                held.footprint
                    .map_or_else(|| "?".into(), |mb| format!("{mb:.0}")),
                held.drawables.map_or_else(|| "?".into(), |n| n.to_string()),
            );
            let over = self.over(held);
            if over.is_empty() {
                return over;
            }
            if cx.update(|_| doze_os::ui::display_asleep()) {
                println!("not judged, the display is asleep: {}", over.join("; "));
                return Vec::new();
            }
            if last {
                return over;
            }
            println!("read again in {} s: {}", AGAIN.as_secs(), over.join("; "));
            cx.background_executor().timer(AGAIN).await;
        }
        Vec::new()
    }
}

/// The frames a window left alone drew over those allowed it, and the footprint at the end of its idle time.
///
/// Hidden, none; glanced at (on screen, untouched), a frame when a word to the minute changes: `per_minute` for each
/// minute (or part of one) counted; in use, what moves.
pub(super) fn idle(drawn: u64, footprint: Option<f64>, w: &Watch) -> Vec<String> {
    let mut bad = Vec::new();
    let counted = w.idle.saturating_sub(3);
    let allowed = if w.hidden {
        0
    } else {
        w.per_minute * counted.div_ceil(60).max(1)
    };
    if drawn > allowed && (w.hidden || !w.in_use) {
        let how = if w.hidden { "hidden" } else { "glanced at" };
        bad.push(format!(
            "{drawn} frames drawn by a window {how} in {counted} s ({allowed} allowed)"
        ));
    }
    if let (Some(limit), Some(mb)) = (w.budget, footprint)
        && mb > limit
    {
        bad.push(format!(
            "idle footprint {mb:.0} MB over the {limit:.0} MB budget"
        ));
    }
    bad
}

/// Ends the run with exit 1 when anything is over its limit (the platform's quit would exit 0).
pub(super) fn judge(bad: &[String], w: &Watch) {
    if bad.is_empty() {
        println!("check ok");
        return;
    }
    for b in bad {
        eprintln!("doze-app bench: {b}");
    }
    w.end(1);
}

#[cfg(test)]
mod tests {
    use super::{Held, Memory};

    #[test]
    fn a_drawable_too_many_is_over_though_the_footprint_is_not() {
        let limit = Memory {
            state: "settled",
            footprint: Some(80.),
            drawables: Some(1),
        };
        let held = |mb, n| Held {
            footprint: Some(mb),
            drawables: Some(n),
        };
        assert!(limit.over(held(80., 1)).is_empty());
        assert_eq!(
            limit.over(held(71., 2)),
            ["settled window holds 2 drawables, 1 allowed"]
        );
        assert_eq!(
            limit.over(held(81., 1)),
            ["settled footprint 81 MB over the limit of 80 MB"]
        );
        assert_eq!(limit.over(Held::default()).len(), 2, "neither was read");
        let closed = Memory {
            state: "closed",
            footprint: None,
            drawables: Some(0),
        };
        assert!(closed.over(held(999., 0)).is_empty(), "no limit on it");
        assert_eq!(closed.over(held(10., 1)).len(), 1);
    }
}
