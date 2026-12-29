//! The sheet of keys (`?`): opened from every screen, it leads with that screen's keys, is whole in a window of eighty
//! columns, and is all within reach in a small one.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
mod support;

use doze_containers_tui::{Key, Msg};
use support::*;

fn opened() -> Run {
    let mut run = Run::opened(awake(), containers());
    run.stock(shelf());
    run.asked.clear();
    run
}

#[test]
fn every_screen_opens_it_and_it_leads_with_that_screens_keys() {
    let screens = [
        ("", " Containers"),
        ("d", " Details"),
        ("de", " Environment and inspect"),
        ("di", " Environment and inspect"),
        ("df", " Files"),
        ("l", " A log"),
        ("L", " The engine's log"),
        (":images\n", " Images"),
        (":volumes\n", " Volumes"),
        (":disk\n", " Disk"),
        (":engine\n", " Engine"),
        (":settings\n", " Settings"),
    ];
    for (keys, title) in screens {
        let mut run = opened();
        run.keys(keys);
        let before = run.text(80, 24);
        run.keys("?");
        let sheet = run.text(80, 24);
        assert_eq!(sheet.lines().next(), Some(title), "{keys}: {sheet}");
        // Closed by a key that does nothing else.
        run.keys("x");
        assert_eq!(run.text(80, 24), before, "{keys}");
    }
    // Typed into a search it is a question mark.
    let mut run = opened();
    run.keys("l/?");
    assert_eq!(run.model.sheet, None);
    assert_eq!(run.model.logs.as_ref().unwrap().search.text, "?");
}

#[test]
fn it_is_whole_at_eighty_columns() {
    let mut run = opened();
    run.keys("?");
    run.assert_screen(
        80,
        "
 Containers
  ↑ ↓ j k  move                   ⌫        remove a stopped one
  g G      first, last            X        clear all stopped
  ⏎        open, wake, start      c        copy its address
  l        logs                   C        copy how to connect
  s        shell                  /        filter
  d        details                1…8      sort by a column
  z        sleep it               p        a pull's layers
  x        stop                   ⏎        on a group: open it
  R        restart

 Everywhere
  ^k       find anything          r        try again
  :        go to a view           esc      back
  Z        sleep the engine       q        back, or quit
  w        wake it                ^c       quit
  L        the engine's log

 Looking wakes nothing. In a pipe: dzc status -w




 esc back",
    );
}

#[test]
fn a_log_has_its_own() {
    let mut run = opened();
    run.keys("l?");
    run.assert_screen(
        60,
        "
 A log
  ↑ ↓ j k  scroll
  g G      top, bottom
  f        follow on, off
  /        search
  n N      match before, after
  w        wrap long lines
  s        save to a file
  [ ]      other containers

 Everywhere
  ^k       find anything
  esc      back
  q        back
  ^c       quit

 Looking wakes nothing. In a pipe: dzc status -w


 esc back",
    );
}

#[test]
fn all_of_it_is_within_reach_in_a_small_window() {
    let mut run = opened();
    run.model.size = Some((60, 20));
    run.keys("?");
    let mut seen = run.text(60, 20);
    assert!(seen.contains("below · j k scroll"), "{seen}");
    for _ in 0..40 {
        run.send(Msg::Key(Key::Down));
        seen.push_str(&run.text(60, 20));
    }
    let end = run.text(60, 20);
    assert!(end.contains("above") && !end.contains("below"), "{end}");
    let whole = {
        let mut run = opened();
        run.keys("?");
        run.text(60, 60)
    };
    for line in whole.lines().filter(|l| !l.trim().is_empty()) {
        assert!(seen.contains(line), "{line}");
    }
    // And back to its top at once.
    run.keys("g");
    assert!(run.text(60, 20).starts_with(" Containers"));
    run.keys("q");
    assert!(run.model.sheet.is_none() && !run.model.quit);
}
