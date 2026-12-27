//! The links of a folder that is unpacked. A tar may be anybody's, and a link in it may lead out of the folder by way of
//! others, each of which stays inside: where one leads is found out by following it as the system would, through the ones
//! that are to be made.

use crate::folder::{LeftOut, TOP, refused};
use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsString;
use std::io;
use std::path::{Component, Path, PathBuf};

/// As many as a system follows. One that goes on longer leads round and round, and nowhere.
const FOLLOWED_MOST: usize = 40;

/// Each by its path from the top, and what it says.
#[derive(Debug, Default)]
pub(crate) struct Links(BTreeMap<PathBuf, PathBuf>);

/// One step of a path.
enum Step {
    Down(OsString),
    Up,
    /// To where no path in the folder leads.
    Away,
}

fn steps(path: &Path) -> impl DoubleEndedIterator<Item = Step> {
    path.components().filter_map(|c| match c {
        Component::Normal(name) => Some(Step::Down(name.to_owned())),
        Component::CurDir => None,
        Component::ParentDir => Some(Step::Up),
        Component::RootDir | Component::Prefix(_) => Some(Step::Away),
    })
}

impl Links {
    pub(crate) fn add(&mut self, at: PathBuf, to: PathBuf) {
        self.0.insert(at, to);
    }

    /// The one at `at` leads to something in the folder, there or not.
    fn stays(&self, at: &Path) -> bool {
        let mut here = at.to_owned();
        let mut left: VecDeque<Step> = VecDeque::new();
        // Itself first, from the folder it is in.
        left.extend(at.file_name().map(|n| Step::Down(n.to_owned())));
        here.pop();
        let mut followed = 0;
        while let Some(step) = left.pop_front() {
            match step {
                Step::Down(name) => {
                    here.push(name);
                    let Some(to) = self.0.get(&here) else {
                        continue;
                    };
                    followed += 1;
                    if followed > FOLLOWED_MOST {
                        return true;
                    }
                    here.pop();
                    steps(to).rev().for_each(|s| left.push_front(s));
                }
                Step::Up if here != Path::new(TOP) => {
                    here.pop();
                }
                Step::Up | Step::Away => return false,
            }
        }
        true
    }

    /// Makes them in `into`, where all else is; those that were not made.
    pub(crate) fn make(&self, into: &Path) -> io::Result<Vec<LeftOut>> {
        let mut out = Vec::new();
        for (at, to) in &self.0 {
            // A thing cannot be in a link, and what would be there goes wherever that leads.
            if at == Path::new(TOP) || at.ancestors().skip(1).any(|a| self.0.contains_key(a)) {
                return Err(refused(at));
            }
            if into.join(at).symlink_metadata().is_ok() {
                return Err(refused(at));
            }
            if !self.stays(at) {
                out.push((at.clone(), "it leads out of its folder"));
                continue;
            }
            if let Some(folder) = into.join(at).parent() {
                doze_os::fs::create_private(folder)?;
            }
            match link(to, &into.join(at)) {
                Err(_) if cfg!(windows) => {
                    out.push((at.clone(), "Windows lets this person make no links"));
                }
                made => made?,
            }
        }
        Ok(out)
    }
}

#[cfg(unix)]
fn link(to: &Path, at: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(to, at)
}

#[cfg(windows)]
fn link(to: &Path, at: &Path) -> io::Result<()> {
    let leads = at.parent().map(|dir| dir.join(to));
    match leads.is_some_and(|l| l.is_dir()) {
        true => std::os::windows::fs::symlink_dir(to, at),
        false => std::os::windows::fs::symlink_file(to, at),
    }
}

#[cfg(not(any(unix, windows)))]
fn link(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_stays_or_leads_out_as_the_system_would_follow_it() {
        let mut all = Links::default();
        for (at, to) in [
            ("data/d/l", ".."),
            ("data/m", "d/l/../.."),
            ("data/n", "d/l/other"),
            ("data/a", "/etc/hosts"),
            ("data/up", "../data/x"),
            ("data/d/back", "../d/./x"),
            ("data/round", "about"),
            ("data/about", "round"),
            ("data/through", "a/x"),
        ] {
            all.add(at.into(), to.into());
        }
        for (at, stays) in [
            ("data/d/l", true),
            ("data/m", false),
            ("data/n", true),
            ("data/a", false),
            ("data/up", false),
            ("data/d/back", true),
            ("data/round", true),
            ("data/through", false),
        ] {
            assert_eq!(all.stays(Path::new(at)), stays, "{at}");
        }
    }
}
