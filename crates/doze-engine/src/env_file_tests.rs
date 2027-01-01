#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::*;
use crate::own_files::{Change, Next, Own, What};
use std::time::{Duration, Instant};

const SEC: Duration = Duration::from_secs(1);

const FILE: &str = "app.env";

fn variables(at: Instant, value: usize) -> Change {
    let mut print = [0; 32];
    print[..8].copy_from_slice(&value.to_le_bytes());
    Change {
        at,
        again: false,
        not_before: Some(at),
        place: None,
        gone: false,
        what: What::Variables("KEY".into(), Some(Sum(print))),
    }
}

/// One instance and the time, which only the test moves.
struct Run {
    own: Own,
    now: Instant,
    starts: usize,
    /// When the wait is over, and which it is.
    wait: Option<(Instant, u64)>,
    /// What the file says, and what the one that runs was given of it.
    file: usize,
    runs: usize,
}

impl Run {
    /// Started once, which took `takes`.
    fn new(takes: Duration) -> Run {
        let mut run = Run {
            own: Own::default(),
            now: Instant::now(),
            starts: 0,
            wait: None,
            file: 0,
            runs: 0,
        };
        run.start(takes);
        run
    }

    fn start(&mut self, takes: Duration) {
        self.own.starts(self.now);
        self.now += takes;
        self.own.is_over(self.now, None);
        self.starts += 1;
        self.runs = self.file;
    }

    /// The file has other variables; whether it was started again for them.
    fn change(&mut self, takes: Duration) -> bool {
        self.file += 1;
        self.look(takes)
    }

    fn look(&mut self, takes: Duration) -> bool {
        let changes = [(PathBuf::from(FILE), variables(self.now, self.file))].into();
        match self.own.next(&changes, None) {
            Next::Restart(_) => {
                self.start(takes);
                true
            }
            Next::Held(files) => {
                let wait = files[0].1;
                self.wait = wait.map(|(quiet, turn)| (self.now + quiet, turn));
                false
            }
            Next::Nothing => false,
        }
    }

    /// Time goes by, with nobody writing; whether it was started again meanwhile.
    fn pass(&mut self, time: Duration, takes: Duration) -> bool {
        let end = self.now + time;
        if let Some((at, turn)) = self.wait.filter(|(at, _)| *at <= end) {
            self.wait = None;
            self.now = at;
            if self.own.wait_is_over(Path::new(FILE), turn) {
                return self.look(takes);
            }
        }
        self.now = end;
        false
    }
}

/// However long it takes to start, and wherever in the two minutes after that it writes, once or twice: it is left running in
/// the end. One that writes later is started again each time.
#[test]
fn a_program_that_writes_its_own_file_stays_up_in_the_end() {
    let mut any = any();
    for takes in [0, 12, 40, 300, 900].map(|n| SEC * n) {
        for writes_after in [0, 1, 8, 25, 31, 35, 61, 90, 110].map(|n| SEC * n) {
            for twice in [None, Some(SEC * 2), Some(SEC * 15)] {
                let mut run = Run::new(takes);
                loop {
                    // Never quite the same time.
                    run.pass(writes_after + SEC * any(4) / 2, takes);
                    let mut again = run.change(takes);
                    if let Some(later) = twice.filter(|_| !again) {
                        again = run.pass(later, takes) || run.change(takes);
                    }
                    if !again && !run.pass(SEC * 3600, takes) {
                        break;
                    }
                    assert!(run.starts < 30, "{takes:?} {writes_after:?} {twice:?}");
                }
                assert!(twice.is_some() || run.starts == 7, "{writes_after:?}");
            }
        }
    }
}

/// One that writes again and again, with or without a start, is not started for each for ever either.
#[test]
fn a_program_that_goes_on_writing_stays_up_in_the_end() {
    for every in [2, 35, 90, 110].map(|n| SEC * n) {
        let mut run = Run::new(SEC);
        for _ in 0..200 {
            run.pass(every, SEC);
            run.change(SEC);
        }
        assert!(run.starts <= 7, "{every:?}: {}", run.starts);
    }
}

/// Numbers below the one asked for, the same ones each time (xorshift).
fn any() -> impl FnMut(u32) -> u32 {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    move |below| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        u32::try_from(state >> 33).unwrap() % below
    }
}

/// Hours of a person's edits, from a second to a quarter of an hour apart: whenever they wait two minutes, or look after them,
/// the last value is what runs.
#[test]
fn a_person_who_edits_for_hours_always_runs_the_last_value() {
    let mut any = any();
    let look = |mut gap: Box<dyn FnMut() -> u32>, name: &str| {
        let mut run = Run::new(SEC);
        let end = run.now + SEC * 3600 * 4;
        while run.now < end {
            run.change(SEC);
            let gap = gap();
            let until = run.now + SEC * gap;
            run.pass(SEC * gap, SEC);
            run.now = run.now.max(until);
            let waited = gap >= 120;
            assert!(
                !waited || run.runs == run.file,
                "{name}: {} starts",
                run.starts
            );
        }
    };
    for gap in (1..=125).chain((130..=900).step_by(10)) {
        look(Box::new(move || gap), &format!("every {gap} s"));
    }
    for seed in 0..500 {
        // Mostly short ones, a few long; and only what is too short to begin anew after a start for the last wait.
        let most = [900, 300, 180][seed % 3];
        let gaps: Vec<u32> = (0..4000)
            .map(|_| {
                let of = [8, 40, 130, most][any(4) as usize];
                1 + any(of)
            })
            .collect();
        let mut gaps = gaps.into_iter().cycle();
        look(
            Box::new(move || gaps.next().unwrap()),
            &format!("person {seed}"),
        );
    }
}

/// However often they save, the last one is what runs once they stop, and it is started for it once.
#[test]
fn a_person_who_saves_often_gets_the_last_one() {
    for gap in [1, 3, 5, 9, 12, 20, 31, 45, 61, 120, 300, 599, 900, 3000].map(|n| SEC * n) {
        for saves in 1..=12 {
            let mut run = Run::new(SEC);
            let mut applied = false;
            for _ in 0..saves {
                run.pass(gap, SEC);
                applied = run.change(SEC);
            }
            let before = run.starts;
            let later = run.pass(SEC * 120, SEC);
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
    let file = Path::new(FILE);
    run.own.has_read(file);
    assert!(run.own.behind("api").is_empty());
    assert!(!run.own.wait_is_over(file, turn));
    assert!(!run.change(SEC));
    let (_, turn) = run.wait.unwrap();
    run.start(SEC);
    assert!(!run.own.wait_is_over(file, turn));
    run.own.forgive();
    assert!(run.change(SEC), "a person started it again");
}

/// What is saved while nothing runs is a person's, and what was written before the end may be the program's.
#[test]
fn whose_save_it_is_when_nothing_runs() {
    let followed = |ended: bool, saved: fn(Instant) -> Option<Instant>| {
        let mut run = Run::new(SEC);
        while run.change(SEC) {}
        if ended {
            run.own.ends(run.now);
        }
        let change = Change {
            not_before: saved(run.now),
            ..variables(run.now + SEC * 2, 99)
        };
        let changes = [(PathBuf::from(FILE), change)].into();
        matches!(run.own.next(&changes, None), Next::Restart(_))
    };
    assert!(followed(true, |end| Some(end + SEC * 2)));
    assert!(
        !followed(false, |end| Some(end + SEC * 2)),
        "it did not end"
    );
    assert!(!followed(true, |end| Some(end - SEC)));
    assert!(!followed(true, |_| None));
}

/// Nothing that is printed of it has a value, or what may be one.
#[test]
fn no_secret_is_in_what_is_said() {
    let text = "KEY=hunter1\npostgres://admin:hunter2@db/app?sslmode=require\nhUnter3Zz==\nhunter_4=\nHUNTER5==\";\n";
    let then = doze_os::dotenv::parse(text);
    let given = Given(Some(then.clone()));
    let empty = BTreeMap::new();
    let gone = doze_os::dotenv::said(given.differing(&empty), "");
    let new = Given::default();
    let new = doze_os::dotenv::said(new.differing(&then), text);
    let said = format!("{given:?} {gone} {new}");
    assert!(!said.to_lowercase().contains("hunter"), "{said}");
    assert!(said.contains("KEY, lines 2, 3, 4 and 5 (not"), "{said}");
}
