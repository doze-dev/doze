//! Which projects come back by themselves after the computer restarted, or the person logged in again: those that ran
//! until the computer ended them, and no other. It is decided from the project's record alone and from how its state folder
//! was left, never from a guess:
//!
//! | The project                                                             | Then           |
//! |-------------------------------------------------------------------------|----------------|
//! | runs, or another doze is starting it                                    | left as it is  |
//! | was never brought up, or not since doze records this                    | stays down     |
//! | was ended by a person: `doze down`, the app's switch, an uninstall      | stays down     |
//! | was ended by an older doze, which does not say who asked                | stays down     |
//! | was ended for the shutdown, by the app                                  | comes back     |
//! | ran when the computer went off: power loss, or the system ended it      | comes back     |
//! | ended in order since this start of the computer, with nobody's `down`   | comes back     |
//! | was killed since this start of the computer while it was stopping       | comes back     |
//! | was killed since this start of the computer, or crashed                 | stays down     |
//! | was to come back at the last login and could not                        | is tried again |
//! | the system does not say which start of the computer this is             | stays down     |
//!
//! The first of these that is so counts. A daemon that crashed and was not started again before the computer restarted
//! cannot be told from one that a power loss ended: the last word a person had of it was `up`, so it comes back, asleep.
//!
//! The record keeps three words for this, and this module alone writes them: in which start of the computer the project was
//! last brought up (`up_in`; none after a person ended it), that its end was the computer's (`down_by`), and why it was not
//! brought back (`not_back`).

use crate::record::Project;
use time::OffsetDateTime;

/// What `down_by` says of an end that nobody asked for but the computer.
const COMPUTER: &str = "computer";

/// How the project's state folder was left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// It did not end: a daemon runs, or something has its lock.
    Runs,
    /// Its daemon took its pid file with it.
    InOrder,
    /// Its daemon was asked to stop, and was killed before it was done.
    MidStop,
    /// Its daemon left its pid file and was asked nothing.
    Killed,
}

impl Project {
    /// It was brought up at `now`, in the start `boot` of the computer.
    pub fn came_up(&mut self, now: OffsetDateTime, boot: Option<String>) {
        self.ended_by_person();
        self.last_up = Some(now);
        self.up_in = boot.unwrap_or_default();
    }

    /// A person ended it: it stays down until they bring it up.
    pub fn ended_by_person(&mut self) {
        self.up_in.clear();
        self.down_by.clear();
        self.not_back.clear();
    }

    /// It was ended because the computer goes off, or the person logs out.
    pub fn ended_by_computer(&mut self) {
        if !self.up_in.is_empty() {
            COMPUTER.clone_into(&mut self.down_by);
        }
    }

    /// It was to come back in the start `boot` of the computer, and was left down for the reason `why`.
    pub fn left_down(&mut self, boot: String, why: &str) {
        self.up_in = boot;
        self.not_back = why.to_owned();
    }

    /// Why it was not brought back at the last login, when it was to be.
    pub fn not_back(&self) -> Option<&str> {
        Some(self.not_back.as_str()).filter(|why| !why.is_empty())
    }

    /// Whether the computer ended it, and nobody has started or ended it since.
    pub fn is_ended_by_computer(&self) -> bool {
        self.down_by == COMPUTER
    }

    /// Whether it is to come back now, in the start `boot` of the computer: the table above.
    pub fn is_due_back(&self, boot: Option<&str>, ended: Ended) -> bool {
        let (Some(boot), false) = (boot, self.up_in.is_empty()) else {
            return false;
        };
        let by_older = self.last_down > self.last_up && !self.is_ended_by_computer();
        if ended == Ended::Runs || self.last_up.is_none() || by_older {
            return false;
        }
        self.not_back().is_some()
            || self.is_ended_by_computer()
            || self.up_in != boot
            || ended != Ended::Killed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use time::Duration;

    const NOW: Option<&str> = Some("boot-2");
    const ALL: [Ended; 4] = [Ended::Runs, Ended::InOrder, Ended::MidStop, Ended::Killed];

    fn at(minutes: i64) -> OffsetDateTime {
        OffsetDateTime::UNIX_EPOCH + Duration::minutes(minutes)
    }

    fn fresh() -> Project {
        Project::fresh(Path::new("p"))
    }

    /// Brought up in `boot`.
    fn up(boot: &str) -> Project {
        let mut p = fresh();
        p.came_up(at(1), Some(boot.to_owned()));
        p
    }

    /// In which ways of having ended `p` comes back.
    fn back(p: &Project) -> Vec<Ended> {
        let all = ALL.into_iter();
        all.filter(|e| p.is_due_back(NOW, *e)).collect()
    }

    const NOT_RUNNING: [Ended; 3] = [Ended::InOrder, Ended::MidStop, Ended::Killed];

    #[test]
    fn what_ran_when_the_computer_went_off_comes_back() {
        assert_eq!(back(&up("boot-1")), NOT_RUNNING);
    }

    #[test]
    fn what_ended_since_this_start_comes_back_unless_it_crashed() {
        assert_eq!(back(&up("boot-2")), [Ended::InOrder, Ended::MidStop]);
    }

    #[test]
    fn what_a_person_ended_stays_down() {
        for boot in ["boot-1", "boot-2"] {
            let mut p = up(boot);
            p.last_down = Some(at(2));
            p.ended_by_person();
            assert_eq!(back(&p), []);
            // The app's stop at a shutdown that comes later changes nothing of that.
            p.ended_by_computer();
            assert_eq!(back(&p), []);
        }
    }

    #[test]
    fn what_the_app_ended_for_the_shutdown_comes_back() {
        for boot in ["boot-1", "boot-2"] {
            let mut p = up(boot);
            p.last_down = Some(at(2));
            p.ended_by_computer();
            assert_eq!(back(&p), NOT_RUNNING);
            p.ended_by_person();
            assert_eq!(back(&p), []);
        }
    }

    #[test]
    fn what_came_back_after_a_shutdown_comes_back_after_a_power_loss_too() {
        let mut p = up("boot-0");
        p.last_down = Some(at(2));
        p.ended_by_computer();
        p.came_up(at(3), Some("boot-1".into()));
        assert_eq!(back(&p), NOT_RUNNING);
    }

    #[test]
    fn what_an_older_doze_ended_stays_down() {
        let mut p = up("boot-1");
        p.last_down = Some(at(2));
        assert_eq!(back(&p), []);
    }

    #[test]
    fn what_was_never_brought_up_stays_down() {
        assert_eq!(back(&fresh()), []);
        // By a doze from before this.
        let mut old = fresh();
        old.last_up = Some(at(1));
        assert_eq!(back(&old), []);
        // Started by something that is no `up`.
        let mut p = up("boot-1");
        p.last_up = None;
        assert_eq!(back(&p), []);
    }

    #[test]
    fn what_could_not_come_back_is_tried_at_the_next_login() {
        let mut p = up("boot-1");
        p.left_down("boot-2".into(), "its folder is gone");
        assert_eq!(p.not_back(), Some("its folder is gone"));
        assert_eq!(back(&p), NOT_RUNNING);
        p.came_up(at(3), Some("boot-2".into()));
        assert_eq!((p.not_back(), back(&p).len()), (None, 2));
    }

    #[test]
    fn nothing_comes_back_where_the_start_has_no_name() {
        for ended in ALL {
            assert!(!up("boot-1").is_due_back(None, ended));
        }
        let mut p = up("boot-1");
        p.came_up(at(3), None);
        assert_eq!(back(&p), []);
    }
}
