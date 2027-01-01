#![allow(clippy::unwrap_used)]

use super::*;

const AFTER: Duration = Duration::from_secs(10);

/// How often one is asked over ten minutes of looks, two seconds apart, that hears a word every `every` seconds and
/// `answers`.
fn asked(every: Option<u64>, answers: bool) -> usize {
    let (mut q, start, mut n) = (Quiet::default(), Instant::now(), 0);
    for at in (0..600).step_by(2) {
        let now = start + Duration::from_secs(at);
        if q.due(every.map_or(1, |e| at / e), now, AFTER) {
            q.begin(now);
            n += 1;
            q.end(answers, now + ANSWERS_WITHIN);
        }
    }
    n
}

/// What a daemon that is well costs: nothing while it speaks, one question a minute while it is silent.
#[test]
fn a_daemon_that_is_well_is_not_asked_regularly() {
    assert_eq!(asked(Some(1), true), 0, "a page's meters");
    assert_eq!(asked(Some(5), true), 0, "Home's glance");
    assert_eq!(asked(None, true), 10, "ten minutes with nothing to say");
}

/// With no thread to be had it was not asked: the next look does.
#[test]
fn a_question_that_could_not_be_asked_is_due_still() {
    let (mut q, t) = (Quiet::default(), Instant::now());
    assert!(!q.due(1, t, AFTER) && q.due(1, t + AFTER, AFTER));
    q.begin(t + AFTER);
    q.not_asked();
    assert!(q.due(1, t + AFTER, AFTER));
}

#[test]
fn one_that_hangs_is_asked_again_ever_less_often() {
    let n = asked(None, false);
    assert!((8..=12).contains(&n), "{n}");
}

#[test]
fn a_word_ends_the_silence_and_showing_the_window_asks_once_more() {
    let (mut q, t) = (Quiet::default(), Instant::now());
    let at = |s| t + Duration::from_secs(s);
    assert!(!q.due(1, at(0), AFTER));
    assert!(q.due(1, at(10), AFTER));
    q.begin(at(10));
    assert!(!q.due(1, at(12), AFTER), "one question at a time");
    assert_eq!(q.end(false, at(15)), Some(AGAIN));
    assert!(!q.due(2, at(30), AFTER), "it spoke");
    assert!(q.hangs.is_none() && q.due(2, at(40), AFTER));
    q.begin(at(40));
    assert_eq!(q.end(true, at(40)), None);
    assert!(!q.due(2, at(98), AFTER));
    q.shown();
    assert!(q.due(2, at(98), AFTER));
}

/// One that answered once and is frozen since is found by the question after that.
#[test]
fn an_answer_counts_for_a_minute() {
    let (mut q, t) = (Quiet::default(), Instant::now());
    let at = |s| t + Duration::from_secs(s);
    assert!(!q.due(1, at(0), AFTER) && q.due(1, at(10), AFTER));
    q.begin(at(10));
    assert_eq!(q.end(true, at(10)), None);
    assert!(!q.due(1, at(69), AFTER));
    assert!(q.due(1, at(70), AFTER));
    q.begin(at(70));
    assert_eq!(q.end(false, at(80)), Some(AGAIN));
    assert!(q.due(1, at(90), AFTER));
}
