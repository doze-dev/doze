#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
use super::*;

const LOG: &str = "app.log";
const CODE: &str = "a.ts";

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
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
        let changes = [(PathBuf::from(file), (self.now, print))].into();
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

/// A file written at the same moment after each start, whatever that is, is followed three times, twice more once it was
/// left alone, and then not; one written without a pause is not followed after the three.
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
        assert_eq!(app.quiet(ms(after), LOG), None);
        assert_eq!(app.restarts, 5);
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
        let one = |f: &str| (PathBuf::from(f), (app.now, None));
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
    app.wait(QUIET[0], CODE);
    app.quiet(ms(3_000), CODE);
    app.wait(QUIET[1], CODE);
    assert_eq!(app.quiet(ms(3_000), CODE), None);
    assert!(app.restarts(SOON, CODE));
}

/// What a start writes again as it was is no change; what a person saves as it was is one.
#[test]
fn a_start_that_writes_the_same_again_is_not_followed() {
    let same = Some([1; 32]);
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
