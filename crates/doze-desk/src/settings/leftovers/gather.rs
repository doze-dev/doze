//! The look at the machine: only reads. `ps` for this person's processes, the home's state folders and their sizes,
//! and doze-names' word on which routes are left behind ([`doze_names::leftovers`], the one owner of what doze still
//! needs; doze's certificate authority is never one).

use std::path::{Path, PathBuf};
use std::process::Command;

use doze_names::routes::Routes;

use super::{Machine, Proc, StateDir};
use crate::view::StackView;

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
    let mut m = gather_with(stacks, &ps, &routes);
    m.admin = admin;
    m.user_home = user_home;
    m
}

/// Looks, given what `ps` printed and the routes record (whose home is looked at).
pub fn gather_with(stacks: &[StackView], ps: &str, routes: &Routes) -> Machine {
    let home = routes.home();
    let known = stacks
        .iter()
        .filter(|s| !s.dir.is_empty())
        .map(|s| canon(&Path::new(&s.dir).join("doze.hcl")))
        .collect();
    let procs = parse_ps(ps)
        .into_iter()
        .map(|mut p| {
            if !p.daemon.is_empty() {
                p.config_there = Path::new(&p.daemon).is_file();
                p.daemon = canon(Path::new(&p.daemon));
            }
            p.exe = canon(Path::new(&p.exe));
            p
        })
        .collect();
    Machine {
        home: PathBuf::from(canon(home)),
        known,
        procs,
        dirs: state_dirs(home),
        routes: doze_names::leftovers::of(routes).routes,
        admin: false,
        user_home: None,
    }
}

/// The folders under `<home>/projects`, with their sizes when nothing claims them.
fn state_dirs(home: &Path) -> Vec<StateDir> {
    let Ok(rd) = std::fs::read_dir(home.join("projects")) else {
        return Vec::new();
    };
    let mut out: Vec<StateDir> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .map(|dir| {
            let listed = dir.join("project.json").is_file();
            let running = doze_projects::daemon_pid(&doze_projects::StackKey::new(&dir))
                .is_some_and(|p| p.alive);
            let size = if listed || running {
                String::new()
            } else {
                super::size_words(du(&dir))
            };
            StateDir {
                dir,
                listed,
                running,
                size,
            }
        })
        .collect();
    out.sort_by(|a, b| a.dir.cmp(&b.dir));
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

/// The processes `ps -o pid=,ppid=,lstart=,command=` printed (Go `processes`): `pid ppid Day Mon DD HH:MM:SS YYYY
/// command…`. A line that does not read so is skipped.
// fuzz:parser fuzz_ps
pub fn parse_ps(text: &str) -> Vec<Proc> {
    text.lines().filter_map(ps_line).collect()
}

fn ps_line(line: &str) -> Option<Proc> {
    let f: Vec<&str> = line.split_whitespace().collect();
    let (pid, ppid) = (f.first()?.parse().ok()?, f.get(1)?.parse().ok()?);
    let clock = f.get(5)?;
    let mut p = Proc {
        pid,
        ppid,
        since: format!(
            "{} {} {}",
            f.get(3)?,
            f.get(4)?,
            clock.get(..5).unwrap_or(clock)
        ),
        exe: (*f.get(7)?).to_owned(),
        ..Proc::default()
    };
    let args = f.get(8..).unwrap_or_default();
    if let Some(i) = args.iter().position(|a| *a == "__daemon") {
        let rest = args.get(i + 1..).unwrap_or_default();
        for w in rest.windows(2) {
            if let [flag, value] = w
                && *flag == "--config"
            {
                p.daemon = (*value).to_owned();
            }
        }
    }
    Some(p)
}
