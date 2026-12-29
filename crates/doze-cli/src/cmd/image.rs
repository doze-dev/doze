//! The image that a start waits for, or what else it is at (a `setup` or `on_ready` command, a download), as the daemon
//! says it while the start is waited for. A download takes as long as the line needs, and whoever fetches it ends one that
//! stands still, as the daemon does a command that runs too long: while it goes on it is shown, and the time it takes is
//! not `--timeout`'s.

use doze_control::{Connection, Op, Pending, Request, Snapshot, words};
use std::path::Path;
use std::time::{Duration, Instant};

/// How often the daemon is asked. A start is most often over before the first time.
const EVERY: Duration = Duration::from_secs(1);

/// The one that a start of `target` waits for.
pub(super) struct Image<'a> {
    conn: &'a Connection,
    home: &'a Path,
    target: &'a str,
    asked: Option<Pending>,
    last: Instant,
    said: Option<String>,
}

impl<'a> Image<'a> {
    pub(super) fn of(conn: &'a Connection, home: &'a Path, target: &'a str) -> Image<'a> {
        Image {
            conn,
            home,
            target,
            asked: None,
            last: Instant::now(),
            said: None,
        }
    }

    /// How far it is, as last heard; `None`: no image is on its way. It does not wait for the daemon.
    pub(super) fn look(&mut self) -> Option<&str> {
        match &self.asked {
            Some(asked) => {
                if let Some(answer) = asked.poll(Duration::ZERO) {
                    self.asked = None;
                    self.said = answer.ok().and_then(|r| self.said_in(Snapshot::from(r)));
                }
            }
            None if self.last.elapsed() >= EVERY => {
                self.last = Instant::now();
                self.asked = self.conn.send(Request::op(Op::Status)).ok();
            }
            None => {}
        }
        self.said.as_deref()
    }

    fn said_in(&self, snap: Snapshot) -> Option<String> {
        let mut views = snap.instances;
        crate::shared::fold(self.home, &mut views, true);
        let snap = words::snapshot(Duration::ZERO, &views);
        let now = std::time::SystemTime::now();
        doze_display::waits_for_image(&snap, self.target).map(|p| match p.since {
            // Of an image its layers say that it moves.
            Some(_) if !p.said.starts_with("pulling") => p.so_far(now),
            _ => p.said.clone(),
        })
    }
}
