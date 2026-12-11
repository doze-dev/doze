//! Which files a stack's load reads, by doze-config's rule (`files::gather`): doze.hcl and its sibling `*.doze.hcl`,
//! sorted; or, in a folder with no doze.hcl, every `*.hcl` in it, sorted. And a stamp of them, so a change is seen.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The files as last seen: each one's name, when it changed and its size. A file added or removed changes it too.
pub type Stamp = Vec<(String, Option<SystemTime>, u64)>;

/// The config files of the stack in `dir`, in the order a load merges them.
#[must_use]
pub fn config_files(dir: &Path) -> Vec<PathBuf> {
    let main = dir.join("doze.hcl");
    if main.is_file() {
        let mut out = vec![main];
        out.extend(names(dir, |n| n.ends_with(".doze.hcl") && n != "doze.hcl"));
        out
    } else {
        names(dir, |n| n.ends_with(".hcl"))
    }
}

/// The files in `dir` whose names `want`, sorted by name.
fn names(dir: &Path, want: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| !t.is_dir()))
        .filter_map(|e| {
            let n = e.file_name().into_string().ok()?;
            want(&n).then(|| (n, e.path()))
        })
        .collect();
    out.sort();
    out.into_iter().map(|(_, p)| p).collect()
}

/// The stamp of the config files in `dir` now: cheap (one folder read, a metadata call a file).
#[must_use]
pub fn stamp(dir: &Path) -> Stamp {
    config_files(dir)
        .into_iter()
        .map(|p| {
            let m = std::fs::metadata(&p).ok();
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            (
                name,
                m.as_ref().and_then(|m| m.modified().ok()),
                m.map_or(0, |m| m.len()),
            )
        })
        .collect()
}
