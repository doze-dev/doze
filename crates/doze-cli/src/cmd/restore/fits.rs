//! Whether what is in a backup can go where it is to go, looked at before anything is stopped.
//!
//! | The block here                                    | Then                                                        |
//! |---------------------------------------------------|-------------------------------------------------------------|
//! | is of another kind (a module, not a container)    | refused                                                     |
//! | has another image, another major version of it, or an older release | refused, unless `--any-version`                             |
//! | is to have the image of the data by a doze.hcl that is not in force yet, and another major version runs | refused: the restart first; a shared container of others too: `--change-shared` |
//! | is an older module than the data                  | the same: a newer one reads what an older one wrote         |
//! | has a volume that somebody else made, or uses     | refused                                                     |
//! | has a volume more than the backup                 | it is left as it is, and that is said                       |
//! | has a volume less                                 | that one is not put back, and that is said                  |
//! | is half replaced, and cannot be put back          | only `--from` replaces it, and only what is so together      |
//! | is on another kind of processor                   | that is said                                                |

use super::steps::Steps;
use super::{Wanted, series};
use crate::cli::data::Restore;
use crate::cmd::backup::{Block, FOLDER, half_restored, interrupted, listed, shown};
use crate::diag::{Diagnostic, ids};
use doze_backup::manifest;
use doze_config::{Config, Spec};
use std::path::Path;

/// What was asked, and of what.
struct To<'a> {
    a: &'a Restore,
    /// doze.hcl as it is now, which a running stack may not have taken yet.
    cfg: &'a Config,
    project: &'a Path,
}

/// The blocks of `w` that something is put back into stay in it.
pub(super) fn check(w: &mut Wanted, a: &Restore, cfg: &Config) -> Result<(), Diagnostic> {
    let to = To {
        a,
        cfg,
        project: &w.blocks.project,
    };
    let mut notes = each(&w.blocks.all, &w.from.manifest, &to)?;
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

/// Whether each of `blocks` can have its data of `from`, and what is said of those that can.
fn each(
    blocks: &[Block],
    from: &manifest::Manifest,
    to: &To<'_>,
) -> Result<Vec<String>, Diagnostic> {
    let mut notes = Vec::new();
    for b in blocks {
        if let Some(m) = from.block(&b.name) {
            one(b, m, to)?;
            notes.extend(unknown(b, m, &image_of(to.cfg, &b.name)));
            notes.extend(differs(b, m));
        }
    }
    Ok(notes)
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

/// The backup does not say which image wrote it.
fn unknown(b: &Block, m: &manifest::Block, written: &str) -> Option<String> {
    if !m.unfinished.is_empty() {
        let how = &m.unfinished;
        return Some(format!(
            "it is not a whole copy, and nothing starts on it by itself: {how}"
        ));
    }
    let some = m.kind == "container" && m.parts.iter().any(|p| p.file.is_some());
    (some && m.image.is_empty()).then(|| {
        format!(
            "it is not known which image wrote the data of {}: look whether {written} reads it",
            b.name
        )
    })
}

/// The image doze.hcl has for `name` now; empty: it is no container there.
pub(super) fn image_of(cfg: &Config, name: &str) -> String {
    match cfg.instance(name).map(|i| &i.spec) {
        Some(Spec::Container(c)) => c.image.clone(),
        Some(Spec::Shared(s)) => s.settings.image().to_owned(),
        _ => String::new(),
    }
}

fn one(b: &Block, m: &manifest::Block, to: &To<'_>) -> Result<(), Diagnostic> {
    let written = &image_of(to.cfg, &b.name);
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
    // Nothing was there: any program starts on that.
    if !m.parts.iter().any(|p| p.file.is_some()) {
        return Ok(());
    }
    match version(b, m, to, written) {
        Some((what, way)) if !to.a.any_version => Err(no(what)
            .note(way)
            .fix("--any-version puts it back all the same")),
        _ => in_force(b, m, to, written),
    }
}

/// The data fits what doze.hcl says, and what runs is another major version still: it would start on that data.
fn in_force(b: &Block, m: &manifest::Block, to: &To<'_>, written: &str) -> Result<(), Diagnostic> {
    let runs = b.data.image.as_str();
    let changes = to.a.change_shared && !b.shared.is_empty();
    if changes
        || written.is_empty()
        || !series::reads(&m.image, written)
        || series::reads(&m.image, runs)
    {
        return Ok(());
    }
    let what = format!(
        "doze.hcl has {written} for {}, and that is not in force yet: it is {runs} until the stack starts again",
        b.name
    );
    let no = Diagnostic::new(ids::DAEMON_REFUSED, what).note(format!(
        "nothing was replaced: {runs} would be started on the data of {}",
        m.image
    ));
    Err(no.fix(Steps::of(b, to.a, to.project).to_have(written)))
}

/// Why the program here may not read the data, and the way on. A container's is what doze.hcl has (`written`): it is what
/// starts on the data from the next `up` on.
fn version(b: &Block, m: &manifest::Block, to: &To<'_>, written: &str) -> Option<(String, String)> {
    let (was, is) = match b.data.kind.as_str() {
        "container" if written.is_empty() => (m.image.as_str(), b.data.image.as_str()),
        "container" => (m.image.as_str(), written),
        "module" if m.module != b.data.module => {
            let what = format!(
                "{} was the module {} and is {} now, so its data does not fit",
                b.name, m.module, b.data.module
            );
            return Some((what, String::new()));
        }
        "module" => (m.version.as_str(), b.data.version.as_str()),
        _ => return None,
    };
    if b.data.kind == "module" {
        let older = numbers(is) < numbers(was);
        return (older && !is.is_empty() && !was.is_empty()).then(|| {
            let what = format!(
                "the data of {} is of {} {was}, and {is} is here: an older one may not read it",
                b.name, b.data.module
            );
            let way = format!("doze modules upgrade {}, then doze up", b.data.module);
            (what, way)
        });
    }
    if was.is_empty() || series::reads(was, is) {
        return None;
    }
    let runs = b.data.image.as_str();
    let still = match series::same(runs, is) {
        true => String::new(),
        false => format!(" ({runs} until the stack starts again)"),
    };
    let what = format!(
        "the data of {} is of {was}, and doze.hcl has {is}{still}",
        b.name
    );
    let way = format!(
        "a database reads only the data of its own major version, and an older release not always what a newer one wrote. To move over: {}",
        Steps::of(b, to.a, to.project).to_move_over(was, is)
    );
    Some((what, way))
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

    /// What is here, a container that runs `runs`, with the backup's of `was`, under a doze.hcl that has `written`.
    fn refused(was: &str, runs: &str, written: &str, any_version: bool) -> Option<String> {
        let b = Block::for_tests("db", "container", runs);
        refused_of(&b, was, written, any_version)
    }

    fn refused_of(b: &Block, was: &str, written: &str, any_version: bool) -> Option<String> {
        let from = manifest::Manifest {
            blocks: vec![manifest::Block {
                name: "db".into(),
                kind: "container".into(),
                image: was.into(),
                parts: vec![manifest::Part {
                    file: Some("db/data.tar".into()),
                    ..manifest::Part::default()
                }],
                ..manifest::Block::default()
            }],
            ..manifest::Manifest::default()
        };
        let container = doze_config::model::Container {
            image: written.into(),
            ..Default::default()
        };
        let cfg = Config {
            instances: vec![doze_config::Instance {
                name: "db".into(),
                spec: Spec::Container(Box::new(container)),
                ..Default::default()
            }],
            ..Config::default()
        };
        let a = Restore {
            names: Vec::new(),
            from: Some("old.tar".into()),
            undo: false,
            shared: false,
            change_shared: false,
            any_version,
            dry: crate::cli::args::DryRun { dry_run: false },
        };
        let said = |d: Diagnostic| format!("{} | {}", d.message, d.fix.unwrap_or_default());
        let to = To {
            a: &a,
            cfg: &cfg,
            project: Path::new("here"),
        };
        each(std::slice::from_ref(b), &from, &to).err().map(said)
    }

    /// Another project uses it: it is changed for both by the restore itself, and nothing is deleted on the way there.
    #[test]
    fn a_shared_one_is_changed_for_all_by_the_restore() {
        let mut b = Block::for_tests("db", "container", "postgres:17");
        b.shared = "pg".into();
        b.data.used_by = vec![doze_control::ShareProject {
            name: "market".into(),
            dir: "elsewhere".into(),
        }];
        let said = refused_of(&b, "postgres:18", "postgres:18", true).unwrap();
        let steps = [
            "| image = \"postgres:18\" for pg in doze.hcl, here and in market ·",
            "doze down here and in market ·",
            "doze restore --from old.tar --change-shared --any-version ·",
            "doze up, here and in market",
        ];
        let at: Vec<usize> = steps.iter().map(|s| said.find(s).expect(s)).collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{said}");
        assert!(!said.contains("reset"), "{said}");
        // It is this project's alone: its start changes it.
        b.data.used_by.clear();
        let said = refused_of(&b, "postgres:18", "postgres:18", false).unwrap();
        assert!(
            said.ends_with("| doze down, then doze restore --from old.tar"),
            "{said}"
        );
    }

    /// Nobody noted what wrote it, or there was nothing: that is no other version.
    #[test]
    fn what_is_not_known_is_not_refused() {
        assert_eq!(refused("", "postgres:17", "postgres:17", false), None);
        assert_eq!(refused("", "postgres:17", "postgres:18", false), None);
    }

    /// `17` runs in all of them. Its data never comes to be under another major version, now or at the next `up`.
    #[test]
    fn an_edit_that_is_not_in_force_counts() {
        const RUNS: &str = "postgres:17";
        let any = "--any-version puts";
        let rows = [
            ("postgres:17", "postgres:17", None, None),
            // The next `up` starts 18 on it.
            ("postgres:17", "postgres:18", Some(any), None),
            // It is what is wanted, and 17 would start on it now, whatever is asked for.
            (
                "postgres:18",
                "postgres:18",
                Some("doze down, then"),
                Some("doze down, then"),
            ),
            ("postgres:16", "postgres:18", Some(any), None),
            ("postgres:18", "postgres:17", Some(any), None),
            // One of the same major version is no other.
            ("postgres:17", "postgres:17.2", None, None),
        ];
        for (was, written, plain, any_version) in rows {
            for (any, says) in [(false, plain), (true, any_version)] {
                let said = refused(was, RUNS, written, any);
                let ok = match (&said, says) {
                    (None, None) => true,
                    (Some(said), Some(says)) => said.contains(says),
                    _ => false,
                };
                assert!(ok, "{was} under {written}, {any}: {said:?}");
            }
        }
        let said = refused("postgres:18", RUNS, "postgres:18", false).unwrap();
        assert!(
            said.contains("postgres:17 until the stack starts again"),
            "{said}"
        );
    }

    #[test]
    fn versions_are_compared_by_number() {
        assert!(numbers("0.10.0") > numbers("0.9.2"));
        assert!(numbers("v1.0") > numbers("0.9.2"));
    }
}
