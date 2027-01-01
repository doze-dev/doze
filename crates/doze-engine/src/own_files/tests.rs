#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
use super::*;

#[path = "days_tests.rs"]
mod days;

const LOG: &str = "app.log";
const CODE: &str = "a.ts";

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A watched file is written `at`, and has this in it.
fn text(at: Instant, print: Print) -> Change {
    Change {
        at,
        again: false,
        not_before: Some(at),
        place: None,
        gone: false,
        what: What::Text(print),
    }
}

/// A file that was not there before is written `at`.
fn came(at: Instant) -> Change {
    Change {
        place: Some(PathBuf::from("src")),
        ..text(at, None)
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

    fn act(&mut self, changes: &Changes) -> Next {
        let next = self.own.next(changes, self.wrote);
        if matches!(next, Next::Restart(_)) {
            self.restarts += 1;
            self.start();
        }
        next
    }

    /// `file` changes `after` the last thing that happened, and what comes of it is done.
    fn change(&mut self, after: u64, file: &str, print: Print) -> Next {
        self.now += ms(after);
        self.act(&[(PathBuf::from(file), text(self.now, print))].into())
    }

    fn restarts(&mut self, after: u64, file: &str) -> bool {
        matches!(self.change(after, file, None), Next::Restart(_))
    }

    /// The wait for `file`, which changes `after` the last thing that happened.
    fn held(&mut self, after: u64, file: &str) -> Option<Duration> {
        match self.change(after, file, None) {
            Next::Held(of) if of[0].0 == Path::new(file) => of[0].1.map(|q| q.0),
            other => panic!("{other:?}"),
        }
    }

    /// The latest wait, of `file` that changed when it began, is over after `wait`, and it was not changed meanwhile.
    fn wait(&mut self, wait: Duration, file: &str) -> bool {
        let change = text(self.now, None);
        self.now += wait;
        assert!(self.own.wait_is_over(Path::new(file), self.own.turns));
        matches!(
            self.act(&[(PathBuf::from(file), change)].into()),
            Next::Restart(_)
        )
    }

    /// `file` changes `after` each start until that is not followed any more.
    fn proves(&mut self, after: u64, file: &str) {
        for _ in 0..2 {
            assert!(self.restarts(after, file));
        }
        for wait in [1_500, 2_200, 3_000].map(ms) {
            assert_eq!(self.held(after, file), Some(wait));
            assert!(self.wait(wait, file));
        }
        assert_eq!(self.held(after, file), None);
    }
}

/// A file written at the same moment after each start is not followed after six; at any other moment it is, and the row
/// begins anew.
#[test]
fn a_file_the_app_writes_after_each_start_does_not_restart_it_for_ever() {
    for after in [0, 900, 3_000, 5_000, 20_000, 90_000] {
        let mut app = App::new();
        app.proves(after, LOG);
        let said = &app.own.behind("api")[0].title;
        assert!(
            said.contains("app.log changes after each of its starts"),
            "{said}"
        );
        assert!(app.restarts(1_500, LOG), "{after}: another moment");
        assert_eq!(app.restarts, 6);
        assert_eq!(app.held(after, LOG), None, "{after}: it is still known");
        assert!(app.restarts(after + 1_500, LOG));
        app.proves(after + 1_500, LOG);
    }
}

/// An app that makes a file with another name at each start, and goes on writing it, is not restarted for ever; somebody's new
/// file is followed at any other moment, and is itself from the next start on.
#[test]
fn files_with_ever_other_names_are_counted_together() {
    for after in [0, 1_500] {
        let mut app = App::new();
        let out = |n: usize| PathBuf::from(format!("src/out-{n}.json"));
        let mut n = 0;
        while n < 20 {
            app.now += ms(after);
            match app.act(&[(out(n), came(app.now))].into()) {
                Next::Restart(_) => {}
                Next::Held(of) => {
                    let Some((wait, turn)) = of[0].1 else { break };
                    let change = text(app.now, None);
                    app.now += wait;
                    assert!(app.own.wait_is_over(&out(n), turn));
                    let next = app.act(&[(out(n), change)].into());
                    assert_eq!(next, Next::Restart(out(n)));
                }
                Next::Nothing => panic!("{n}"),
            }
            n += 1;
        }
        assert_eq!((n, app.restarts), (5, 5), "{after}");
        let said = &app.own.behind("api")[0].title;
        assert!(
            said.contains("a file such as out-5.json changes after each"),
            "{said}"
        );
        // It is written again in step, and is still the app's.
        let again = |app: &mut App, file: PathBuf, change: fn(Instant) -> Change| {
            app.now += ms(4_700);
            matches!(app.act(&[(file, change(app.now))].into()), Next::Restart(_))
        };
        assert!(again(&mut app, "src/mine.json".into(), came));
        assert!(app.own.came.is_empty(), "it is there now");
        assert!(again(&mut app, "src/mine.json".into(), |at| text(at, None)));
    }
}

/// One that makes a file with another name every five seconds is left alone in the end as well.
#[test]
fn a_new_name_every_few_seconds_does_not_restart_for_ever() {
    let mut app = App::new();
    for n in 0..200 {
        app.now += ms(5_000);
        let out = PathBuf::from(format!("src/log-{n}.json"));
        let change = text(app.now, None);
        if let Next::Held(of) = app.act(&[(out.clone(), came(app.now))].into())
            && let Some((wait, turn)) = of[0].1
        {
            app.now += wait;
            assert!(app.own.wait_is_over(&out, turn));
            app.act(&[(out, change)].into());
        }
    }
    assert!(app.restarts <= 12, "{}", app.restarts);
}

/// Whatever an app does right after its starts: ten restarts are made at once, then each waits, at last for a minute. A save
/// that comes later goes into the start that waits, which then comes soon, and a start that is left alone ends the row.
#[test]
fn a_long_row_of_restarts_gets_slower() {
    let mut app = App::new();
    let (mut n, mut waits) = (0, Vec::new());
    // Another file each time, that no rule knows.
    let mut wrote = |app: &mut App| {
        n += 1;
        app.now += ms(100);
        app.act(&[(PathBuf::from(format!("out/{n}/x")), text(app.now, None))].into())
    };
    for _ in 0..32 {
        let Next::Held(of) = wrote(&mut app) else {
            assert!(waits.is_empty());
            continue;
        };
        let (wait, turn) = of[0].1.unwrap();
        waits.push(wait.as_secs());
        app.now += wait;
        assert!(app.own.wait_is_over(&of[0].0, turn));
        assert!(!app.own.wait_is_over(&of[0].0, turn), "once");
        assert!(matches!(app.act(&Changes::new()), Next::Restart(_)));
    }
    assert_eq!(waits[..16], [5; 16]);
    assert_eq!(waits[16..], [10, 20, 40, 60, 60, 60]);

    let Next::Held(first) = wrote(&mut app) else {
        panic!("it waits");
    };
    let said = &app.own.behind("api")[0].title;
    assert!(
        said.contains("restarted 32 times in a row by changes right after its starts"),
        "{said}"
    );
    let save = |app: &mut App, after: u64| {
        let Next::Held(of) = app.change(after, CODE, None) else {
            panic!("it waits");
        };
        let (wait, turn) = of[0].1.unwrap();
        assert_eq!(wait, ms(5_000));
        app.now += wait;
        assert!(app.own.wait_is_over(&of[0].0, turn));
        assert!(matches!(app.act(&Changes::new()), Next::Restart(_)));
    };
    save(&mut app, 30_000);
    let (path, wait) = &first[0];
    assert!(
        !app.own.wait_is_over(path, wait.unwrap().1),
        "that start has it"
    );
    // The next save is as soon in one; what comes at that moment again ends no wait.
    wrote(&mut app);
    save(&mut app, 9_000);
    wrote(&mut app);
    assert_eq!(app.change(9_000, "other", None), Next::Nothing);
    save(&mut app, 3_000);
    assert!(app.own.behind("api").is_empty());
    assert!(app.restarts(10_000, CODE), "the row is over");
    assert!(matches!(wrote(&mut app), Next::Restart(_)));
}

/// A wait is as long as it was, whatever happens to the file; a save of another ends it, and it is known still.
#[test]
fn a_wait_is_no_longer_for_a_change_meanwhile() {
    let mut app = App::new();
    app.restarts(3_000, CODE);
    app.restarts(3_000, CODE);
    app.held(3_000, CODE);
    let turn = app.own.turns;
    for _ in 0..3 {
        assert_eq!(app.change(400, CODE, None), Next::Nothing);
    }
    assert!(app.own.wait_is_over(Path::new(CODE), turn));
    assert!(app.restarts(200, CODE));
    let mut app = App::new();
    app.restarts(3_000, LOG);
    app.restarts(3_000, LOG);
    app.held(3_000, LOG);
    let turn = app.own.turns;
    assert!(app.restarts(400, CODE));
    assert!(!app.own.wait_is_over(Path::new(LOG), turn));
    // The start was not for it, and shows nothing more of it.
    assert_eq!(app.held(3_000, LOG), Some(ms(1_500)));
}

/// The start for a file whose wait was over did not come about, for what it is built by failed: the next save is followed.
#[test]
fn a_start_that_failed_keeps_no_save_waiting() {
    let mut app = App::new();
    app.restarts(3_000, CODE);
    app.restarts(3_000, CODE);
    app.held(3_000, CODE);
    app.own.wait_is_over(Path::new(CODE), app.own.turns);
    let changes = [(PathBuf::from(CODE), text(app.now, None))].into();
    assert!(matches!(app.own.next(&changes, None), Next::Restart(_)));
    assert!(app.own.behind("api").is_empty());
    assert!(app.restarts(4_000, CODE));
}

/// However evenly the saves come, they are a person's while the app writes nothing; that it is not known says nothing.
#[test]
fn what_changes_while_the_app_writes_nothing_is_not_its_own() {
    let mut app = App::new();
    app.wrote = Some(500);
    app.start();
    for _ in 0..50 {
        assert!(app.restarts(2_500, CODE));
        app.start();
    }
}

/// What a start writes again as it was is no change. What a person saves as it was is one, and so is a save that is undone
/// during the start: the program may have read what was there between.
#[test]
fn a_start_that_writes_the_same_again_is_not_followed() {
    let same = Some(Sum([1; 32]));
    let mut app = App::new();
    assert!(matches!(app.change(0, LOG, same), Next::Restart(_)));
    for _ in 0..20 {
        assert_eq!(app.change(100, LOG, same), Next::Nothing);
        app.start();
    }
    assert!(matches!(app.change(5_000, LOG, same), Next::Restart(_)));
    let undone = Change {
        again: true,
        ..text(app.now, same)
    };
    assert!(matches!(
        app.act(&[(PathBuf::from(LOG), undone)].into()),
        Next::Restart(_)
    ));
    // Changed after it was followed and before the program was started.
    app.own.changed_before_the_start(Path::new(LOG));
    assert!(matches!(app.change(0, LOG, same), Next::Restart(_)));
}

/// A log that has another name at each start is one file, and so is a database with its journal. Nothing that somebody may
/// save is another's.
#[test]
fn a_log_with_a_number_at_its_end_is_the_same_at_each_start() {
    let mut app = App::new();
    app.proves(1_000, "log/run-1.log");
    assert_eq!(app.held(1_000, "log/run-2.log"), None);
    for (name, counted) in [
        ("src9/run-12.log", "src9/run.log"),
        ("app-2026-12-30.log", "app.log"),
        ("app.log.2", "app.log"),
        ("app.log.2.gz", "app.log"),
        ("x.db-journal", "x.db"),
        ("s3.ts", "s3.ts"),
        ("page-2.ts", "page-2.ts"),
        ("001_a.sql", "001_a.sql"),
        ("auth.log.ts", "auth.log.ts"),
        ("a/..", "a/.."),
    ] {
        assert_eq!(counted_as(Path::new(name)), PathBuf::from(counted));
    }
}

/// Saves that mend an app that failed come when nothing of it runs: each is followed, however evenly they come. What was
/// written before the end may be the program's.
#[test]
fn what_is_saved_after_the_end_is_a_persons() {
    for (after, not_before, followed) in [(3_000, true, 50), (0, true, 2), (3_000, false, 2)] {
        let mut app = App::new();
        for _ in 0..50 {
            app.own.ends(app.now);
            app.now += ms(after);
            let change = Change {
                not_before: not_before.then_some(app.now),
                ..text(app.now, None)
            };
            if app.act(&[(PathBuf::from(CODE), change)].into()) == Next::Nothing {
                break;
            }
        }
        assert_eq!(app.restarts, followed, "{after} {not_before}");
    }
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
        matches!(
            app.act(&[(PathBuf::from(".env"), change)].into()),
            Next::Restart(_)
        )
    };
    let mut app = App::new();
    while env(&mut app) {}
    assert_eq!(app.own.behind("api").len(), 1);
    assert!(app.restarts(5_000, CODE));
    assert_eq!(app.own.behind("api").len(), 0, "it has both now");
    assert!(env(&mut app));
    while env(&mut app) {}
    app.own.forgive();
    assert!(env(&mut app));
    // The app's own log is no person.
    let mut app = App::new();
    app.proves(1_000, LOG);
    while env(&mut app) {}
    app.held(700, LOG);
    assert!(!env(&mut app));
    assert_eq!(app.own.behind("api").len(), 2);
    app.own.forgive();
    assert!(app.restarts(1_000, LOG));
}

/// Whatever is held or was written again as it was, a save that came with it is followed.
#[test]
fn a_save_beside_what_is_not_followed_is_followed() {
    let same = Some(Sum([1; 32]));
    for (first, print, then) in [
        ("i18n.ts", same, "s3.ts"),
        ("run-1.log", same, "run-2.log"),
        (LOG, None, "s3.ts"),
    ] {
        let mut app = App::new();
        match print {
            Some(_) => assert!(matches!(app.change(0, first, print), Next::Restart(_))),
            None => {
                app.proves(0, first);
                app.start();
            }
        }
        let both = [(first, 0, print), (then, 100, None)];
        let both = both.map(|(f, after, p)| (PathBuf::from(f), text(app.now + ms(after), p)));
        assert_eq!(app.act(&both.into()), Next::Restart(then.into()), "{first}");
    }
}
