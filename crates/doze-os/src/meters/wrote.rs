//! How much a process and everything it started have written so far: when that has not grown, none of them can have
//! written a file that changed. That it has grown says nothing of which file it was.

use super::{MOST, native::Reader};
use std::collections::BTreeSet;

/// The bytes that `root` and all under it have written. `None` when it is not known of all of them.
#[must_use]
pub fn wrote(root: u32) -> Option<u64> {
    let reader = Reader::new()?;
    let (mut total, mut seen, mut todo) = (0u64, BTreeSet::new(), vec![root]);
    while let Some(pid) = todo.pop() {
        if !seen.insert(pid) {
            continue;
        }
        if seen.len() > MOST {
            return None;
        }
        total = total.saturating_add(reader.wrote(pid)?);
        todo.extend(reader.children(pid));
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::io::{BufRead, BufReader, Write};

    /// A shell that appends to a file has written more after each time, also by a child; one that only answers has not.
    #[test]
    fn a_write_to_a_file_is_seen_at_once() {
        let t = tempfile::tempdir().unwrap();
        // The loop is the child's, and the answer comes after the write.
        let script = "(while read x; do [ $x = write ] && echo line >> f; echo done; done); :";
        let mut sh = std::process::Command::new("/bin/sh")
            .args(["-c", script])
            .current_dir(t.path())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut to = sh.stdin.take().unwrap();
        let mut from = BufReader::new(sh.stdout.take().unwrap());
        let mut ask = |what: &str| {
            writeln!(to, "{what}").unwrap();
            from.read_line(&mut String::new()).unwrap();
            wrote(sh.id()).unwrap()
        };
        let before = ask("nothing");
        // Linux counts the answer too.
        let same = ask("nothing") - before;
        if cfg!(target_os = "macos") {
            assert_eq!(same, 0);
        }
        let wrote_one = ask("write");
        assert!(wrote_one > before + 2 * same, "{before} {wrote_one}");
        assert!(ask("write") > wrote_one + same);
        drop(ask);
        drop(to);
        sh.wait().unwrap();
        assert_eq!(wrote(sh.id()), None, "gone");
    }
}
