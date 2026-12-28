//! A start whose program listens, and not where it is waited for: a container with another `port` than its program's, an app
//! that ignores `$PORT`. More time seldom helps it, so it is said early. The start goes on all the same, for as long as any:
//! some programs open another port well before the one that counts (an admin page, RabbitMQ's cluster ports, a debugger).
//!
//! | What listens                                         | What follows                                       |
//! |------------------------------------------------------|----------------------------------------------------|
//! | nothing (slow, or still at work), or only a debugger | nothing                                            |
//! | the port that is waited for                          | nothing: whether it is ready is its check's to say |
//! | others, the same for [`Pace::said`]                  | said, once for a start                             |
//! | others, and one more opens or closes                 | the time begins again                              |

use std::time::{Duration, Instant};

/// How long things take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    /// How often a start is looked at.
    pub every: Duration,
    /// How long the same ports listen before they are said.
    pub said: Duration,
}

impl Pace {
    /// What every start goes by; only a test has another.
    pub const USUAL: Pace = Pace {
        every: Duration::from_secs(2),
        said: Duration::from_secs(3),
    };
}

/// Where debuggers listen from a program's first moment: node's, the JVM's and Python's.
const DEBUGGERS: [u16; 3] = [9229, 5005, 5678];

/// Of what a program listens on, what stands in the place of `port`: nothing once it listens there.
#[must_use]
pub fn instead_of(port: u16, listening: &[u16]) -> Vec<u16> {
    if listening.contains(&port) {
        return Vec::new();
    }
    let others = listening.iter().filter(|p| !DEBUGGERS.contains(p));
    others.copied().collect()
}

/// One start that is waited for at `port`.
#[derive(Debug, Clone)]
pub struct Elsewhere {
    port: u16,
    pace: Pace,
    /// What listened at the last look, and since when just that.
    same: Option<(Vec<u16>, Instant)>,
}

impl Elsewhere {
    #[must_use]
    pub fn new(port: u16, pace: Pace) -> Elsewhere {
        Elsewhere {
            port,
            pace,
            same: None,
        }
    }

    /// At `now`, `listening` is every port the program listens on. Those to be said: it has listened on them for a while, and
    /// not on the one that is waited for.
    pub fn look(&mut self, now: Instant, listening: &[u16]) -> Option<Vec<u16>> {
        let others = instead_of(self.port, listening);
        match &self.same {
            _ if others.is_empty() => self.same = None,
            Some((held, since)) if *held == others => {
                let so_long = now.saturating_duration_since(*since);
                return (so_long >= self.pace.said).then_some(others);
            }
            _ => self.same = Some((others, now)),
        }
        None
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// (seconds, what listens then) → what each look says.
    #[test]
    fn it_is_said_once_nothing_has_moved_for_a_while() {
        let say = |p: &[u16]| Some(p.to_vec());
        type Looks<'a> = Vec<(u64, &'a [u16], Option<Vec<u16>>)>;
        let cases: [(&str, Looks<'_>); 6] = [
            (
                "another port from the start",
                vec![
                    (2, &[11211], None),
                    (4, &[11211], None),
                    (6, &[11211], say(&[11211])),
                ],
            ),
            (
                "slow, and listens on nothing yet",
                vec![(2, &[], None), (30, &[], None), (59, &[], None)],
            ),
            (
                "others first, then its own",
                vec![
                    (2, &[4369], None),
                    (4, &[4369, 25672], None),
                    (8, &[4369, 25672], say(&[4369, 25672])),
                    (12, &[4369, 5672, 25672], None),
                    (40, &[4369, 5672, 25672], None),
                ],
            ),
            (
                "still opening ports",
                vec![
                    (2, &[1], None),
                    (20, &[1, 2], None),
                    (30, &[1, 2, 3], None),
                    (33, &[1, 2, 3], say(&[1, 2, 3])),
                ],
            ),
            (
                "only a debugger",
                vec![(2, &[9229], None), (40, &[9229], None)],
            ),
            (
                "a debugger, and another port",
                vec![(2, &[3000, 9229], None), (6, &[3000, 9229], say(&[3000]))],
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
