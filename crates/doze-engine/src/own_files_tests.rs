#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
use super::*;

const LOG: &str = "app.log";
const CODE: &str = "a.ts";

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A watched file is written `at`, and has this in it.
fn text(at: Instant, print: Print) -> Change {
    Change {
        at,
        not_before: Some(at),
        what: What::Text(print),
    }
}

/// An app whose starts take 200 ms, and a clock.
struct App {
    own: Own,
    now: Instant,
    restarts: usize,
    /// What its programs wrote so far; `None`: the system does not say.
    wrote: Option<u64>,
}

impl App {
    fn new() -> App {
        let mut app = App {
            own: Own::default(),
            now: Instant::now(),
            restarts: 0,
            wrote: None,
        };
        app.start();
        app
    }

    fn start(&mut self) {
        self.own.starts(self.now);
        self.now += ms(200);
        self.own.is_over(self.now, self.wrote);
    }

    /// `file` changes `after` the last thing that happened, and what comes of it is done.
    fn change(&mut self, after: Duration, file: &str, print: Print) -> Next {
        self.now += after;
        let changes = [(PathBuf::from(file), text(self.now, print))].into();
        let next = self.own.next(&changes, self.wrote);
        if matches!(next, Next::Restart(_)) {
            self.restarts += 1;
            self.start();
        }
        next
    }

    fn restarts(&mut self, after: Duration, file: &str) -> bool {
        matches!(self.change(after, file, None), Next::Restart(_))
    }

    fn quiet(&mut self, after: Duration, file: &str) -> Option<Duration> {
        match self.change(after, file, None) {
            Next::Held(of) if of[0].0 == Path::new(file) => of[0].1.map(|q| q.0),
            other => panic!("{other:?}"),
        }
    }

    /// The latest wait is over with nothing changed meanwhile.
    fn wait(&mut self, quiet: Duration, file: &str) -> Next {
        let turn = self.own.turns;
        assert!(self.own.wait_is_over(Path::new(file), turn));
        self.change(quiet, file, None)
    }
}

/// A file written at the same moment after each start, whatever that is, is followed three times, three times more once it
/// was left alone, and then not; one written without a pause is not followed after the three.
#[test]
fn a_file_the_app_writes_after_each_start_does_not_restart_it_for_ever() {
    for after in [0, 900, 3_000, 5_000, 20_000] {
        let mut app = App::new();
        for _ in 0..3 {
            assert!(app.restarts(ms(after), LOG), "{after}");
        }
        // As late as a busy machine makes it.
        assert_eq!(app.quiet(ms(after + 200), LOG), Some(QUIET[0]), "{after}");
        assert!(matches!(app.wait(QUIET[0], LOG), Next::Restart(_)));
        assert_eq!(app.quiet(ms(after), LOG), Some(QUIET[1]));
        assert!(matches!(app.wait(QUIET[1], LOG), Next::Restart(_)));
        assert_eq!(app.quiet(ms(after), LOG), Some(QUIET[2]));
        assert!(matches!(app.wait(QUIET[2], LOG), Next::Restart(_)));
        assert_eq!(app.quiet(ms(after), LOG), None);
        assert_eq!(app.restarts, 6);
    }
    let mut app = App::new();
    while app.restarts(ms(3_000), LOG) {}
    for _ in 0..100 {
        let turn = app.own.turns;
        assert_eq!(app.quiet(ms(3_000), LOG), Some(QUIET[0]));
        assert!(
            !app.own.wait_is_over(Path::new(LOG), turn),
            "a write ends the wait before"
        );
    }
    assert_eq!(app.restarts, 3);
}

/// While one file is held, a save of another restarts at once, and the first is held still after that. Two files the app
/// writes, each at its own moment, are both held in the end.
#[test]
fn another_file_is_followed_while_one_is_held() {
    let mut app = App::new();
    while app.restarts(ms(1_000), LOG) {}
    for pause in [4_000, 1_500, 9_000] {
        assert!(app.restarts(ms(pause), CODE));
        assert!(!app.restarts(ms(1_000), LOG));
    }
    let mut app = App::new();
    for _ in 0..100 {
        if !app.restarts(ms(1_000), LOG) {
            app.restarts(ms(4_000), "app.db");
        }
    }
    assert_eq!(app.restarts, 6);
}

/// Somebody who saves one file again and again, with the pauses that people make, is followed each time.
#[cfg(not(windows))]
#[test]
fn one_who_saves_often_is_followed_each_time() {
    let mut app = App::new();
    for (i, pause) in [
        4_000, 9_000, 2_500, 12_000, 7_000, 300, 15_000, 6_000, 21_000, 3_500, 8_000, 5_000, 60_000,
    ]
    .into_iter()
    .cycle()
    .take(130)
    .enumerate()
    {
        assert!(app.restarts(ms(pause), CODE), "save {i}");
    }
}

/// However evenly the saves come, they are a person's while the app writes nothing, and one made to a file of the app's
/// own is followed at once too.
#[test]
fn what_changes_while_the_app_writes_nothing_is_not_its_own() {
    let mut app = App::new();
    app.wrote = Some(500);
    app.start();
    for _ in 0..50 {
        assert!(app.restarts(ms(1_500), CODE));
        app.start();
    }
    let mut n = 500;
    let mut held = |app: &mut App| {
        n += 10;
        app.wrote = Some(n);
        !app.restarts(ms(3_000), LOG)
    };
    let mut app = App::new();
    while !held(&mut app) {}
    assert!(held(&mut app));
    assert!(app.restarts(ms(3_000), LOG), "nothing written since");
}

/// A person's file that was taken for the app's own waits for itself alone: the app may write its log without a pause.
#[test]
fn one_file_that_is_never_quiet_keeps_no_other_waiting() {
    let mut app = App::new();
    let both = |app: &mut App| {
        app.now += ms(700);
        let one = |f: &str| (PathBuf::from(f), text(app.now, None));
        app.own.next(&[one(CODE), one(LOG)].into(), None)
    };
    while matches!(both(&mut app), Next::Restart(_)) {
        app.start();
    }
    let code = app.own.files[Path::new(CODE)].turn.unwrap();
    for _ in 0..9 {
        app.quiet(ms(1_000), LOG);
    }
    assert!(app.own.wait_is_over(Path::new(CODE), code));
    assert!(app.restarts(ms(1_000), CODE));
}

/// Saves that come as evenly as a program's are held, and the last one is applied: when they stop, or at the next save.
#[test]
fn the_last_of_saves_taken_for_a_programs_is_applied() {
    let mut app = App::new();
    while app.restarts(ms(3_000), CODE) {}
    assert!(matches!(app.wait(QUIET[0], CODE), Next::Restart(_)));
    assert!(app.restarts(ms(7_000), CODE), "another moment");
    // Also where nothing waits any more.
    let mut app = App::new();
    while app.restarts(ms(3_000), CODE) {}
    for quiet in QUIET {
        app.wait(quiet, CODE);
        if quiet != ALONE {
            app.quiet(ms(3_000), CODE);
        }
    }
    assert_eq!(app.quiet(ms(3_000), CODE), None);
    assert!(app.restarts(SOON, CODE));
}

/// What a start writes again as it was is no change; what a person saves as it was is one.
#[test]
fn a_start_that_writes_the_same_again_is_not_followed() {
    let same = Some(Sum([1; 32]));
    let mut app = App::new();
    assert!(matches!(app.change(ms(0), LOG, same), Next::Restart(_)));
    for _ in 0..20 {
        assert_eq!(app.change(ms(100), LOG, same), Next::Nothing);
        app.start();
    }
    assert!(matches!(app.change(ms(5_000), LOG, same), Next::Restart(_)));
    // Read otherwise since: the same as before is another again.
    app.own.has_read(Path::new(LOG));
    assert!(matches!(app.change(ms(0), LOG, same), Next::Restart(_)));
}

/// A log that has another name at each start is one file.
#[test]
fn a_file_with_a_number_in_its_name_is_the_same_at_each_start() {
    let mut app = App::new();
    let mut n = 0;
    while app.restarts(ms(1_000), &format!("log/run-{n}.log")) {
        n += 1;
        assert!(n < 10, "for ever");
    }
    assert_eq!(app.restarts, 3);
    for (name, counted) in [
        ("src/run-12.log", "src/run-#.log"),
        ("src9/3f2a9b_c0.map", "src9/#_#.map"),
        ("src/page.ts", "src/page.ts"),
        ("a/..", "a/.."),
    ] {
        assert_eq!(counted_as(Path::new(name)), PathBuf::from(counted));
    }
}

/// Saves that mend an app that failed come when nothing of it runs: each is followed, however evenly they come. What was
/// written before the end may be the program's.
#[test]
fn what_is_saved_after_the_end_is_a_persons() {
    for (after, followed) in [(ms(3_000), 50), (ms(0), 3)] {
        let mut app = App::new();
        app.own.ends(app.now);
        for _ in 0..50 {
            if app.restarts(after, CODE) {
                app.own.ends(app.now);
            }
        }
        assert_eq!(app.restarts, followed);
    }
    // The disk does not say when.
    let mut app = App::new();
    app.own.ends(app.now);
    let one = Change {
        not_before: None,
        ..text(app.now + ms(3_000), None)
    };
    let changes = [(PathBuf::from(CODE), one)].into();
    for _ in 0..4 {
        app.own.next(&changes, None);
        app.own.starts(app.now);
        app.own.is_over(app.now, None);
        app.own.ends(app.now);
    }
    assert!(matches!(app.own.next(&changes, None), Next::Held(_)));
}

/// What a person asks for, or saves, starts the counts anew: each does for an `env_file`, the first alone for a watched file.
#[test]
fn a_person_starts_the_count_anew() {
    let env = |app: &mut App| {
        app.now += ms(100);
        let change = Change {
            what: What::Variables("KEY".into(), None),
            ..text(app.now, None)
        };
        let next = app
            .own
            .next(&[(PathBuf::from(".env"), change)].into(), None);
        let restarts = matches!(next, Next::Restart(_));
        if restarts {
            app.start();
        }
        restarts
    };
    let mut app = App::new();
    while env(&mut app) {}
    assert_eq!(app.own.behind("api").len(), 1);
    assert!(app.restarts(ms(5_000), CODE));
    assert_eq!(app.own.behind("api").len(), 0, "it has both now");
    assert!(env(&mut app));
    while env(&mut app) {}
    app.own.forgive();
    assert!(env(&mut app));
    // The app's own log is no person: with both, it is left alone in the end.
    let mut app = App::new();
    for _ in 0..200 {
        env(&mut app);
        app.restarts(ms(1_000), LOG);
    }
    assert!(app.restarts < 20 && !env(&mut app), "{}", app.restarts);
    let said = app.own.behind("api");
    assert_eq!(said.len(), 2, "{said:?}");
    app.own.forgive();
    assert!(app.restarts(ms(1_000), LOG));
}

/// A log that is written every second counts as the app's own also on a machine that is busy now and then: a start takes so
/// long that the second line comes before it is over.
#[test]
fn a_start_that_takes_longer_makes_no_person_of_the_app() {
    let mut app = App::new();
    for takes in [200, 2_100, 200, 2_100, 200, 200, 200] {
        // The latest line that was written by then, or the first one after the start.
        let last = (takes / 1_000).max(1) * 1_000;
        app.now = app.own.began.unwrap();
        let at = app.now + ms(last);
        app.own.is_over(app.now + ms(takes), None);
        let changes = [(PathBuf::from(LOG), text(at, None))].into();
        if matches!(app.own.next(&changes, None), Next::Restart(_)) {
            app.restarts += 1;
        }
        app.now = at.max(app.own.over.unwrap());
        app.own.starts(app.now);
    }
    assert_eq!(app.restarts, 3);
}

/// A database's journal is there for a moment at each write, and seen at some of them only: it is counted as the database.
#[test]
fn what_is_made_beside_a_held_file_is_held_with_it() {
    let mut app = App::new();
    while app.restarts(ms(5_000), "x.db") {}
    for pause in [700, 5_000, 1_300, 9_000] {
        assert!(!app.restarts(ms(pause), "x.db-journal"), "{pause}");
    }
    assert!(app.restarts(ms(700), "x.dbx"), "another file");
    assert!(app.restarts(ms(700), "other/x.db-journal"));
}
