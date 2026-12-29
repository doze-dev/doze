//! The last lines of a log, read once. The engine is asked for so many lines, but a container that writes all the time
//! gives it more while it sends them, and may give them for ever. So only the last ones are held, whatever comes, and
//! the reading has an end of its own.

use crate::logs::Feed;
use doze_containers_client::LocalStream;
use std::collections::VecDeque;
use std::io::ErrorKind;
use std::time::{Duration, Instant};

/// How long the whole reading may take.
const TAKES: Duration = Duration::from_secs(5);
/// After so many bytes the last lines were sent long ago: what still comes was written since they were asked for.
const ENOUGH: usize = 8 << 20;
/// The most that the lines held weigh together, in bytes.
const WEIGHT: usize = 1 << 20;

/// The last lines so far.
#[derive(Debug)]
struct Last {
    lines: VecDeque<String>,
    most: usize,
    weight: usize,
}

impl Last {
    fn add(&mut self, lines: impl IntoIterator<Item = String>) {
        for line in lines {
            self.weight += line.len();
            self.lines.push_back(line);
            while self.lines.len() > self.most || (self.weight > WEIGHT && self.lines.len() > 1) {
                let Some(gone) = self.lines.pop_front() else {
                    break;
                };
                self.weight -= gone.len();
            }
        }
    }
}

/// The last `most` lines of `stream`: when it ends, when enough of it was read, or when the time is over. One that gave
/// nothing in that time could not be read. The wait is bounded in the read itself: a socket's own timeout cannot be set
/// on macOS once the engine has sent everything and closed.
pub(super) fn read(stream: &LocalStream, framed: bool, most: usize) -> Result<Vec<String>, String> {
    let (from, mut read) = (Instant::now(), 0);
    let mut last = Last {
        lines: VecDeque::new(),
        most,
        weight: 0,
    };
    let (mut feed, mut buf) = (Feed::new(framed), vec![0u8; 16 << 10]);
    while read < ENOUGH {
        // No wait at all would be one without an end.
        let wait = TAKES.saturating_sub(from.elapsed());
        match stream.read_within(&mut buf, Some(wait.max(Duration::from_millis(1)))) {
            Ok(0) => break,
            Ok(n) => {
                read += n;
                last.add(feed.push(buf.get(..n).unwrap_or_default()));
                if wait.is_zero() {
                    break;
                }
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                if read == 0 {
                    let secs = TAKES.as_secs();
                    return Err(format!("the engine sent nothing for {secs} s"));
                }
                break;
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    last.add(feed.rest());
    Ok(last.lines.into())
}

#[cfg(test)]
#[path = "last_lines_tests.rs"]
mod tests;
