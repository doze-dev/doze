//! The look at the machine: only reads. This home's state folders, each with what its daemon's lock says
//! ([`doze_daemon::state_folder`]), and doze-names' word on which routes are left behind ([`doze_names::leftovers`], the one
//! owner of what doze still needs; doze's certificate authority is never one).
//!
//! It starts from the folders and never from the system's processes: a process that has no folder here is not this home's,
//! as far as anybody can prove, so there is nothing to say of it.
#![allow(clippy::disallowed_methods, reason = "the app runs it with `aside`")]

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use doze_daemon::state_folder::{self, Runs};
use doze_names::routes::{Routes, gone};

use super::{Machine, StateDir};

/// Looks at this machine.
pub fn gather(home: &Path, admin: bool) -> Machine {
    // A home that is told as `.doze` means another folder once somebody changes theirs.
    let home = std::path::absolute(home).unwrap_or_else(|_| home.to_path_buf());
    let mut m = gather_with(&Routes::open(&home));
    m.admin = admin;
    m.user_home = std::env::var("HOME").ok().filter(|h| !h.is_empty());
    m
}

/// Looks, given the routes record (whose home is looked at).
pub fn gather_with(routes: &Routes) -> Machine {
    let home = routes.home();
    Machine {
        home: home.to_path_buf(),
        dirs: state_dirs(home),
        routes: doze_names::leftovers::of(routes).routes,
        admin: false,
        user_home: None,
    }
}

/// The folders under `<home>/projects`, by name. A link there is no state folder: doze makes none.
fn state_dirs(home: &Path) -> Vec<StateDir> {
    let Ok(rd) = std::fs::read_dir(home.join("projects")) else {
        return Vec::new();
    };
    let folders = rd.filter_map(Result::ok);
    let mut out: Vec<StateDir> = folders
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| state_dir(home, e.path()))
        .collect();
    out.sort_by(|a, b| a.dir.cmp(&b.dir));
    out
}

fn state_dir(home: &Path, dir: PathBuf) -> StateDir {
    // A record that cannot be looked at is taken to be there.
    let record = doze_projects::StackKey::new(&dir).record();
    let listed = record.try_exists().unwrap_or(true);
    let shares = state_folder::may_be_shared(home, &dir);
    if listed || shares {
        return StateDir {
            dir,
            listed,
            shares,
            ..StateDir::default()
        };
    }
    let project = state_folder::serves(&dir);
    let gone = project.as_deref().is_some_and(gone);
    let runs = state_folder::runs(&dir);
    let recorded = state_folder::recorded(&dir);
    let mut of = StateDir {
        project,
        gone,
        name: doze_projects::StackKey::new(&dir).project_name(),
        used: used(&dir),
        remnant: doze_projects::deleted::is_remnant(&dir),
        recorded,
        ..StateDir::default()
    };
    if let Runs::Daemon { pid, .. } = &runs {
        of.up = up(*pid);
        let run = doze_daemon::ctl::RunDir::of(&dir);
        let blocks = doze_daemon::ctl::blocks(&run).unwrap_or_default();
        of.services = blocks.into_keys().collect();
    }
    if runs == Runs::Nothing && of.recorded.is_empty() {
        of.size = match du(&dir) {
            0 => String::new(),
            bytes => super::size_words(bytes),
        };
    }
    StateDir { dir, runs, ..of }
}

/// "21d ago", by the newest log or run file; empty when there is none.
fn used(dir: &Path) -> String {
    let files = std::fs::read_dir(dir.join("run")).into_iter().flatten();
    let written = |e: std::io::Result<std::fs::DirEntry>| e.ok()?.metadata().ok()?.modified().ok();
    let age = files.filter_map(written).max();
    let age = age.and_then(|at| SystemTime::now().duration_since(at).ok());
    age.map_or_else(String::new, |a| format!("{} ago", doze_display::ago(a)))
}

/// "up 3h"; empty when the system does not say.
fn up(pid: u32) -> String {
    let started = doze_os::process::started_at(pid);
    let age = started.and_then(|at| SystemTime::now().duration_since(at).ok());
    age.map_or_else(String::new, |a| format!("up {}", doze_display::ago(a)))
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
