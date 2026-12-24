//! Folders and files a block names that are not there. It is a warning and not an error: a `setup` step or an earlier
//! task may make the folder, and a stack is loaded far more often than it is started. Left alone, the first sign is
//! the start's own failure, with no line to look at.

use crate::error::At;
use crate::host::Host;
use crate::model::{Config, Instance, Spec};
use std::collections::BTreeMap;
use std::path::Path;

pub(crate) fn warnings(cfg: &Config, host: &dyn Host, at: &BTreeMap<String, At>) -> Vec<String> {
    let mut out = Vec::new();
    for inst in cfg.instances.iter().filter(|i| i.enabled) {
        let place = at
            .get(&inst.name)
            .map_or_else(|| cfg.path.clone(), ToString::to_string);
        let one = |what: &str, path: &str, hint: &str| {
            format!(
                "{place}: {}: {what} {path} does not exist{hint}",
                inst.title()
            )
        };
        for (what, path, hint) in missing(inst, host) {
            out.push(one(what, &path, hint));
        }
    }
    out.sort();
    out
}

const MADE_BY_SETUP: &str = "; if a setup step or another block makes it, ignore this";
const FROM_FILE: &str = "; a container's env_file is relative to the file that declares the block (defaults.dir does not move it)";

/// What the block names that is missing: (what it is, its absolute path, what to add to the message).
fn missing(inst: &Instance, host: &dyn Host) -> Vec<(&'static str, String, &'static str)> {
    let mut out = Vec::new();
    let is_dir = |p: &str| host.abs(Path::new(p)).is_dir();
    let is_file = |p: &str| host.abs(Path::new(p)).is_file();
    match &inst.spec {
        Spec::Command(c) => {
            // A download with no `dir` runs where it lands, which is there once it has run.
            let lands = !c.download.is_empty() && !c.dir_set;
            if !lands && !is_dir(&c.dir) {
                out.push(("dir", c.dir.clone(), MADE_BY_SETUP));
            }
            if !c.env_file.is_empty() && !is_file(&c.env_file) {
                out.push(("env_file", c.env_file.clone(), MADE_BY_SETUP));
            }
        }
        Spec::Container(c) if !c.env_file.is_empty() && !is_file(&c.env_file) => {
            out.push(("env_file", c.env_file.clone(), FROM_FILE));
        }
        Spec::Shared(s) if !s.env_file.is_empty() && !is_file(&s.env_file) => {
            out.push(("env_file", s.env_file.clone(), FROM_FILE));
        }
        _ => {}
    }
    out
}
