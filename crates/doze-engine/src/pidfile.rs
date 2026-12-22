//! Pidfiles for what the engine started, and the sweep that stops what a previous daemon left behind. On Linux and
//! Windows the system already takes children down with the daemon (PDEATHSIG, the Job object); macOS has neither, so a
//! daemon that was killed leaves its engines, and the next one stops them by their recorded pids before it starts
//! anything. A leftover is asked to stop the way its plan said (SIGINT or SIGTERM) and given its declared grace, as an
//! ordinary stop would; only one still there when the grace ends is killed. A data store that writes its data on the
//! way out (valkey's snapshot) therefore keeps it.
//!
//! Format: `run/backend-<name>.pid` holds the first process's pid as decimal digits (Go's), then a line with when it
//! started (Unix seconds, as the system reports it right after the spawn: the sweep compares like with like, so a wall
//! clock step between spawn and sweep moves both), then a line saying how to ask it to stop and for how long
//! (`int 30000` or `term 8000`, milliseconds; a record without it is asked with SIGTERM and given
//! [`crate::exec::STOP_GRACE`]). Everything else of that instance is in the folder `run/backend-<name>.pids/`: the
//! plan's other processes as `<n>.pid`, and a short command running now (a step, a hook, an exec probe) as
//! `run-<pid>.pid`, there while it runs. A folder cannot be mistaken for another instance's file (`backend-db.1.pid`
//! once meant both instance `db`'s second process and an instance named `db.1`). Go's sweep does not parse a file
//! with the second line, so it kills nothing it cannot identify.
//!
//! The sweep touches a recorded pid only when it is still the recorded process: its start time matches the recorded one
//! (a pid the system gave to someone else since is left alone), or its leader is gone but the process group it led
//! still has members (a group id is never reused while the group exists). A Go daemon's record has no start time; its
//! process is taken as the recorded one when it leads its own group and started within seconds before the file was
//! written (Go wrote it right after the spawn), so a Go daemon's engines are swept at the cut-over too.

use doze_os::process::Ask;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// One process to record: its pid, and how a later sweep should ask it to stop and how long to wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Record {
    pub pid: u32,
    pub ask: Ask,
    pub grace: Duration,
}

impl Record {
    /// `pid`, asked with SIGTERM and given the default grace.
    pub fn plain(pid: u32) -> Record {
        Record {
            pid,
            ask: Ask::Terminate,
            grace: crate::exec::STOP_GRACE,
        }
    }
}

/// A leftover the sweep stopped: its pid, and whether it had to be killed because its grace ran out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Swept {
    pub pid: u32,
    pub killed: bool,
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

    /// Records the pids of the instance's processes, each with its spawn time; a pid already recorded keeps its first
    /// record.
    pub fn write(&self, pids: &[u32]) {
        let plain: Vec<Record> = pids.iter().map(|p| Record::plain(*p)).collect();
        self.write_records(&plain);
    }

    /// Records the instance's processes, each with its spawn time and how to ask it to stop; a pid already recorded
    /// keeps its first record.
    pub fn write_records(&self, records: &[Record]) {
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
            if let Err(e) = write_one(&file, rec, started_secs(*pid)) {
                tracing::warn!("could not record the pid of \"{}\": {e}", self.name);
            }
        }
    }

    /// Records a short command while it runs.
    pub fn short(&self, pid: u32) -> Recorded {
        let file = self.folder().join(format!("run-{pid}.pid"));
        if let Err(e) = write_one(&file, &Record::plain(pid), started_secs(pid)) {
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
        std::fs::create_dir_all(dir)?;
    }
    let ask = match rec.ask {
        Ask::Interrupt => "int",
        Ask::Terminate => "term",
    };
    let text = format!("{}\n{now}\n{ask} {}\n", rec.pid, rec.grace.as_millis());
    std::fs::write(file, text)
}

/// What a record file holds: the pid, when it was spawned (absent in a record an older doze wrote), and how to ask.
#[derive(Debug, Clone, Copy)]
struct Read {
    pid: u32,
    spawned: Option<u64>,
    ask: Ask,
    grace: Duration,
}

fn read(file: &Path) -> Option<Read> {
    let text = std::fs::read_to_string(file).ok()?;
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
        .map_or(crate::exec::STOP_GRACE, Duration::from_millis)
        .min(crate::exec::MAX_STOP_GRACE);
    Some(Read {
        pid,
        spawned,
        ask,
        grace,
    })
}

/// A recorded process that is still running, and the file that records it.
struct Leftover {
    file: PathBuf,
    rec: Read,
}

/// How often the sweep looks whether a leftover has gone.
const LOOK: Duration = Duration::from_millis(50);

/// Stops every recorded process that is still alive and still the recorded one, by its exact pid (and its process
/// group): each is asked the way its record says, all at once, and waited for; one still there when its grace ends is
/// killed. A record goes only once its process has. Returns what it stopped. It blocks for as long as the slowest
/// leftover takes, at most the longest grace.
pub fn sweep(run_dir: &Path) -> Vec<Swept> {
    let (mut pending, folders) = leftovers(run_dir);
    for l in &pending {
        if let Err(err) = doze_os::process::ask_recorded(l.rec.pid, l.rec.ask) {
            tracing::warn!(
                "could not ask the leftover pid {} to stop: {err}",
                l.rec.pid
            );
        }
    }
    let asked = Instant::now();
    let mut swept = Vec::new();
    while !pending.is_empty() {
        pending.retain(|l| match settle(l, asked.elapsed()) {
            Some(done) => {
                swept.push(done);
                forget(&l.file, l.rec.pid);
                false
            }
            None => true,
        });
        if !pending.is_empty() {
            std::thread::sleep(LOOK);
        }
    }
    for f in folders {
        let _ = std::fs::remove_dir(f);
    }
    swept
}

/// Whether leftover `l` is done with, `waited` after it was asked: gone by itself, or killed at the end of its grace.
fn settle(l: &Leftover, waited: Duration) -> Option<Swept> {
    let pid = l.rec.pid;
    if !doze_os::process::tree_alive(pid) {
        tracing::info!("a backend a previous run left (pid {pid}) stopped when asked");
        return Some(Swept { pid, killed: false });
    }
    if waited < l.rec.grace {
        return None;
    }
    match doze_os::process::kill_recorded(pid) {
        Ok(()) => tracing::warn!(
            "a backend a previous run left (pid {pid}) did not stop within {:.1}s of being asked; it was killed",
            l.rec.grace.as_secs_f64()
        ),
        Err(err) => tracing::warn!("could not kill the leftover pid {pid}: {err}"),
    }
    Some(Swept { pid, killed: true })
}

/// Removes a record, unless a newer start has written another process into it since.
fn forget(file: &Path, pid: u32) {
    if read(file).is_none_or(|r| r.pid == pid) {
        let _ = std::fs::remove_file(file);
    }
}

/// The records under `run_dir` whose processes are still theirs, and the per-instance folders to remove once empty.
/// A record that names nothing alive, or a process that only took its pid, is removed here.
fn leftovers(run_dir: &Path) -> (Vec<Leftover>, Vec<PathBuf>) {
    let (mut found, mut folders) = (Vec::new(), Vec::new());
    let Ok(entries) = std::fs::read_dir(run_dir) else {
        return (found, folders);
    };
    for e in entries.flatten() {
        let file = e.file_name().to_string_lossy().into_owned();
        if !file.starts_with("backend-") {
            continue;
        }
        if file.ends_with(".pids") && e.path().is_dir() {
            if let Ok(inner) = std::fs::read_dir(e.path()) {
                found.extend(inner.flatten().filter_map(|i| leftover(&i.path())));
            }
            folders.push(e.path());
        } else if file.ends_with(".pid") {
            found.extend(leftover(&e.path()));
        }
    }
    (found, folders)
}

fn leftover(file: &Path) -> Option<Leftover> {
    if file.is_dir() || file.extension().is_none_or(|x| x != "pid") {
        return None;
    }
    let written = std::fs::metadata(file)
        .and_then(|m| m.modified())
        .map_or(0, secs);
    let rec = read(file).filter(|r| doze_os::process::sweep_needed() && still_ours(r, written));
    if rec.is_none() {
        let _ = std::fs::remove_file(file);
    }
    rec.map(|rec| Leftover {
        file: file.into(),
        rec,
    })
}

/// How far a process's start may be from its recorded spawn (seconds: `ps` and `/proc` round).
const SAME_START: u64 = 5;

/// How long after its spawn Go may have written a record: the longest readiness budget, with its hooks.
const GO_RECORD_AFTER: u64 = 15 * 60;

/// Whether a recorded pid still names what was recorded, `written` being when its file was (Unix seconds). See the
/// module docs.
fn still_ours(rec: &Read, written: u64) -> bool {
    let (pid, spawned) = (rec.pid, rec.spawned);
    if !doze_os::process::tree_alive(pid) {
        return false;
    }
    if !doze_os::process::alive(pid) {
        return true; // the leader is gone and its group lives: the group id cannot have been reused
    }
    let started = doze_os::process::started_at(pid)
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs());
    match (started, spawned) {
        (Some(a), Some(b)) => a.abs_diff(b) <= SAME_START,
        // Go's record: written once the start was ready (up to its readiness budget and hooks after the spawn), by a
        // daemon whose trees led their own groups.
        (Some(a), None) => {
            a <= written + 1
                && written - a.min(written) <= GO_RECORD_AFTER
                && doze_os::process::leads_own_group(pid)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_remove_and_sweep_dead_pids() {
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
        };
        Pids::new(&d, "pg").write_records(&[asked]);
        let pg = read(&d.join("backend-pg.pid")).unwrap();
        assert_eq!(
            (pg.ask, pg.grace),
            (Ask::Interrupt, Duration::from_secs(30))
        );
        Pids::new(&d, "pg").remove();
        assert!(d.join("backend-db.pids/1.pid").exists());
        let step = db.short(1_999_999_003);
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
        let _left = db.short(1_999_999_004);
        // Not alive: nothing killed, the files and the folder go.
        assert!(sweep(&d).is_empty());
        assert!(!d.join("backend-db.1.pid").exists());
        assert!(!d.join("backend-db.pids").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_live_pid_is_killed_only_while_it_is_the_recorded_process() {
        // This test process: alive, started well before "now" was recorded as its spawn.
        let me = std::process::id();
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        if doze_os::process::sweep_needed() && doze_os::process::started_at(me).is_some() {
            let started = doze_os::process::started_at(me)
                .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok());
            let started = started.map_or(0, |d| d.as_secs());
            let rec = |spawned| Read {
                pid: me,
                spawned,
                ask: Ask::Terminate,
                grace: Duration::ZERO,
            };
            assert!(still_ours(&rec(Some(started)), now), "its own start time");
            assert!(
                !still_ours(&rec(Some(now + 3600)), now),
                "a pid reused by another process"
            );
            assert!(
                !still_ours(&rec(None), now + 3600),
                "a Go record written long after this process started names another process"
            );
        }
    }
}
