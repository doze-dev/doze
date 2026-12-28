//! A start whose program listens, and not where it is waited for: a container with another `port` than its program's, an app
//! that ignores `$PORT`. More time does not help it, so it is said early and the start does not go on for its whole time.
//!
//! Some programs open another port well before the one that counts (RabbitMQ its cluster ports, a debugger). So it is
//! first only said, and the start ends once nothing has moved for much longer:
//!
//! | What listens                                         | What follows                                    |
//! |------------------------------------------------------|-------------------------------------------------|
//! | nothing (slow, or still at work), or only a debugger | nothing: it has its whole time                  |
//! | the port that is waited for                          | nothing: whether it is ready is its check's to say |
//! | others, the same for [`Pace::said`]                  | said once, and the start goes on                |
//! | others, the same for [`Pace::sure`]                  | the start ends                                  |
//! | others, and one more opens or closes                 | the time begins again                           |

use std::time::{Duration, Instant};

/// How long things take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    /// How often a start is looked at.
    pub every: Duration,
    /// How long the same ports listen before they are said, and before the start ends.
    pub said: Duration,
    pub sure: Duration,
}

impl Pace {
    /// What every start goes by; only a test has another.
    pub const USUAL: Pace = Pace {
        every: Duration::from_secs(2),
        said: Duration::from_secs(3),
        sure: Duration::from_secs(20),
    };
}

/// Where debuggers listen from a program's first moment: node's, the JVM's and Python's.
const DEBUGGERS: [u16; 3] = [9229, 5005, 5678];

/// What a look at a start says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Nothing,
    /// It listens on these; to be said, once.
    Say(Vec<u16>),
    /// It listens on these, and will not on the one that is waited for.
    End(Vec<u16>),
}

/// One start that is waited for at `port`.
#[derive(Debug, Clone)]
pub struct Elsewhere {
    port: u16,
    pace: Pace,
    /// What listened at the last look, and since when just that.
    same: Option<(Vec<u16>, Instant)>,
    said: bool,
}

impl Elsewhere {
    #[must_use]
    pub fn new(port: u16, pace: Pace) -> Elsewhere {
        Elsewhere {
            port,
            pace,
            same: None,
            said: false,
        }
    }

    /// At `now`, `listening` is every port the program listens on.
    pub fn look(&mut self, now: Instant, listening: &[u16]) -> Step {
        if listening.contains(&self.port) {
            self.same = None;
            return Step::Nothing;
        }
        let others = listening.iter().filter(|p| !DEBUGGERS.contains(p));
        let others: Vec<u16> = others.copied().collect();
        if others.is_empty() {
            self.same = None;
            return Step::Nothing;
        }
        let since = match &self.same {
            Some((held, since)) if *held == others => *since,
            _ => {
                self.same = Some((others, now));
                return Step::Nothing;
            }
        };
        let so_long = now.saturating_duration_since(since);
        if so_long >= self.pace.sure {
            Step::End(others)
        } else if so_long >= self.pace.said && !std::mem::replace(&mut self.said, true) {
            Step::Say(others)
        } else {
            Step::Nothing
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// (seconds, what listens then) → what each look says.
    #[test]
    fn it_is_said_early_and_ends_only_when_nothing_moves() {
        let say = |p: &[u16]| Step::Say(p.to_vec());
        let end = |p: &[u16]| Step::End(p.to_vec());
        let no = || Step::Nothing;
        type Looks<'a> = Vec<(u64, &'a [u16], Step)>;
        let cases: [(&str, Looks<'_>); 6] = [
            (
                "another port from the start",
                vec![
                    (2, &[11211], no()),
                    (4, &[11211], no()),
                    (6, &[11211], say(&[11211])),
                    (8, &[11211], no()),
                    (22, &[11211], end(&[11211])),
                ],
            ),
            (
                "slow, and listens on nothing yet",
                vec![(2, &[], no()), (30, &[], no()), (59, &[], no())],
            ),
            (
                "others first, then its own",
                vec![
                    (2, &[4369], no()),
                    (4, &[4369, 25672], no()),
                    (8, &[4369, 25672], say(&[4369, 25672])),
                    (12, &[4369, 5672, 25672], no()),
                    (40, &[4369, 5672, 25672], no()),
                ],
            ),
            (
                "still opening ports",
                vec![
                    (2, &[1], no()),
                    (20, &[1, 2], no()),
                    (30, &[1, 2, 3], no()),
                    (49, &[1, 2, 3], say(&[1, 2, 3])),
                    (50, &[1, 2, 3], end(&[1, 2, 3])),
                ],
            ),
            (
                "only a debugger",
                vec![(2, &[9229], no()), (40, &[9229], no())],
            ),
            (
                "a debugger, and another port",
                vec![(2, &[3000, 9229], no()), (6, &[3000, 9229], say(&[3000]))],
            ),
        ];
        for (what, looks) in cases {
            let from = Instant::now();
            let mut e = Elsewhere::new(5672, Pace::USUAL);
            for (at, listening, want) in looks {
                let got = e.look(from + Duration::from_secs(at), listening);
                assert_eq!(got, want, "{what}, at {at} s");
            }
        }
    }
}
