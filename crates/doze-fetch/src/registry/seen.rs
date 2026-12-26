//! The newest index this machine has seen of each module, by the address it came from: `<home>/registry-seen`, a line
//! each. An old index has a good seal too, so without this a host could go on serving one and hide what came after.
//!
//! It is a memory and no more. A home without the file, or with one from a backup, takes the first index it is served
//! and remembers from there; a file that cannot be written leaves doze as it was before the file, and stops nothing.
//! The first index a machine ever sees can be an old one, and nothing here can tell.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The file, in the doze home.
pub const FILE: &str = "registry-seen";

const HEAD: &str = "# The newest index doze has seen of each module, by where it came from. An older one is refused.\n";

/// One line: `20261226143005 doze/kafka registry.doze-dev.com`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub serial: i64,
    pub module: String,
    pub address: String,
}

// fuzz:parser fuzz_seen
/// The lines that can be read; anything else in the file is passed over.
pub fn parse(text: &str) -> Vec<Line> {
    text.lines()
        .filter(|l| !l.contains(char::is_control))
        .filter_map(|l| {
            let mut parts = l.splitn(3, ' ');
            let serial = parts.next()?.parse().ok()?;
            let (module, address) = (parts.next()?.into(), parts.next()?.into());
            Some(Line {
                serial,
                module,
                address,
            })
        })
        .collect()
}

/// The file holding `lines`.
pub fn render(lines: &[Line]) -> String {
    let mut out = String::from(HEAD);
    for l in lines {
        out.push_str(&format!("{} {} {}\n", l.serial, l.module, l.address));
    }
    out
}

/// This machine's memory.
#[derive(Debug, Clone)]
pub struct Seen {
    home: PathBuf,
}

impl Seen {
    pub fn new(home: &Path) -> Seen {
        Seen {
            home: home.to_path_buf(),
        }
    }

    pub fn file(&self) -> PathBuf {
        self.home.join(FILE)
    }

    /// Takes note of an index with `serial`. The serial of a newer one that this machine has seen at `address`, if
    /// there is one.
    pub fn newer(&self, address: &str, module: &str, serial: i64) -> Option<i64> {
        let known = |lines: &[Line]| {
            lines
                .iter()
                .filter(|l| l.address == address && l.module == module)
                .map(|l| l.serial)
                .max()
        };
        let seen = known(&self.read().unwrap_or_default());
        if seen.is_none_or(|s| s < serial) {
            // Read again under the lock: another doze may have seen a newer one meanwhile, or another module.
            return self.change(|lines| {
                let seen = known(lines);
                if seen.is_none_or(|s| s < serial) {
                    lines.retain(|l| l.address != address || l.module != module);
                    lines.push(Line {
                        serial,
                        module: module.into(),
                        address: address.into(),
                    });
                }
                seen.filter(|s| *s > serial)
            });
        }
        seen.filter(|s| *s > serial)
    }

    fn read(&self) -> io::Result<Vec<Line>> {
        match fs::read(self.file()) {
            Ok(b) => Ok(parse(&String::from_utf8_lossy(&b))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    /// Changes the lines under a lock in the home, and writes them whole or not at all. What cannot be read or
    /// written is left as it is.
    fn change<T>(&self, change: impl FnOnce(&mut Vec<Line>) -> Option<T>) -> Option<T> {
        let locks = self.home.join("locks");
        let held = fs::create_dir_all(&locks)
            .and_then(|()| doze_os::fs::lock(&locks.join("registry-seen.lock")));
        let (Ok(_held), Ok(mut lines)) = (held, self.read()) else {
            return None;
        };
        let was = lines.clone();
        let out = change(&mut lines);
        if lines != was {
            let tmp = self.home.join(format!("{FILE}.tmp{}", std::process::id()));
            if fs::write(&tmp, render(&lines))
                .and_then(|()| fs::rename(&tmp, self.file()))
                .is_err()
            {
                let _ = fs::remove_file(&tmp);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const AT: &str = "registry.doze-dev.com";

    fn home(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("doze-seen-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn the_newest_is_kept_by_module_and_address() {
        let home = home("kept");
        let seen = Seen::new(&home);
        assert_eq!(seen.newer(AT, "doze/kafka", 5), None);
        assert_eq!(seen.newer(AT, "doze/kafka", 5), None);
        assert_eq!(seen.newer(AT, "doze/kafka", 4), Some(5));
        assert_eq!(seen.newer(AT, "doze/aws", 4), None);
        assert_eq!(seen.newer("/a copy/of it", "doze/kafka", 1), None);
        assert_eq!(seen.newer(AT, "doze/kafka", 6), None);
        assert_eq!(seen.newer(AT, "doze/kafka", 5), Some(6));
        let text = fs::read_to_string(seen.file()).unwrap();
        assert_eq!(
            text,
            format!("{HEAD}4 doze/aws {AT}\n1 doze/kafka /a copy/of it\n6 doze/kafka {AT}\n")
        );
        assert_eq!(render(&parse(&text)), text);
        let _ = fs::remove_dir_all(&home);
    }

    /// `doze up` starts a fetch for each module at once, each in a process of its own.
    #[test]
    fn writers_at_once_lose_nothing() {
        let home = home("atonce");
        std::thread::scope(|s| {
            for n in 1..=16 {
                let seen = Seen::new(&home);
                s.spawn(move || seen.newer(AT, &format!("doze/m{}", n % 4), n));
            }
        });
        let seen = Seen::new(&home);
        for (m, newest) in [(0, 16), (1, 13), (2, 14), (3, 15)] {
            assert_eq!(seen.newer(AT, &format!("doze/m{m}"), 0), Some(newest));
        }
        let _ = fs::remove_dir_all(&home);
    }

    /// A file somebody broke, and a home that cannot be written: doze takes what it is served, and does not fail.
    #[test]
    fn a_broken_file_or_home_stops_nothing() {
        let home = home("broken");
        fs::create_dir_all(&home).unwrap();
        let seen = Seen::new(&home);
        fs::write(
            seen.file(),
            b"\xff\n12\nx doze/kafka here\n7 doze/aws here\n",
        )
        .unwrap();
        assert_eq!(seen.newer("here", "doze/kafka", 3), None);
        assert_eq!(seen.newer("here", "doze/aws", 3), Some(7));
        fs::remove_file(seen.file()).unwrap();
        fs::create_dir(seen.file()).unwrap();
        assert_eq!(seen.newer("here", "doze/kafka", 1), None);
        let _ = fs::remove_dir_all(&home);
        fs::write(&home, "a file where the home should be").unwrap();
        assert_eq!(seen.newer("here", "doze/kafka", 1), None);
        let _ = fs::remove_file(&home);
    }
}
