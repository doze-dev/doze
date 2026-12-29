#![allow(clippy::unwrap_used)]
use super::*;

const SEC: Duration = Duration::from_secs(1);

fn vars(value: &str) -> BTreeMap<String, String> {
    BTreeMap::from([("KEY".to_owned(), value.to_owned())])
}

/// One instance and the time, which only the test moves.
struct Run {
    given: Given,
    now: Instant,
    starts: usize,
    /// When the wait is over, and which it is.
    wait: Option<(Instant, u64)>,
}

impl Run {
    /// Started once, which took `takes`.
    fn new(takes: Duration) -> Run {
        let mut run = Run {
            given: Given::default(),
            now: Instant::now(),
            starts: 0,
            wait: None,
        };
        run.start(takes);
        run
    }

    fn start(&mut self, takes: Duration) {
        self.given.starts();
        self.given.given(vars("then"));
        self.now += takes;
        self.given.is_over(self.now);
        self.starts += 1;
    }

    /// The file has other variables; whether it was started again for them.
    fn change(&mut self, takes: Duration) -> bool {
        match self.given.next(self.now) {
            Next::Restart => self.start(takes),
            Next::Wait(quiet, turn) => {
                self.wait = Some((self.now + quiet, turn));
                return false;
            }
            Next::Nothing => return false,
        }
        true
    }

    /// Time goes by, with nobody writing; whether it was started again meanwhile.
    fn pass(&mut self, time: Duration, takes: Duration) -> bool {
        let end = self.now + time;
        if let Some((at, turn)) = self.wait.filter(|(at, _)| *at <= end) {
            self.wait = None;
            self.now = at;
            if self.given.wait_is_over(turn) {
                return self.change(takes);
            }
        }
        self.now = end;
        false
    }
}

/// However long it takes to start, and however long after that it writes: it is left running in the end.
#[test]
fn a_program_that_writes_its_own_file_stays_up_in_the_end() {
    for takes in [0, 12, 40, 300, 900].map(|n| SEC * n) {
        for writes_after in [0, 1, 8, 25, 31, 35, 61, 120, 300, 590].map(|n| SEC * n) {
            let mut run = Run::new(takes);
            loop {
                run.pass(writes_after, takes);
                if !run.change(takes) && !run.pass(SEC * 3600, takes) {
                    break;
                }
                assert!(run.starts < 20, "{takes:?} {writes_after:?}: for ever");
            }
            assert_eq!(run.starts, 7, "{takes:?} {writes_after:?}");
        }
    }
}

/// One that writes again and again, with or without a start, is not started for each for ever either.
#[test]
fn a_program_that_goes_on_writing_stays_up_in_the_end() {
    for every in [2, 35, 90, 300, 590].map(|n| SEC * n) {
        let mut run = Run::new(SEC);
        for _ in 0..200 {
            run.pass(every, SEC);
            run.change(SEC);
        }
        assert!(run.starts <= 7, "{every:?}: {}", run.starts);
    }
}

/// However often they save, the last one is what runs once they stop, and it is started for it once.
#[test]
fn a_person_who_saves_often_gets_the_last_one() {
    for gap in [1, 3, 5, 9, 12, 20, 31, 45, 61, 120, 300, 599, 601, 3000].map(|n| SEC * n) {
        for saves in 1..=12 {
            let mut run = Run::new(SEC);
            let mut applied = false;
            for _ in 0..saves {
                run.pass(gap, SEC);
                applied = run.change(SEC);
            }
            let before = run.starts;
            let later = run.pass(SEC * 600, SEC);
            assert!(applied != later, "{gap:?} {saves}: once, now or later");
            assert_eq!(run.starts, before + usize::from(later));
            assert!(!run.pass(SEC * 3600, SEC), "{gap:?} {saves}: and not again");
            assert!(run.change(SEC), "{gap:?} {saves}: it was left alone");
        }
    }
}

/// One that is put back to what the program has, or a start, ends the wait.
#[test]
fn a_wait_that_is_no_longer_the_latest_does_nothing() {
    let mut run = Run::new(SEC);
    while run.change(SEC) {}
    let (_, turn) = run.wait.unwrap();
    run.given.leave();
    assert!(!run.given.wait_is_over(turn));
    assert!(!run.change(SEC));
    let (_, turn) = run.wait.unwrap();
    run.start(SEC);
    assert!(!run.given.wait_is_over(turn));
    run.given.forgive();
    assert!(run.change(SEC), "a person started it again");
}

/// What is saved while nothing runs is a person's, and what was written before the end may be the program's.
#[test]
fn whose_save_it_is_when_nothing_runs() {
    let mut given = Given::default();
    let end = SystemTime::now();
    assert!(!given.is_a_persons(Some(end)), "it did not end");
    given.ends(end);
    assert!(given.is_a_persons(Some(end + SEC)));
    assert!(!given.is_a_persons(Some(end - SEC)));
    assert!(!given.is_a_persons(None));
    given.starts();
    assert!(!given.is_a_persons(Some(end + SEC)));
}

/// Nothing that is printed of it has a value, or what may be one.
#[test]
fn no_secret_is_in_what_is_said() {
    let mut given = Given::default();
    let text = "KEY=hunter1\npostgres://admin:hunter2@db/app?sslmode=require\nhUnter3Zz==\nhunter_4=\nHUNTER5==\";\n";
    let then = doze_os::dotenv::parse(text);
    given.given(then.clone());
    let empty = BTreeMap::new();
    let gone = doze_os::dotenv::said(given.differing(&empty), "");
    let new = Given::default();
    let new = doze_os::dotenv::said(new.differing(&then), text);
    let said = format!("{given:?} {gone} {new}");
    assert!(!said.to_lowercase().contains("hunter"), "{said}");
    assert!(said.contains("KEY, lines 2, 3, 4 and 5, which"), "{said}");
}
