//! Pidfiles for what the engine started: the records a later daemon reads to stop what a killed one left behind
//! ([`crate::leftovers`] is that sweep, and says when a record may be acted on).
//!
//! Format: `run/backend-<name>.pid` holds the first process's pid as decimal digits, then lines a reader takes by
//! their place or their first word:
//!
//! 1. the pid;
//! 2. when it started, in Unix seconds (what an older doze compared; kept so that one still reads the file);
//! 3. how to ask it to stop and for how long: `int 30000` or `term 8000`, milliseconds;
//! 4. `mark <text>`: what identifies the process for as long as it lives ([`doze_os::identity::mark`]);
//! 5. `tree <token>`: the token in the environment of the process and everything it started
//!    ([`doze_os::identity::TREE_VAR`]).
//!
//! A record without line 3 (an older doze wrote it) is asked with SIGTERM and given [`UNDECLARED_GRACE`]: nothing
//! says how long its process needs, so it gets what the slowest engine asks for. Everything else of that instance
//! is in the folder `run/backend-<name>.pids/`: the plan's other processes as `<n>.pid`, and a short command running
//! now (a step, a hook, an exec probe) as `run-<pid>.pid`, there while it runs. A folder cannot be mistaken for
//! another instance's file (`backend-db.1.pid` once meant both instance `db`'s second process and an instance named
//! `db.1`).

use doze_os::process::Ask;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub use crate::leftovers::{Swept, sweep};

/// The grace of a record that declares none: the longest any engine module declares (a data store writing its
/// data on the way out). A database asked to stop with clients attached must not be killed at the short default.
pub const UNDECLARED_GRACE: Duration = Duration::from_secs(30);

/// One process to record: its pid, how a later sweep should ask it to stop and how long to wait, and the token its
/// tree carries (empty when it has none: such a tree's members are never signalled once their leader is gone).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub pid: u32,
    pub ask: Ask,
    pub grace: Duration,
    pub token: String,
}

impl Record {
    /// `pid`, asked with SIGTERM and given the default grace.
    pub fn plain(pid: u32, token: &str) -> Record {
        Record {
            pid,
            ask: Ask::Terminate,
            grace: crate::exec::STOP_GRACE,
            token: token.to_owned(),
        }
    }
}

/// Where one instance's pids are recorded.
#[derive(Debug, Clone)]
pub struct Pids {
    run_dir: PathBuf,
    name: String,
}

/// A short command's record: removed when this is dropped (the command ended, or whoever ran it gave up and killed it).
#[derive(Debug)]
pub struct Recorded(PathBuf);

impl Drop for Recorded {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn secs(t: SystemTime) -> u64 {
    t.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// When `pid` started, as the sweep will read it (now, where the system cannot say).
fn started_secs(pid: u32) -> u64 {
    doze_os::process::started_at(pid).map_or_else(|| secs(SystemTime::now()), secs)
}

impl Pids {
    /// The records of instance `name` in `run_dir`.
    pub fn new(run_dir: &Path, name: &str) -> Pids {
        Pids {
            run_dir: run_dir.into(),
            name: name.into(),
        }
    }

    fn first(&self) -> PathBuf {
        self.run_dir.join(format!("backend-{}.pid", self.name))
    }

    fn folder(&self) -> PathBuf {
        self.run_dir.join(format!("backend-{}.pids", self.name))
    }

    /// Records the pids of the instance's processes with no token, each with its spawn time; a pid already recorded
    /// keeps its first record.
    pub fn write(&self, pids: &[u32]) {
        let plain: Vec<Record> = pids.iter().map(|p| Record::plain(*p, "")).collect();
        if let Err(why) = self.write_records(&plain) {
            tracing::warn!("{why}");
        }
    }

    /// Records the instance's processes, each with its spawn time and how to ask it to stop; a pid already recorded
    /// keeps its first record.
    ///
    /// # Errors
    /// One could not be recorded, in words for a person: a later daemon would not find it again.
    pub fn write_records(&self, records: &[Record]) -> Result<(), String> {
        for (n, rec) in records.iter().enumerate() {
            let pid = &rec.pid;
            let file = if n == 0 {
                self.first()
            } else {
                self.folder().join(format!("{n}.pid"))
            };
            if read(&file).is_some_and(|r| r.pid == *pid) {
                continue;
            }
            write_one(&file, rec, started_secs(*pid)).map_err(|e| {
                format!(
                    "pid {pid} of \"{}\" could not be recorded in {}: {e}",
                    self.name,
                    file.display()
                )
            })?;
        }
        Ok(())
    }

    /// Records a short command while it runs; `token` is its tree's.
    pub fn short(&self, pid: u32, token: &str) -> Recorded {
        let file = self.folder().join(format!("run-{pid}.pid"));
        if let Err(e) = write_one(&file, &Record::plain(pid, token), started_secs(pid)) {
            tracing::warn!("could not record a step of \"{}\": {e}", self.name);
        }
        Recorded(file)
    }

    /// Forgets the instance's processes (a short command still running keeps its own record).
    pub fn remove(&self) {
        let _ = std::fs::remove_file(self.first());
        if let Ok(entries) = std::fs::read_dir(self.folder()) {
            for e in entries.flatten() {
                let file = e.file_name().to_string_lossy().into_owned();
                let n = file.strip_suffix(".pid").unwrap_or_default();
                if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        // Only if nothing is left in it.
        let _ = std::fs::remove_dir(self.folder());
    }
}

fn write_one(file: &Path, rec: &Record, now: u64) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        doze_os::fs::create_private(dir)?;
    }
    let ask = match rec.ask {
        Ask::Interrupt => "int",
        Ask::Terminate => "term",
    };
    let mut text = format!("{}\n{now}\n{ask} {}\n", rec.pid, rec.grace.as_millis());
    // Without its mark a record proves nothing later and its process would be left running: one more try, and a
    // word in the log when it goes out without.
    match doze_os::identity::mark(rec.pid).or_else(|| doze_os::identity::mark(rec.pid)) {
        Some(mark) => text.push_str(&format!("mark {mark}\n")),
        None if doze_os::process::sweep_needed() && doze_os::process::alive(rec.pid) => {
            tracing::warn!(
                "the system would not say what identifies pid {}: if this daemon is killed, doze will not stop \
                 that process by itself",
                rec.pid
            );
        }
        None => {}
    }
    if !rec.token.is_empty() {
        text.push_str(&format!("tree {}\n", rec.token));
    }
    // Beside and renamed: a record that was cut short names nobody. Not flushed: no process outlives a power cut, and one
    // that reads as nothing afterwards is older than the machine's start ([`crate::leftovers`]).
    let mut beside = file.as_os_str().to_owned();
    beside.push(".tmp");
    let done = std::fs::write(&beside, text).and_then(|()| std::fs::rename(&beside, file));
    if done.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    done
}

/// What a record file holds: the pid, when it was spawned (absent in a record an older doze wrote), how to ask, and
/// what proves the process (absent in a record written before doze kept them).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Read {
    pub(crate) pid: u32,
    pub(crate) spawned: Option<u64>,
    pub(crate) ask: Ask,
    pub(crate) grace: Duration,
    pub(crate) mark: Option<String>,
    pub(crate) token: Option<String>,
    /// How many sweeps have named this record's process to a person as one they could not prove.
    pub(crate) named: usize,
}

pub(crate) fn read(file: &Path) -> Option<Read> {
    let text = std::fs::read_to_string(file).ok()?;
    // Without the end of its line the number may be the start of another.
    text.split_once('\n')?;
    let mut lines = text.lines();
    let pid = lines
        .next()?
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|p| *p > 0)?;
    let spawned = lines.next().and_then(|l| l.trim().parse().ok());
    let mut how = lines.next().unwrap_or_default().split_whitespace();
    let ask = match how.next() {
        Some("int") => Ask::Interrupt,
        _ => Ask::Terminate,
    };
    let grace = how
        .next()
        .and_then(|ms| ms.parse().ok())
        .map_or(UNDECLARED_GRACE, Duration::from_millis)
        .min(crate::exec::MAX_STOP_GRACE);
    let said = |word: &str| {
        text.lines()
            .skip(3)
            .find_map(|l| l.strip_prefix(word))
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
    };
    Some(Read {
        pid,
        spawned,
        ask,
        grace,
        mark: said("mark "),
        token: said("tree "),
        // Anywhere after the pid: the shortest record is the pid alone, and no other line reads as this word.
        named: text.lines().skip(1).filter(|l| l.trim() == NAMED).count(),
    })
}

/// The line a sweep adds to a record each time it names the record's process to a person.
const NAMED: &str = "named";

/// Notes in the record that its process was named once more.
pub(crate) fn note_named(file: &Path) {
    use std::io::Write as _;
    if let Ok(mut record) = std::fs::OpenOptions::new().append(true).open(file) {
        let _ = writeln!(record, "{NAMED}");
    }
}

/// Removes a record, unless a newer start has written another process into it since.
pub(crate) fn forget(file: &Path, pid: u32) {
    if read(file).is_none_or(|r| r.pid == pid) {
        let _ = std::fs::remove_file(file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_are_written_read_and_removed() {
        let d = std::env::temp_dir().join(format!("doze-engine-pid-{}", std::process::id()));
        let db = Pids::new(&d, "db");
        // An instance whose name looks like another's numbered file.
        let dot = Pids::new(&d, "db.1");
        db.write(&[1_999_999_000, 1_999_999_001]);
        dot.write(&[1_999_999_002]);
        let text = std::fs::read_to_string(d.join("backend-db.pid")).unwrap();
        assert!(text.starts_with("1999999000\n"), "{text:?}");
        assert!(text.ends_with("\nterm 8000\n"), "{text:?}");
        let asked = Record {
            pid: 1_999_999_009,
            ask: Ask::Interrupt,
            grace: Duration::from_secs(30),
            token: "ab-12".into(),
        };
        Pids::new(&d, "pg").write_records(&[asked]).unwrap();
        let pg = read(&d.join("backend-pg.pid")).unwrap();
        assert_eq!(
            (pg.ask, pg.grace, pg.token.as_deref(), pg.mark),
            (Ask::Interrupt, Duration::from_secs(30), Some("ab-12"), None)
        );
        Pids::new(&d, "pg").remove();
        assert!(d.join("backend-db.pids/1.pid").exists());
        let step = db.short(1_999_999_003, "");
        assert!(d.join("backend-db.pids/run-1999999003.pid").exists());
        db.remove();
        assert!(!d.join("backend-db.pid").exists() && !d.join("backend-db.pids/1.pid").exists());
        assert!(
            d.join("backend-db.pids/run-1999999003.pid").exists(),
            "a step still running keeps its record"
        );
        drop(step);
        assert!(!d.join("backend-db.pids/run-1999999003.pid").exists());
        assert!(
            d.join("backend-db.1.pid").exists(),
            "another instance's file stays"
        );
        let _left = db.short(1_999_999_004, "");
        // Not alive: nothing signalled, the files and the folder go.
        assert!(sweep(&d, &crate::graph::Holds::default(), &mut |_| {}).is_empty());
        assert!(!d.join("backend-db.1.pid").exists());
        assert!(!d.join("backend-db.pids").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A live process's record carries its mark; a record an older doze wrote (two lines, or the pid alone) reads
    /// with none, and with the grace of the slowest engine since it declares none of its own.
    #[test]
    fn a_record_says_what_proves_its_process_and_an_old_one_gets_the_long_grace() {
        let d = std::env::temp_dir().join(format!("doze-engine-rec-{}", std::process::id()));
        let me = std::process::id();
        Pids::new(&d, "me")
            .write_records(&[Record::plain(me, "tok-1")])
            .unwrap();
        let rec = read(&d.join("backend-me.pid")).unwrap();
        assert_eq!(rec.token.as_deref(), Some("tok-1"));
        if cfg!(any(target_os = "linux", target_os = "macos")) {
            assert_eq!(rec.mark, doze_os::identity::mark(me));
            assert!(rec.mark.is_some());
        }
        std::fs::write(d.join("backend-old.pid"), "4242\n1766000000\n").unwrap();
        let old = read(&d.join("backend-old.pid")).unwrap();
        assert_eq!(
            (old.spawned, old.ask, old.grace, old.mark, old.token),
            (
                Some(1_766_000_000),
                Ask::Terminate,
                UNDECLARED_GRACE,
                None,
                None
            )
        );
        assert_eq!(UNDECLARED_GRACE, Duration::from_secs(30));
        std::fs::write(d.join("backend-older.pid"), "4242\n").unwrap();
        assert_eq!(read(&d.join("backend-older.pid")).unwrap().spawned, None);
        let _ = std::fs::remove_dir_all(&d);
    }
}
