//! Whether what is in a backup can go where it is to go, looked at before anything is stopped.
//!
//! | The block here                                    | Then                                                        |
//! |---------------------------------------------------|-------------------------------------------------------------|
//! | is of another kind (a module, not a container)    | refused                                                     |
//! | has another image, or another major version of it | refused, unless `--any-version`                             |
//! | is an older module than the data                  | the same: a newer one reads what an older one wrote         |
//! | has a volume that somebody else made, or uses     | refused                                                     |
//! | has a volume more than the backup                 | it is left as it is, and that is said                       |
//! | has a volume less                                 | that one is not put back, and that is said                  |
//! | is half replaced, and cannot be put back          | only `--from` replaces it, and only what is so together      |
//! | is on another kind of processor                   | that is said                                                |

use super::Wanted;
use crate::cli::data::Restore;
use crate::cmd::backup::{Block, FOLDER, half_restored, interrupted, listed, shown};
use crate::diag::{Diagnostic, ids};
use doze_backup::manifest;

/// The blocks of `w` that something is put back into stay in it.
pub(super) fn check(w: &mut Wanted, a: &Restore) -> Result<(), Diagnostic> {
    let mut notes = Vec::new();
    for b in &w.blocks.all {
        let Some(m) = w.from.manifest.block(&b.name) else {
            continue;
        };
        one(b, m, a)?;
        notes.extend(differs(b, m));
    }
    let from = &w.from.manifest;
    let some = |b: &Block| {
        let m = from.block(&b.name);
        m.is_some_and(|m| m.parts.iter().any(|p| b.spot(&p.name).is_some()))
    };
    if !w.blocks.all.iter().any(some) {
        let none = Diagnostic::new(ids::NOTHING_TO_DO, "nothing in the backup has a place here");
        return Err(notes.into_iter().fold(none, Diagnostic::note));
    }
    w.blocks.all.retain(some);
    let (was, is) = (cpu(&from.platform), crate::platform::os_arch());
    if !was.is_empty() && was != cpu(&is) {
        notes.push(format!(
            "the data was written on another kind of processor ({was}): not every database reads that"
        ));
    }
    w.notes.extend(notes);
    Ok(())
}

/// `arm64` of `darwin/arm64`.
fn cpu(platform: &str) -> &str {
    platform.rsplit(['/', '-']).next().unwrap_or(platform)
}

/// What the blocks have is half replaced, and is given up for what `--from` names. Blocks that are whole do not go with
/// them: their data is kept first, and one note cannot say both.
pub(super) fn lost(w: &Wanted, a: &Restore) -> Result<bool, Diagnostic> {
    let half = |b: &&Block| !b.data.half_restored.is_empty();
    let Some(one) = w.blocks.all.iter().find(half) else {
        return Ok(false);
    };
    let Some(from) = &a.from else {
        return Err(half_restored(one));
    };
    if w.blocks.all.iter().all(|b| half(&b)) {
        return Ok(true);
    }
    let names = w.blocks.all.iter().filter(half).map(|b| b.name.clone());
    let names: Vec<String> = names.collect();
    let fix = format!("doze restore --from {} {}", shown(from), names.join(" "));
    Err(half_restored(one)
        .note("nothing was replaced: the blocks whose data is whole are not restored with it")
        .fix(format!("{fix}, and then the others")))
}

fn one(b: &Block, m: &manifest::Block, a: &Restore) -> Result<(), Diagnostic> {
    let no = |what: String| Diagnostic::new(ids::DAEMON_REFUSED, what).note("nothing was replaced");
    if m.kind != b.data.kind {
        let what = format!(
            "{} was a block of kind {} and is one of kind {} now, so its data does not fit",
            b.name, m.kind, b.data.kind
        );
        return Err(no(what));
    }
    for why in [&b.data.refused, &b.data.not_replaced] {
        if !why.is_empty() {
            let what = format!("the data of {} cannot be replaced now", b.name);
            return Err(no(what).note(why.clone()));
        }
    }
    match version(b, m) {
        Some((what, way)) if !a.any_version => Err(no(what)
            .note(way)
            .fix("--any-version puts it back all the same")),
        _ => Ok(()),
    }
}

/// Why the program here may not read the data, and the way on.
fn version(b: &Block, m: &manifest::Block) -> Option<(String, String)> {
    let (was, is) = match b.data.kind.as_str() {
        "container" => (&m.image, &b.data.image),
        "module" if m.module != b.data.module => {
            let what = format!(
                "{} was the module {} and is {} now, so its data does not fit",
                b.name, m.module, b.data.module
            );
            return Some((what, String::new()));
        }
        "module" => (&m.version, &b.data.version),
        _ => return None,
    };
    if b.data.kind == "module" {
        let older = numbers(is) < numbers(was);
        return (older && !is.is_empty() && !was.is_empty()).then(|| {
            let what = format!(
                "the data of {} is of {} {was}, and {is} is here: an older one may not read it",
                b.name, b.data.module
            );
            (what, format!("doze modules upgrade {}", b.data.module))
        });
    }
    if same_major(was, is) {
        return None;
    }
    let what = format!("the data of {} is of {was}, and doze.hcl has {is}", b.name);
    let way = format!(
        "a database reads only the data of its own major version. To move over: image = \"{was}\" in doze.hcl, doze restore, a dump with the database's own tool, then the new image and the dump into it"
    );
    Some((what, way))
}

/// An image's name without its tag and digest, and the tag.
fn split(image: &str) -> (&str, &str) {
    let named = image.split('@').next().unwrap_or(image);
    let slash = named.rfind('/').map_or(0, |n| n + 1);
    match named.get(slash..).and_then(|last| last.find(':')) {
        Some(n) => {
            let (name, tag) = named.split_at(slash + n);
            (name, tag.trim_start_matches(':'))
        }
        None => (named, "latest"),
    }
}

/// `docker.io/library/postgres` is `postgres`.
fn short(name: &str) -> &str {
    let name = name.strip_prefix("docker.io/").unwrap_or(name);
    name.strip_prefix("library/").unwrap_or(name)
}

/// The same image with the same first number in its tag, or with the very same tag.
fn same_major(was: &str, is: &str) -> bool {
    let ((name, tag), (other, now)) = (split(was), split(is));
    let first = |t: &str| {
        let from = t.trim_start_matches(|c: char| !c.is_ascii_digit());
        let end = from
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(from.len());
        from.get(..end).filter(|n| !n.is_empty()).map(str::to_owned)
    };
    let number = first(tag);
    short(name) == short(other) && (tag == now || (number.is_some() && number == first(now)))
}

/// A version's numbers, to compare.
fn numbers(v: &str) -> Vec<u64> {
    let of = v.trim_start_matches('v').split('-').next().unwrap_or(v);
    of.split('.').map(|n| n.parse().unwrap_or(0)).collect()
}

/// What stays as it is, or is not put back.
fn differs(b: &Block, m: &manifest::Block) -> Vec<String> {
    let mut out = Vec::new();
    let gone: Vec<String> = m
        .parts
        .iter()
        .filter(|p| p.name != FOLDER || !b.is_folder())
        .filter(|p| p.file.is_some() && b.spot(&p.name).is_none())
        .map(|p| p.name.clone())
        .collect();
    if !gone.is_empty() {
        out.push(format!(
            "the volume {} of {} is in the backup and not in doze.hcl: it is left out",
            listed(&gone),
            b.name
        ));
    }
    let new = b.data.volumes.iter().filter(|v| m.part(&v.name).is_none());
    let new: Vec<String> = new.map(|v| v.name.clone()).collect();
    if !new.is_empty() {
        out.push(format!(
            "the volume {} of {} is not in the backup: it stays as it is",
            listed(&new),
            b.name
        ));
    }
    let same_tag = m.image == b.data.image;
    if same_tag && !m.digest.is_empty() && !b.data.digest.is_empty() && m.digest != b.data.digest {
        out.push(format!(
            "{} is a newer or older build of {} than the data is of",
            b.name, m.image
        ));
    }
    out
}

/// Every part that is to be put back is what was written.
pub(super) fn whole(w: &Wanted) -> Result<(), Diagnostic> {
    let stop = || w.blocks.ask.raised();
    for b in &w.blocks.all {
        let parts = w
            .of(&b.name)
            .map(|m| m.parts.as_slice())
            .unwrap_or_default();
        for p in parts.iter().filter(|p| p.file.is_some()) {
            w.from.check(p, &stop).map_err(|why| match stop() {
                true => interrupted(),
                false => Diagnostic::new(ids::DAEMON_REFUSED, why).note("nothing was replaced"),
            })?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_database_reads_its_own_major_version() {
        for (was, is, same) in [
            ("postgres:18", "postgres:18", true),
            (
                "postgres:18.1",
                "docker.io/library/postgres:18-alpine",
                true,
            ),
            ("postgres:17", "postgres:18", false),
            ("postgres", "postgres:latest", true),
            ("postgres:latest", "postgres:18", false),
            ("mysql:8", "mariadb:8", false),
            (
                "localhost:5000/pg:v2.1",
                "localhost:5000/pg:v2.3@sha256:ab",
                true,
            ),
            ("localhost:5000/pg", "localhost:5000/pg:1", false),
        ] {
            assert_eq!(same_major(was, is), same, "{was} and {is}");
        }
    }

    #[test]
    fn versions_are_compared_by_number() {
        assert!(numbers("0.10.0") > numbers("0.9.2"));
        assert!(numbers("v1.0") > numbers("0.9.2"));
    }
}
