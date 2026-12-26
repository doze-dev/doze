//! The module pins a daemon started with. A daemon resolves each module's build from doze.lock once, when it starts, so a
//! pin `doze modules upgrade` moves (or a pulled doze.lock) is not what the running stack runs until it starts again.
//! The daemon records the pins it read (`run/modules.pins`, a line `doze/aws 0.3.10` each: plain text, no JSON code
//! in the binary for it), and `doze up` and `doze sync`
//! compare them with doze.lock as it is now, as they compare doze.hcl's blocks with `run/blocks.json`.

use doze_order::{Keyed, Order};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use crate::ctl::RunDir;

/// Each module's pinned version in doze.lock, by source (`doze/aws` → `0.3.11`); empty when there is no lock or it
/// cannot be read.
#[must_use]
pub fn in_lock(lock: &Path) -> BTreeMap<String, String> {
    doze_fetch::lock::Lock::load(lock)
        .map(|l| {
            l.modules
                .into_iter()
                .map(|(source, pin)| (source, pin.version))
                .keyed()
        })
        .unwrap_or_default()
}

/// The doze.lock of the stack whose config is `config` (doze.hcl, or the directory `-c` named).
#[must_use]
pub fn lock_of(config: &Path) -> PathBuf {
    let dir = if config.is_dir() {
        config
    } else {
        config.parent().unwrap_or_else(|| Path::new("."))
    };
    dir.join(doze_fetch::lock::FILE)
}

fn file(run: &RunDir) -> PathBuf {
    run.path().join("modules.pins")
}

/// Records the pins of `lock` as the ones this daemon starts with.
///
/// # Errors
/// The record could not be written.
pub fn write(run: &RunDir, lock: &Path) -> io::Result<()> {
    let text: String = in_lock(lock)
        .iter()
        .map(|(source, version)| format!("{source} {version}\n"))
        .collect();
    std::fs::write(file(run), text)
}

/// The pins the running daemon started with; `None` when there is no record (a daemon from before the record, which
/// is not compared, as nothing says what it runs).
#[must_use]
pub fn started(run: &RunDir) -> Option<BTreeMap<String, String>> {
    let text = std::fs::read_to_string(file(run)).ok()?;
    Some(
        text.lines()
            .filter_map(|l| l.split_once(' '))
            .map(|(source, version)| (source.to_owned(), version.to_owned()))
            .keyed(),
    )
}

/// Each module whose pin differs between `then` (what the daemon started with) and `now` (doze.lock): its source, the
/// version it runs (`-` when it had none) and the one doze.lock pins (`-` when it pins none now).
#[must_use]
pub fn moved(
    then: &BTreeMap<String, String>,
    now: &BTreeMap<String, String>,
) -> Vec<(String, String, String)> {
    let none = || "-".to_owned();
    let mut out: Vec<(String, String, String)> = now
        .iter()
        .filter(|(source, v)| then.get(*source) != Some(*v))
        .map(|(source, v)| {
            (
                source.clone(),
                then.get(source).cloned().unwrap_or_else(none),
                v.clone(),
            )
        })
        .collect();
    out.extend(
        then.iter()
            .filter(|(source, _)| !now.contains_key(*source))
            .map(|(source, v)| (source.clone(), v.clone(), none())),
    );
    out.order();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
            .collect()
    }

    #[test]
    fn a_pin_moved_added_or_dropped_is_a_move_and_the_same_pins_are_none() {
        let then = map(&[
            ("doze/aws", "0.3.10"),
            ("doze/kafka", "0.2.8"),
            ("doze/old", "1.0.0"),
        ]);
        let now = map(&[
            ("doze/aws", "0.3.11"),
            ("doze/kafka", "0.2.8"),
            ("doze/new", "0.1.0"),
        ]);
        assert_eq!(
            moved(&then, &now),
            vec![
                ("doze/aws".into(), "0.3.10".into(), "0.3.11".into()),
                ("doze/new".into(), "-".into(), "0.1.0".into()),
                ("doze/old".into(), "1.0.0".into(), "-".into()),
            ]
        );
        assert!(moved(&now, &now).is_empty());
    }

    #[test]
    fn the_record_is_what_the_lock_pinned_when_written() {
        let dir = std::env::temp_dir().join(format!("doze-pins-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let lock = dir.join(doze_fetch::lock::FILE);
        std::fs::write(
            &lock,
            "modules:\n    doze/aws:\n        version: 0.3.10\n        protocol: 2\n",
        )
        .unwrap();
        let run = RunDir::of(&dir);
        std::fs::create_dir_all(run.path()).unwrap();
        assert_eq!(started(&run), None, "no record yet");
        write(&run, &lock).unwrap();
        assert_eq!(started(&run), Some(map(&[("doze/aws", "0.3.10")])));
        assert_eq!(lock_of(&dir.join("doze.hcl")), lock);
        assert_eq!(lock_of(&dir), lock);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
