//! The `env_file` of an app or a service: what its program got of it, and whether a save of it changes that.
//!
//! A program reads its variables when it is started, so one that runs goes on with the old ones after an edit. A save counts
//! when it gives the program a variable that it does not have, takes one away, or changes one: not a comment, not a file
//! that is written again as it was, and not a variable that the block's `env` sets anyway. A file that is gone, or cannot be
//! read, says nothing: an editor may be about to write it. How often one that counts is followed is decided where it is for
//! every file ([`crate::own_files`]).
//!
//! The values are secrets: they are compared here, and no text says one, nor a name that may be a part of one
//! ([`doze_os::dotenv::said`]).

use crate::own_files::Sum;
use crate::process::ProcessSpec;
use crate::stack::{Kind, Service};
use crate::watch::Set;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What the program of the latest start got of its `env_file`; `None`: the start did not come so far.
#[derive(Default)]
pub(crate) struct Given(pub(crate) Option<BTreeMap<String, String>>);

impl std::fmt::Debug for Given {
    /// Without the values, and the names, which may be parts of one.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Given")
            .field(&self.0.as_ref().map(BTreeMap::len))
            .finish()
    }
}

impl Given {
    /// The names of the variables that are other ones in `text`, the file as it is now, as they may be said, and a print of all
    /// it has; `None`: the program has them all.
    pub(crate) fn other_in(&self, spec: &ProcessSpec, text: &str) -> Option<(String, Sum)> {
        let now = spec.gets_of(doze_os::dotenv::parse(text));
        let names = doze_os::dotenv::said(self.differing(&now), text);
        if names.is_empty() && self.0.is_some() {
            return None;
        }
        let mut all = Vec::new();
        for part in now.iter().flat_map(|(name, value)| [name, value]) {
            all.extend(part.len().to_le_bytes());
            all.extend(part.as_bytes());
        }
        Some((names, crate::saved_since::sum(&all)))
    }

    /// Those whose value is another in `now`, or that are in one of the two only: each with the value it has there, or had.
    fn differing<'a>(&'a self, now: &'a BTreeMap<String, String>) -> Vec<(&'a str, &'a str)> {
        static NONE: BTreeMap<String, String> = BTreeMap::new();
        let then = self.0.as_ref().unwrap_or(&NONE);
        let gone = then.iter().filter(|(name, _)| !now.contains_key(*name));
        let other = now.iter().filter(|(name, v)| then.get(*name) != Some(v));
        let all = other.chain(gone);
        all.map(|(name, v)| (name.as_str(), v.as_str())).collect()
    }
}

/// The `env_file` of `svc`, unless `watch` looks at it already: then every save of it counts.
pub(crate) fn beside_watch(watched: &[Set], svc: &Service) -> Option<PathBuf> {
    let Kind::Process(spec) = &svc.kind else {
        return None;
    };
    let file = spec.env_file.as_ref()?;
    let looked_at = watched.iter().any(|s| s.has(file));
    (!looked_at).then(|| file.clone())
}

/// The look at `file` alone.
pub(crate) fn set(file: &Path) -> Option<Set> {
    let mut glob = String::new();
    for c in file.file_name()?.to_str()?.chars() {
        // A class of the one character: a backslash would be a separator on Windows.
        match c {
            '*' | '?' | '[' => glob.extend(['[', c, ']']),
            c => glob.push(c),
        }
    }
    Some(Set {
        dir: file.parent()?.to_path_buf(),
        globs: vec![glob],
    })
}

#[cfg(test)]
#[path = "env_file_tests.rs"]
mod tests;
