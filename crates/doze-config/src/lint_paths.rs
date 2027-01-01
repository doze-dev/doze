//! Folders and files a block names that are not there: a command's `dir` and `env_file`, a container's `env_file` and what
//! it mounts. It is a warning and not an error: a `setup` step or an earlier task may make the folder, and a stack is
//! loaded far more often than it is started. Left alone, the first sign is the start's own failure, with no line to look
//! at. Nothing is said of what a task lists in its `outputs`: the file says who makes it; nor of a mounted folder that
//! the block says to make (`create`).

use crate::error::At;
use crate::host::Host;
use crate::model::{Config, Instance, Mount, Spec};
use doze_order::Order;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(crate) fn warnings(cfg: &Config, host: &dyn Host, at: &BTreeMap<String, At>) -> Vec<String> {
    let mut out = Vec::new();
    let made = made_by_tasks(cfg, host);
    for inst in cfg.instances.iter().filter(|i| i.enabled) {
        let place = at
            .get(&inst.name)
            .map_or_else(|| cfg.path.clone(), ToString::to_string);
        let one = |what: &str, path: &str, hint: &str| {
            format!("{place}: {}: {what} {path} {hint}", inst.title())
        };
        for (what, path, hint) in missing(inst, host) {
            if !is_made(&made, &host.abs(Path::new(&path))) {
                out.push(one(what, &path, hint));
            }
        }
    }
    out.order();
    out
}

const MADE_BY_SETUP: &str =
    "does not exist; if a setup step or another block makes it, ignore this";
const NO_FILE: &str = "is not a regular file, and a container's variables are read more than once: name a file, or give the variables in env";
const MOUNTED: &str = "does not exist; make it, or list it in the outputs of the task that makes it. For a folder that starts empty, write create = true in the mount";

/// What the stack's tasks say they make.
fn made_by_tasks(cfg: &Config, host: &dyn Host) -> Vec<PathBuf> {
    let tasks = cfg.instances.iter().filter(|i| i.enabled);
    let tasks = tasks.filter_map(Instance::command).filter(|c| c.task);
    tasks
        .flat_map(|c| {
            let dir = host.abs(Path::new(&c.dir));
            c.outputs
                .iter()
                .map(move |o| crate::paths::clean(&dir.join(o)))
        })
        .collect()
}

/// Whether `path` is one of `made`, or in it, or around it (a run that makes `dist/index.html` makes `dist`).
fn is_made(made: &[PathBuf], path: &Path) -> bool {
    made.iter()
        .any(|m| m.starts_with(path) || path.starts_with(m))
}

/// What the block names that is missing: (what it is, its absolute path, what is wrong with it).
fn missing(inst: &Instance, host: &dyn Host) -> Vec<(&'static str, String, &'static str)> {
    let mut out = Vec::new();
    let is_dir = |p: &str| host.abs(Path::new(p)).is_dir();
    match &inst.spec {
        Spec::Command(c) => {
            // A download with no `dir` runs where it lands, which is there once it has run.
            let lands = !c.download.is_empty() && !c.dir_set;
            if !lands && !is_dir(&c.dir) {
                out.push(("dir", c.dir.clone(), MADE_BY_SETUP));
            }
            // It may be a named pipe, which a start reads.
            let env_file = host.abs(Path::new(&c.env_file));
            if !c.env_file.is_empty() && (env_file.is_dir() || !env_file.exists()) {
                out.push(("env_file", c.env_file.clone(), MADE_BY_SETUP));
            }
        }
        Spec::Container(c) => in_container(&mut out, host, &c.env_file, &c.mounts),
        Spec::Shared(s) => in_container(&mut out, host, &s.env_file, s.settings.mounts()),
        _ => {}
    }
    out
}

fn in_container(
    out: &mut Vec<(&'static str, String, &'static str)>,
    host: &dyn Host,
    env_file: &str,
    mounts: &[Mount],
) {
    let at = |p: &str| host.abs(Path::new(p));
    let there = std::fs::metadata(at(env_file));
    let is_file = there.is_ok_and(|m| m.is_file() || doze_os::dotenv::is_null(&m));
    if !env_file.is_empty() && !is_file {
        let hint = match at(env_file).exists() {
            true => NO_FILE,
            false => MADE_BY_SETUP,
        };
        out.push(("env_file", env_file.to_owned(), hint));
    }
    // A file may be mounted as well as a folder.
    for m in mounts
        .iter()
        .filter(|m| !m.create && !at(&m.source).exists())
    {
        out.push(("mount source", m.source.clone(), MOUNTED));
    }
}
