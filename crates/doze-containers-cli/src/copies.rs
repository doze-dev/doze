//! A backup or a restore of a doze home copies volumes through the engine, and stops and wakes its containers. So the engine,
//! and its data, is not taken away beside one, nor beside a restore that was stopped halfway: what puts its old data back
//! needs the engine. Asked before anything is removed, and once more by root's script on Linux, where the password may have
//! been waited for.

use crate::cmd::quote;
use doze_containers_view::problem::{Problem, codes};
use doze_os::{copying, fs::shown};
use std::path::{Path, PathBuf};

/// Why the engine cannot go now, for a person: a backup or a restore in the doze home `home` is not done.
pub(crate) fn done(home: &Path) -> Result<(), Problem> {
    let nothing = "nothing was removed";
    let free = copying::is_free(home).map_err(|e| {
        let at = shown(&home.join("locks"));
        let why = format!("whether a backup is under way cannot be told from {at}: {e}");
        let p = Problem::new(codes::ENGINE_MACHINE, why).note(nothing);
        p.fix("put that right, and run it again")
    })?;
    if !free {
        let why = "a backup or a restore is under way, and it uses the engine";
        let p = Problem::new(codes::ENGINE_MACHINE, why).note(nothing);
        return Err(p.fix("wait until it is done, and run it again"));
    }
    half_done(home).map_or(Ok(()), |at| {
        let why = format!(
            "a restore was stopped halfway, and what puts its old data back needs the engine ({})",
            shown(&at)
        );
        let p = Problem::new(codes::ENGINE_MACHINE, why).note(nothing);
        Err(p.fix("doze restore --undo in that project's folder, and run it again"))
    })
}

/// The note of a restore that is not over (`doze_backup::note`): its name is the time, and it does not say `placed`.
fn half_done(home: &Path) -> Option<PathBuf> {
    let its = |at: &PathBuf| {
        let name = at.file_name().unwrap_or_default().to_string_lossy();
        let when = name.strip_suffix(".json").unwrap_or_default();
        !when.is_empty() && when.bytes().all(|b| b.is_ascii_digit() || b == b'-')
    };
    let over = |at: &PathBuf| {
        let text = std::fs::read(at).unwrap_or_default();
        let note: Option<serde_json::Value> = serde_json::from_slice(&text).ok();
        note.is_some_and(|n| n.get("placed") == Some(&serde_json::Value::Bool(true)))
    };
    let all = std::fs::read_dir(home.join("restores")).into_iter();
    let mut all = all.flatten().flatten().map(|e| e.path());
    all.find(|at| its(at) && !over(at))
}

/// The same in root's script, for each of the doze homes `homes`: it ends there when one is not done. `free <lock>…`
/// and `in_use <what>` are functions of it for what comes after.
pub(crate) fn guard(homes: &[&Path]) -> String {
    let homes = homes.iter().map(|h| h.display().to_string());
    let homes: Vec<String> = homes.map(|h| quote(&h)).collect();
    format!(
        r#"in_use () {{ printf '%s\n' "$1 is in use: the engine stays" >&2; exit 3; }}
command -v flock >/dev/null || {{ echo 'there is no flock here, so whether the engine is in use cannot be told: it stays' >&2; exit 3; }}
free () {{ for l; do [ ! -e "$l" ] || {{ [ -f "$l" ] && flock -n "$l" true; }} || in_use "$l"; done; }}
for home in {}; do
free "$home/locks/backup.lock" "$home"/backups/*/restoring.lock "$home"/backups/*/*.tar.part
for n in "$home"/restores/*.json; do
case ${{n##*/}} in *[!0-9-]*.json) continue ;; esac
[ ! -e "$n" ] || {{ [ -f "$n" ] && grep -q '"placed": *true' -- "$n"; }} || in_use "$n"
done
done
"#,
        homes.join(" ")
    )
}

#[cfg(test)]
#[path = "copies_tests.rs"]
mod tests;
