//! The look at the machine: only reads. `ps` for this person's daemons, the home's state folders and their sizes,
//! and doze-names' word on which routes are left behind ([`doze_names::leftovers`], the one owner of what doze still
//! needs; doze's certificate authority is never one).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use doze_names::routes::Routes;

use super::{Machine, Proc, StateDir};
use crate::view::StackView;
use doze_projects::shared;

/// A daemon this young may not have its stack on the record yet.
const FRESH: Duration = Duration::from_secs(30);

/// What the system says of one process.
pub trait Asks {
    /// [`doze_os::identity::mark`].
    fn mark(&self, pid: u32) -> Option<String>;
    /// The value of a variable in its environment; `None` also where that cannot be read.
    fn var(&self, pid: u32, name: &str) -> Option<String>;
    /// How long ago it started.
    fn age(&self, pid: u32) -> Option<Duration>;
}

struct System;

impl Asks for System {
    fn mark(&self, pid: u32) -> Option<String> {
        doze_os::identity::mark(pid)
    }
    fn var(&self, pid: u32, name: &str) -> Option<String> {
        doze_os::identity::var(pid, name)
    }
    fn age(&self, pid: u32) -> Option<Duration> {
        let at = doze_os::process::started_at(pid)?;
        Some(SystemTime::now().duration_since(at).unwrap_or_default())
    }
}

/// Looks at this machine.
pub fn gather(home: &Path, stacks: &[StackView], admin: bool) -> Machine {
    let uid = doze_os::process::uid().to_string();
    let ps = Command::new("ps")
        .args(["-U", &uid, "-o", "pid=,ppid=,lstart=,command="])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .unwrap_or_default();
    let user_home = std::env::var("HOME").ok().filter(|h| !h.is_empty());
    let routes = Routes::open(home);
    let mut m = gather_with(stacks, (&ps, &System), &routes);
    m.admin = admin;
    m.user_home = user_home;
    m
}

/// Looks, given what `ps` printed, what the system says of a process, and the routes record (whose home is looked at).
pub fn gather_with(
    stacks: &[StackView],
    (ps, asks): (&str, &dyn Asks),
    routes: &Routes,
) -> Machine {
    let home = routes.home();
    // The record as well as the app's list, which may be from before a stack started.
    let recorded = doze_projects::list(home);
    let listed = stacks.iter().filter(|s| !s.dir.is_empty());
    let known = listed
        .map(|s| Path::new(&s.dir).join("doze.hcl"))
        .chain(recorded.iter().map(|p| PathBuf::from(&p.config)))
        .map(|config| canon(&config))
        .collect();
    let dirs = state_dirs(home);
    let pids: Vec<u32> = dirs.iter().filter_map(|(_, pid)| *pid).collect();
    let procs = parse_ps(ps)
        .into_iter()
        .map(|mut p| {
            let config = PathBuf::from(&p.daemon);
            p.config_there = config.is_file();
            p.shares = shared::is_config(home, &config);
            p.daemon = canon(&config);
            p.mark = asks.mark(p.pid).unwrap_or_default();
            // A pid file outlives its daemon: it speaks only for one whose environment does not show.
            p.ours = match home_of(p.pid, asks) {
                Some(its) => same(&its, home),
                None => pids.contains(&p.pid),
            };
            p.fresh = asks.age(p.pid).is_none_or(|a| a < FRESH);
            p
        })
        .collect();
    Machine {
        home: PathBuf::from(canon(home)),
        known,
        procs,
        dirs: dirs.into_iter().map(|(d, _)| d).collect(),
        routes: doze_names::leftovers::of(routes).routes,
        admin: false,
        user_home: None,
    }
}

/// The doze home that process `pid` was started with, from its environment, as `doze_os::home` reads its own.
fn home_of(pid: u32, asks: &dyn Asks) -> Option<PathBuf> {
    let var = |name: &str| asks.var(pid, name).filter(|v| !v.is_empty());
    var(doze_os::home::HOME_ENV)
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(var("HOME")?).join(".doze")))
}

fn same(a: &Path, b: &Path) -> bool {
    canon(a) == canon(b)
}

/// The folders under `<home>/projects`, with their sizes when nothing claims them, and the daemon that runs in each.
fn state_dirs(home: &Path) -> Vec<(StateDir, Option<u32>)> {
    let Ok(rd) = std::fs::read_dir(home.join("projects")) else {
        return Vec::new();
    };
    let mut out: Vec<(StateDir, Option<u32>)> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .map(|dir| {
            let listed = dir.join("project.json").is_file();
            let daemon = doze_projects::daemon_pid(&doze_projects::StackKey::new(&dir));
            let daemon = daemon.filter(|p| p.alive).map(|p| p.pid);
            let running = daemon.is_some();
            let shares = shared::is_state(home, &dir);
            let size = if listed || running || shares {
                String::new()
            } else {
                match du(&dir) {
                    0 => String::new(),
                    bytes => super::size_words(bytes),
                }
            };
            let of = StateDir {
                dir,
                listed,
                running,
                shares,
                size,
            };
            (of, daemon)
        })
        .collect();
    out.sort_by(|(a, _), (b, _)| a.dir.cmp(&b.dir));
    out
}

/// The bytes of every file under `dir`; links are not followed.
fn du(dir: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    rd.filter_map(Result::ok)
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => du(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

/// A path with its links followed (`/var` is `/private/var` on a Mac), so two spellings of one file compare equal.
pub(super) fn canon(p: &Path) -> String {
    std::fs::canonicalize(p)
        .or_else(|_| std::path::absolute(p))
        .unwrap_or_else(|_| p.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

/// The daemons among the processes `ps -o pid=,ppid=,lstart=,command=` printed (Go `processes`): `pid ppid Day Mon DD
/// HH:MM:SS YYYY command…`. A line that does not read so is skipped.
// fuzz:parser fuzz_ps
pub fn parse_ps(text: &str) -> Vec<Proc> {
    text.lines().filter_map(ps_line).collect()
}

fn ps_line(line: &str) -> Option<Proc> {
    let f: Vec<&str> = line.split_whitespace().collect();
    let pid = f.first()?.parse().ok()?;
    let clock = f.get(5)?;
    if !f.get(8..)?.contains(&"__daemon") {
        return None;
    }
    // The path is the last argument and may have spaces in it.
    let (_, config) = line.split_once(" --config ")?;
    Some(Proc {
        pid,
        since: format!(
            "{} {} {}",
            f.get(3)?,
            f.get(4)?,
            clock.get(..5).unwrap_or(clock)
        ),
        daemon: config.trim().to_owned(),
        ..Proc::default()
    })
}
