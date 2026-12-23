//! Following the engine without a gap: read it whole once, then its events from the read's number on; on a new
//! connection, resume from the number a client's model expects next, and read whole again only when the engine no
//! longer holds that far back. Kubernetes' informers work the same way (list, watch from the resource version,
//! resume from the last one, list again when it is gone), and so does the stack daemon's journal here.
//!
//! The engine keeps its last events (a ring) and replays every one it holds from the number asked for. A client
//! resuming for `next` asks from `next - 1`, the last event it folded (or, right after a read, the one before it):
//! if the engine still holds it, the replay begins with it, or with `next` when that one is not told to this client,
//! and everything after it is held too. A first event numbered past `next` means the engine may have let events go
//! that the client never saw: the engine is too far on, and a fresh read is the only truth. That costs at most one
//! read more than needed (an event the engine does not tell); it never misses one. A first event numbered before the
//! one asked from cannot come from that replay: the engine's numbering began again (it lost its record of the last
//! number), so what the client folded is from another count, and it reads whole again too.

/// What a resumed stream's event is, against where the client left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Told {
    /// New: fold it.
    Fold,
    /// Already folded (the replay begins with the last one seen): skip it.
    Seen,
    /// The engine no longer holds where the client left: read it whole again.
    Gap,
}

/// A resume, for a client whose model expects event `next`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resume {
    next: u64,
    first: bool,
}

impl Resume {
    /// A resume for a model that expects event `next`.
    #[must_use]
    pub fn new(next: u64) -> Resume {
        Resume { next, first: true }
    }

    /// The number to ask `events` from: the last one folded, so that the replay proves it is still held.
    #[must_use]
    pub fn since(self) -> u64 {
        self.next.saturating_sub(1)
    }

    /// What the stream's event numbered `seq` is. Only the first decides: the engine numbers its events in order.
    pub fn told(&mut self, seq: u64) -> Told {
        if !std::mem::replace(&mut self.first, false) {
            return Told::Fold;
        }
        match seq.cmp(&self.next) {
            std::cmp::Ordering::Less if seq < self.since() => Told::Gap,
            std::cmp::Ordering::Less => Told::Seen,
            std::cmp::Ordering::Equal => Told::Fold,
            std::cmp::Ordering::Greater => Told::Gap,
        }
    }
}

#[cfg(unix)]
impl crate::Client {
    /// Follows the engine's events, the stock's with them, until the stream ends or `each` says stop. With `next`
    /// (the number of the event a client's model expects next) it resumes from there; without, or when the
    /// engine no longer holds that far back, `read` reads the engine whole (and hands it to the model) and says
    /// the number its events follow from. Never wakes anything; nothing is read on a timer.
    ///
    /// # Errors
    /// `read`'s fault, or as [`crate::Client::stream`].
    pub fn follow(
        &mut self,
        next: Option<u64>,
        mut read: impl FnMut(&mut crate::Client) -> Result<Option<u64>, crate::Fault>,
        mut each: impl FnMut(crate::control::Event) -> bool,
    ) -> Result<(), crate::Fault> {
        let mut resume = next.map(Resume::new);
        loop {
            let since = match resume {
                Some(r) => Some(r.since()),
                None => read(self)?,
            };
            let mut gap = false;
            self.events_and_stock(since, |e| {
                match resume.as_mut().map_or(Told::Fold, |r| r.told(e.seq)) {
                    Told::Fold => each(e),
                    Told::Seen => true,
                    Told::Gap => {
                        gap = true;
                        false
                    }
                }
            })?;
            if !gap {
                return Ok(());
            }
            // The cancelled stream's last frames carry its own id: the reads that follow skip them.
            resume = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every first event a resume for 8 can meet, and an event after it.
    #[test]
    fn the_first_event_of_a_resume_says_whether_anything_was_lost() {
        assert_eq!(Resume::new(8).since(), 7);
        assert_eq!(Resume::new(0).since(), 0);
        let rows = [
            // Before the one asked from: the engine's numbers began again.
            (1, Told::Gap),
            (6, Told::Gap),
            (7, Told::Seen),
            (8, Told::Fold),
            (9, Told::Gap),
            (500, Told::Gap),
        ];
        for (seq, want) in rows {
            let mut r = Resume::new(8);
            assert_eq!(r.told(seq), want, "first event {seq}");
            assert_eq!(
                r.told(seq + 9),
                Told::Fold,
                "after {seq}, the stream is in order"
            );
        }
    }
}
