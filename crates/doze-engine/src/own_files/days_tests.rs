//! Days of work in a moment: people, formatters, agents and `git` save files while apps start, write their logs and are
//! restarted, with the clock of the test and the same numbers each time. What each save waited for, and how often an app that
//! writes what it is watched for was started.
#![allow(
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::panic
)]
use super::super::*;
use std::fmt::Write as _;

/// Seconds since the day began.
type At = f64;

/// Numbers from 0 to 1 (xorshift).
struct Any(u64);

impl Any {
    fn one(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn from(&mut self, least: f64, most: f64) -> f64 {
        least + (most - least) * self.one()
    }
}

/// What an app does with files, which it opens, writes and closes again each time.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Writes {
    /// So long after its program is started, and every so often from then on.
    Every(f64, f64),
    /// Once, so long after its program is started.
    Once(f64),
    /// As it starts, and then so far apart, at least and at most, for so long.
    For(f64, f64, f64),
}

/// The name of the file that an app writes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Named {
    Same,
    /// Another one after each start.
    Anew,
    /// The same, and the one of the start before is removed first.
    InPlace,
    /// Another ending with a number.
    Ending,
    /// Another ending that no rule knows.
    Word,
}

const NAMES: [Named; 5] = [
    Named::Same,
    Named::Anew,
    Named::InPlace,
    Named::Ending,
    Named::Word,
];

#[derive(Debug, Clone, Copy)]
struct App {
    /// The least and the most that a start takes.
    starts: (f64, f64),
    writes: Writes,
    /// It is watched for the file that it writes.
    watched: bool,
    named: Named,
    /// The system says how much it wrote.
    told: bool,
}

/// A file saved at a time.
type Save = (At, &'static str);

const LOG: &str = "app.log";

/// What came of a day.
struct Day {
    /// How long each save waited for the start of a program that has it, from the end of the start that was under way.
    waited: Vec<f64>,
    starts: usize,
    /// How many of them were in the first two minutes, and how many in the last one.
    first: usize,
    last: usize,
}

/// A file that settles, as `watch.rs` has it: what the first look after a start finds is its first write.
struct Moving {
    first: Option<At>,
    look: At,
    last: At,
}

/// The files between two looks, as `saved.rs` has them.
#[derive(Default)]
struct Moved {
    /// It was not there before.
    came: bool,
    first: Option<At>,
    times: usize,
}

#[allow(clippy::too_many_lines)] // WHY: one loop over the day, in the order in which things happen
fn day(app: &App, saves: &[Save], end: At, any: &mut Any) -> Day {
    let zero = Instant::now();
    let at = |t: At| zero + Duration::from_secs_f64(t);
    let mut own = Own::default();
    let mut written = 5;
    let told = |n: u64| app.told.then_some(n);
    let first_write = |begun: At, any: &mut Any| match app.writes {
        Writes::Every(first, _) | Writes::Once(first) => begun + first * any.from(1.0, 1.02),
        Writes::For(..) => begun + 0.05 * any.from(1.0, 1.2),
    };
    let (mut begun, mut over) = (0.0, app.starts.0);
    own.starts(at(begun));
    own.is_over(at(over), told(written));
    let mut begins = vec![(begun, over)];
    let mut writes = first_write(begun, any);
    let named = |start: usize| match app.named {
        Named::Same => LOG,
        Named::Anew | Named::InPlace => name("out", start),
        Named::Ending => Box::leak(format!("out-core.{start}").into_boxed_str()),
        Named::Word => {
            let word: String = start
                .to_string()
                .bytes()
                .map(|b| (b + 49) as char)
                .collect();
            Box::leak(format!("out-core.{word}").into_boxed_str())
        }
    };
    // The files that are to be removed.
    let mut old: Vec<&'static str> = Vec::new();
    let mut gone = BTreeSet::new();
    let (mut own_file, mut wrote_own) = (named(0), false);
    let mut there = BTreeSet::from(FILES);
    let mut saves_left = saves.iter().peekable();
    // On the disk: when each file was written last, and what is in it.
    let mut disk: BTreeMap<&'static str, (At, u64)> = BTreeMap::new();
    let mut settling: Option<(At, BTreeMap<&'static str, Moving>)> = None;
    let mut again: BTreeMap<&'static str, Moved> = BTreeMap::new();
    let mut waits: Vec<(At, &'static str, u64)> = Vec::new();
    let (mut now, mut n, mut last) = (0.0, 0, 0f64);
    while now < end {
        let save = saves_left.peek().map_or(f64::INFINITY, |s| s.0);
        // The system tells of it 40 ms later; nothing for 120 ms, or five seconds of it.
        let settled = settling.as_ref();
        let settled = settled.map_or(f64::INFINITY, |(since, _)| (last + 0.16).min(since + 5.0));
        let wait = waits.iter().map(|w| w.0).fold(f64::INFINITY, f64::min);
        let act = if again.is_empty() {
            f64::INFINITY
        } else {
            over
        };
        now = [save, writes, settled, wait, act]
            .into_iter()
            .fold(end, f64::min)
            .max(now);
        let mut touch = |file: &'static str, now: At| {
            n += 1;
            disk.insert(file, (now, n));
            let files = &mut settling.get_or_insert_with(|| (now, BTreeMap::new())).1;
            let look = now + 0.04 * (n % 7) as f64;
            let new = || Moving {
                first: None,
                look,
                last: now,
            };
            let m = files.entry(file).or_insert_with(new);
            if m.first.is_none() {
                m.look = look;
            }
            if now <= m.look {
                m.first = Some(now);
            }
            m.last = now;
            last = now;
        };
        if now == save {
            touch(saves_left.next().unwrap().1, now);
            continue;
        }
        if now == writes {
            written += 10;
            if app.watched {
                for file in old.drain(..) {
                    touch(file, now);
                    gone.insert(file);
                }
                touch(own_file, now);
                wrote_own = true;
            }
            writes = match app.writes {
                Writes::Every(_, gap) => now + gap * any.from(0.998, 1.002),
                Writes::Once(_) => f64::INFINITY,
                Writes::For(least, most, long) if now < begun + long => now + any.from(least, most),
                Writes::For(..) => f64::INFINITY,
            };
            continue;
        }
        let mut reports = Vec::new();
        if now == settled {
            let (_, files) = settling.take().unwrap();
            let still = |m: &Moving| m.last + 0.16 > now + 1e-9;
            let (go_on, quiet): (BTreeMap<_, _>, BTreeMap<_, _>) =
                files.into_iter().partition(|(_, m)| still(m));
            reports.extend(quiet.into_iter().map(|(file, m)| (file, m.first)));
            settling = Some((now, go_on)).filter(|(_, files)| !files.is_empty());
        }
        waits.retain(|(due, file, turn)| {
            if *due <= now && own.wait_is_over(Path::new(file), *turn) {
                reports.push((*file, Some(now)));
            }
            *due > now
        });
        for (file, seen) in reports {
            let m = again.entry(file).or_default();
            m.came |= is_added(file) && there.insert(file);
            m.times += 1;
            m.first = m.first.or(seen.filter(|at| *at >= begun));
        }
        if now < over || again.is_empty() {
            continue;
        }
        let mut changes = Changes::new();
        for (file, moved) in std::mem::take(&mut again) {
            let (wrote_at, content) = disk[file];
            if wrote_at < begun {
                own.has_read(Path::new(file));
                continue;
            }
            let mut print = [0; 32];
            print[..8].copy_from_slice(&content.to_le_bytes());
            let change = Change {
                at: at(wrote_at.min(moved.first.unwrap_or(now))),
                again: moved.times > 1,
                not_before: Some(at(wrote_at)),
                place: (moved.came || gone.contains(file)).then(PathBuf::new),
                gone: gone.contains(file),
                what: What::Text((!gone.contains(file)).then_some(Sum(print))),
            };
            changes.insert(file.into(), change);
        }
        match own.next(&changes, told(written)) {
            Next::Nothing => {}
            Next::Held(files) => {
                for (file, wait) in files {
                    if let Some((wait, turn)) = wait {
                        let file = disk.keys().find(|f| Path::new(f) == file).unwrap();
                        waits.push((now + wait.as_secs_f64(), file, turn));
                    }
                }
            }
            Next::Restart(_) => {
                own.starts(at(now + 0.03));
                begun = now + 0.05 + 0.02 * any.one();
                own.starts(at(begun));
                over = begun + any.from(app.starts.0, app.starts.1);
                begins.push((begun, over));
                let settling = settling.iter_mut().flat_map(|s| s.1.values_mut());
                settling.for_each(|m| m.first = None);
                writes = first_write(begun, any);
                if wrote_own && app.named == Named::InPlace {
                    old.push(own_file);
                }
                (own_file, wrote_own) = (named(begins.len()), false);
                // What the program writes in its start is counted at its end.
                written = 5;
                own.is_over(at(over), told(written));
            }
        }
    }
    // What is written on and on is no save before the last of it.
    let is_one = |(i, (saved, file)): &(usize, &Save)| {
        let mut next = saves[i + 1..].iter().filter(|s| s.1 == *file);
        next.next().is_none_or(|next| next.0 > saved + 0.16)
    };
    let waited = |(_, (saved, _)): (usize, &Save)| {
        let read = begins.iter().position(|(begun, _)| begun > saved);
        read.map_or(f64::INFINITY, |i| begins[i].0 - begins[i - 1].1.max(*saved))
    };
    Day {
        waited: saves
            .iter()
            .enumerate()
            .filter(is_one)
            .map(waited)
            .collect(),
        starts: begins.len(),
        first: begins.iter().filter(|b| b.0 < 120.0).count(),
        last: begins.iter().filter(|b| b.0 > end - 60.0).count(),
    }
}

/// The `n`th of files that are not there from the beginning.
fn name(of: &str, n: usize) -> &'static str {
    Box::leak(format!("{of}-{n}.json").into_boxed_str())
}

fn is_added(file: &str) -> bool {
    file.starts_with("out-") || file.starts_with("new-")
}

const FILES: [&str; 4] = ["a.ts", "b.ts", "src/c.ts", "src/page.tsx"];

/// Who saves, and when. Each begins while nothing happens.
fn works(who: &str, any: &mut Any) -> Vec<Save> {
    let mut now = 20.0 + any.one();
    let mut saves = Vec::new();
    let mut one = |after: f64, file: &'static str| {
        now += after;
        saves.push((now, file));
    };
    match who {
        "one save" => one(0.0, "a.ts"),
        "a person" => (0..30).for_each(|_| one(3.0 * 30f64.powf(any.one()), "a.ts")),
        "a formatter after each save" => (0..20).for_each(|_| {
            one(any.from(5.0, 30.0), "a.ts");
            one(0.3, "a.ts");
        }),
        "a slow formatter" => (0..20).for_each(|_| {
            one(any.from(4.0, 12.0), "a.ts");
            one(1.2, "a.ts");
        }),
        "an agent in one file" => (0..40).for_each(|_| one(any.from(3.0, 9.0), "a.ts")),
        "an agent in some files" => (0..40).for_each(|_| {
            let file = FILES[(any.one() * 4.0) as usize];
            one(any.from(2.0, 20.0), file);
        }),
        "an even script" => {
            let gap = any.from(1.0, 15.0);
            (0..40).for_each(|_| one(gap, "a.ts"));
        }
        "an even script for two files" => {
            let gap = any.from(1.5, 15.0);
            (0..40).for_each(|i| one(gap, FILES[i % 2]));
        }
        "files with numbers" => (0..30).for_each(|i| {
            one(any.from(2.0, 6.0), ["oauth2.ts", "base64.ts"][i % 2]);
        }),
        "new files, one after the other" => {
            (0..40).for_each(|i| one(any.from(2.0, 20.0), name("new", i)));
        }
        "new files from an even script" => {
            let gap = any.from(1.5, 15.0);
            (0..40).for_each(|i| one(gap, name("new", i)));
        }
        "an autosave" => (0..42).for_each(|_| one(1.0, "a.ts")),
        "an autosave of new files" => (0..42).for_each(|i| one(1.0, name("new", i))),
        "git checkout" => (0..16).for_each(|_| {
            one(any.from(1.0, 9.0), "src/f1.ts");
            FILES.iter().for_each(|f| one(0.004, f));
        }),
        "git rebase" => (0..5).for_each(|_| {
            one(any.from(5.0, 9.0), "a.ts");
            (0..12).for_each(|_| one(any.from(0.05, 0.4), "b.ts"));
            one(0.05, "a.ts");
        }),
        "a generator" => (0..4).for_each(|_| {
            one(any.from(5.0, 20.0), "gen1.ts");
            (0..60).for_each(|_| one(0.13, "gen2.ts"));
            one(0.05, "a.ts");
        }),
        _ => panic!("{who}"),
    }
    saves
}

const WHO: [&str; 16] = [
    "an autosave",
    "an autosave of new files",
    "new files, one after the other",
    "new files from an even script",
    "one save",
    "a person",
    "a formatter after each save",
    "a slow formatter",
    "an agent in one file",
    "an agent in some files",
    "an even script",
    "an even script for two files",
    "files with numbers",
    "git checkout",
    "git rebase",
    "a generator",
];

/// Whatever the app writes and however long it starts, the last save is what runs, and none waits for long.
#[test]
fn nobodys_save_waits_for_long() {
    let mut any = Any(0x9E37_79B9_7F4A_7C15);
    let starts = [(0.1, 0.12), (1.0, 1.05), (2.0, 2.1), (5.0, 5.3), (0.4, 3.0)];
    let writes = [
        Writes::Every(0.2, 1.0),
        Writes::Every(5.0, 5.0),
        Writes::Once(0.05),
    ];
    let mut table = String::new();
    let mut bad = false;
    for who in WHO {
        for starts in starts {
            let (mut days, mut slow, mut worst) = (0, 0, 0f64);
            for writes in writes {
                for (watched, told, named) in [
                    (false, true, Named::Same),
                    (false, false, Named::Same),
                    (true, true, Named::Same),
                    (true, true, Named::Anew),
                    (true, true, Named::InPlace),
                    (true, true, Named::Ending),
                ] {
                    for _ in 0..DAYS {
                        let app = App {
                            starts,
                            writes,
                            watched,
                            named,
                            told,
                        };
                        let saves = works(who, &mut any);
                        let end = saves.last().unwrap().0 + 130.0;
                        let day = day(&app, &saves, end, &mut any);
                        let most = day.waited.iter().copied().fold(0.0, f64::max);
                        days += 1;
                        slow += usize::from(most > LONG + 5.0);
                        worst = worst.max(most);
                    }
                }
            }
            // What saves evenly for long can hit the same moment of every start, and new files are counted with the app's.
            let often = ["even", "autosave", "new"].iter().any(|w| who.contains(w));
            let of_hundred = if often { 4 } else { 1 };
            bad |= slow * 100 > days * of_hundred || worst > MOST;
            let _ = writeln!(
                table,
                "{who}, {starts:?}: {slow} of {days} days, worst {worst:.1} s"
            );
        }
    }
    assert!(!bad, "{table}");
}

/// Five seconds, and as long as the files take to settle.
const LONG: f64 = 5.2;

/// The most that a script's last save may wait. It is never left out for good.
const MOST: f64 = 65.0;

/// How many days of each kind: with 400, 5 of 336,000 have a save that waits longer than [`LONG`], each of a script that saves
/// one file every second or so, and 55 seconds at most.
const DAYS: usize = 20;

/// An app that is watched for what it writes and closes at moments of its own stays up in the end, and a save of the code
/// is followed at once all the same.
#[test]
fn what_an_app_writes_at_its_moments_does_not_restart_it_for_ever() {
    let mut any = Any(0xD1B5_4A32_D192_ED03);
    let mut table = String::new();
    let mut bad = false;
    for writes in [
        Writes::Every(0.05, 0.15),
        Writes::Every(0.05, 0.3),
        Writes::Every(0.05, 0.45),
        Writes::Every(1.0, 1.0),
        Writes::Every(3.0, 3.0),
        Writes::Every(5.0, 5.0),
        Writes::Once(0.05),
        Writes::Once(4.0),
        Writes::For(0.1, 0.2, f64::INFINITY),
        Writes::For(0.2, 0.4, f64::INFINITY),
        Writes::For(0.1, 1.6, f64::INFINITY),
        Writes::For(0.1, 1.6, 12.0),
        Writes::For(0.99, 1.01, 1.5),
        Writes::For(0.99, 1.01, 5.0),
        Writes::For(0.99, 1.01, 20.0),
    ] {
        for starts in [(0.1, 0.12), (1.0, 1.05), (5.0, 5.3)] {
            // What no rule knows is for the next test.
            for (told, named) in [true, false]
                .into_iter()
                .flat_map(|t| NAMES[..4].iter().map(move |n| (t, *n)))
            {
                let app = App {
                    starts,
                    writes,
                    watched: true,
                    named,
                    told,
                };
                let (mut most, mut waited) = (0, 0f64);
                for _ in 0..DAYS {
                    most += day(&app, &[], 235.0 + 6.0 * starts.1, &mut any).starts;
                    let day = day(&app, &[(200.0, "a.ts")], 260.0, &mut any);
                    waited = waited.max(day.waited[0]);
                }
                let most = most as f64 / DAYS as f64;
                // Beside a log that never settles.
                let limit = if matches!(writes, Writes::Every(_, 0.15) | Writes::For(_, 0.2, _)) {
                    LONG
                } else {
                    0.6
                };
                bad |= most > 8.5 || waited > limit;
                let _ = writeln!(
                    table,
                    "{writes:?}, {starts:?}, {named:?}: {most:.1} starts, a save waits {waited:.1} s"
                );
            }
        }
    }
    assert!(!bad, "{table}");
}

/// Whatever an app does at its starts, known to a rule or not, it is not restarted for ever without a pause.
#[test]
fn no_app_is_restarted_without_a_pause() {
    let mut any = Any(0xA076_1D64_78BD_642F);
    let mut table = String::new();
    let mut bad = false;
    for writes in [
        Writes::Once(0.05),
        Writes::Once(0.9),
        Writes::Once(1.6),
        Writes::Every(0.05, 1.0),
        Writes::Every(0.3, 3.0),
        Writes::Every(1.0, 5.0),
        Writes::For(0.3, 1.9, f64::INFINITY),
    ] {
        for starts in [(0.1, 0.12), (1.0, 1.05), (0.4, 3.0)] {
            for named in NAMES {
                let app = App {
                    starts,
                    writes,
                    watched: true,
                    named,
                    told: true,
                };
                let day = day(&app, &[], 600.0, &mut any);
                bad |= day.first >= 30 || day.last >= 2;
                let _ = writeln!(
                    table,
                    "{writes:?}, {starts:?}, {named:?}: {} starts in two minutes, {} in the last",
                    day.first, day.last
                );
            }
        }
    }
    assert!(!bad, "{table}");
}
