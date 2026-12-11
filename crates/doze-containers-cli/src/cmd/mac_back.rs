//! The rest of the engine's life on a Mac beside installing it ([`super::mac`]): `install --previous` (one step
//! back), `install --dry-run` (the plan and the plist, nothing changed), and `uninstall`.

use super::engine_set::{self as set, Adopt, Set, State};
use super::launchd_plan as plan;
use super::mac::{Mac, apply, keep_two, observe};
use super::{Run, install, uninstall as linux};
use crate::args::UninstallEngine;
use crate::out::Outcome;
use crate::place::Place;
use doze_containers_view::Problem;
use doze_containers_view::activation as words;
use serde_json::json;

/// `install --previous`: the job pointed at the copy before, when no container runs. The one in use becomes the
/// one before, so `install` goes forward again.
pub(crate) fn previous(
    x: &mut Run<'_, '_>,
    m: &Mac,
    state: &mut State,
    in_use: Option<&Set>,
    dry_run: bool,
) -> Outcome {
    let back = state
        .previous
        .as_deref()
        .and_then(|name| Set::read(&m.engines.join(name)).ok())
        .ok_or_else(words::no_previous)?;
    let job = m.job(&back.dir);
    let steps = plan::install(&job, m.uid, &m.user_home, observe(x, m, &job));
    let from = in_use.map_or_else(|| "none".to_owned(), Set::said);
    let fields = json!({"engine": back.manifest.engine, "name": back.name(), "dryRun": dry_run});
    if dry_run {
        let shown = steps
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        return Ok(install::done(
            format!(
                "would go back to the containers engine {} from {from}:",
                back.said()
            ),
            Some(shown),
            fields,
        ));
    }
    if let Err(running) = super::mac::quiesce_now(x) {
        return Err(words::busy(running, x.inv));
    }
    apply(x, &steps)?;
    state.switched(&back.name());
    keep_two(m, state);
    state
        .write(&m.engines)
        .map_err(|why| Problem::new(doze_containers_view::problem::codes::ENGINE_MACHINE, why))?;
    Ok(install::done(
        words::went_back(&back.said(), &from, x.inv),
        None,
        fields,
    ))
}

/// `install --dry-run`: which set would provide the engine, the steps, and the job's plist.
pub(crate) fn dry_run(
    x: &Run<'_, '_>,
    m: &Mac,
    own: &Set,
    in_use: Option<&Set>,
    decided: Adopt,
) -> Outcome {
    let target = match (decided, in_use) {
        (Adopt::Already | Adopt::Keep(_), Some(used)) => used.dir.clone(),
        _ => m.engines.join(own.name()),
    };
    let job = m.job(&target);
    let steps = plan::install(&job, m.uid, &m.user_home, observe(x, m, &job));
    let mut shown: Vec<String> = Vec::new();
    if matches!(decided, Adopt::Fresh | Adopt::Newer) || in_use.is_none() {
        shown.push(format!(
            "copy {} to {}",
            own.dir.display(),
            target.display()
        ));
    }
    shown.extend(steps.iter().map(ToString::to_string));
    shown.push(String::new());
    shown.push(job.plist());
    let said = match (decided, in_use) {
        (Adopt::Newer, Some(used)) => format!(
            "would switch the containers engine from {} to {} (when no container runs):",
            used.said(),
            own.said()
        ),
        (Adopt::Already, Some(used)) => {
            format!("the containers engine {} is installed:", used.said())
        }
        (Adopt::Keep(_), Some(used)) => format!(
            "would keep the containers engine {} (this program's is {}):",
            used.said(),
            own.said()
        ),
        _ => format!("would install the containers engine {}:", own.said()),
    };
    let fields = json!({"engine": own.manifest.engine, "name": own.name(), "decided": format!("{decided:?}"),
        "dryRun": true});
    Ok(install::done(said, Some(shown.join("\n")), fields))
}

/// `uninstall` on a Mac: the containers that run are stopped (asked first), the job goes from launchd and its file
/// with it, the Docker link, and the engine's copies; the data stays unless `--delete-data`. The install record is
/// left holding only the note that it was uninstalled on purpose, so nothing sets it up again by itself (the app's
/// start, `dzc`'s first run) until `install`. Twice is the same as once: the second says so and keeps the first's day.
pub(crate) fn uninstall(x: &mut Run<'_, '_>, a: &UninstallEngine) -> Outcome {
    let m = Mac::of(x)?;
    let state = State::read(&m.engines);
    let job = m.job(&m.in_use().map_or_else(|| m.engines.join("none"), |s| s.dir));
    let now = observe(x, &m, &job);
    let steps = plan::remove(&job, m.uid, &m.user_home, now);
    if steps.is_empty() && !has_copies(&m.engines) {
        return Err(match &state.uninstalled {
            Some(gone) => words::already_uninstalled(&day(gone.at_ms), x.inv),
            None => words::not_installed(),
        });
    }
    let place = Place::of(x.io);
    let data = place.data.display().to_string();
    let (awake, mut kept) = if now.loaded {
        linux::engine_now(x)
    } else {
        (Vec::new(), Default::default())
    };
    kept.data.clone_from(&data);
    let fields = |did: &str| {
        json!({"deleteData": a.delete_data, "stops": awake, "did": did, "dryRun": a.dry_run,
        "steps": steps.iter().map(ToString::to_string).collect::<Vec<_>>()})
    };
    if a.dry_run {
        let lines = doze_containers_view::install::uninstall_preview(
            awake.len(),
            &kept,
            a.delete_data,
            doze_containers_view::Os::Mac,
            x.inv,
        );
        return Ok(install::done_lines(
            lines,
            crate::out::object(fields("uninstall")),
        ));
    }
    linux::agreed(x, a, &awake, &data)?;
    if now.loaded {
        super::mac::stop_all(x);
    }
    apply(x, &steps)?;
    let _ = std::fs::remove_dir_all(&m.engines);
    leave_note(x, &m.engines)?;
    if a.delete_data {
        for dir in [&place.data, &x.io.home.join("containers").join("logs")] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
    let mut said = words::removed(&data, a.delete_data, &others(&state, x), x.inv);
    if super::default::record_path(&x.io.home).exists() {
        said.push_str(&format!(
            "; /var/run/docker.sock still points at it: {}",
            x.inv.cmd("default --undo")
        ));
    }
    Ok(install::done(
        said,
        None,
        crate::out::object(fields("removed")),
    ))
}

/// The install record left holding only the note that the engine was uninstalled on purpose: when, and by which
/// front door.
fn leave_note(x: &Run<'_, '_>, engines: &std::path::Path) -> Result<(), Problem> {
    let by = if x.inv.standalone() { "dzc" } else { "doze" };
    let note = State {
        uninstalled: Some(set::Gone {
            at_ms: x.now_ms(),
            by: by.to_owned(),
        }),
        ..State::default()
    };
    note.write(engines)
        .map_err(|why| Problem::new(doze_containers_view::problem::codes::ENGINE_MACHINE, why))
}

/// The other front doors that installed the engine and still carry a set: they leave it uninstalled too.
fn others(state: &State, x: &Run<'_, '_>) -> Vec<String> {
    state
        .doors
        .iter()
        .filter(|d| d.program != x.inv.program() && d.set.join(set::MANIFEST).is_file())
        .map(|d| {
            if d.program == "dzc" {
                "doze-containers (dzc)".to_owned()
            } else {
                "Doze".to_owned()
            }
        })
        .collect()
}

/// Whether any engine copy (a folder) is under `engines`: the install record and its lock alone are none.
fn has_copies(engines: &std::path::Path) -> bool {
    std::fs::read_dir(engines).is_ok_and(|d| d.flatten().any(|e| e.path().is_dir()))
}

/// A day, as the note says it (`2026-12-11`).
pub(crate) fn day(ms: u64) -> String {
    doze_containers_client::uninstalled::day(ms)
}

/// `doctor`'s row for the launchd job on a Mac: loaded, its file the one its copy wants, a copy waiting. None when
/// nothing of it is installed: the engine's own row then says whether an engine answers, and its fix is `install`.
pub(crate) fn job_row(x: &Run<'_, '_>) -> Option<doze_containers_view::doctor::Check> {
    use doze_containers_view::activation::{Job, doctor_row};
    let job = match Mac::of(x) {
        Err(_) if !has_copies(&set::engines(&x.io.home)) => Job::Missing,
        Err(_) => Job::Stale,
        Ok(m) => match m.in_use() {
            None if !has_copies(&m.engines) => Job::Missing,
            None => Job::Stale,
            Some(used) => {
                let job = m.job(&used.dir);
                let now = observe(x, &m, &job);
                let waiting = State::read(&m.engines)
                    .pending
                    .and_then(|name| Set::read(&m.engines.join(name)).ok());
                match (
                    plan::install(&job, m.uid, &m.user_home, now).is_empty(),
                    waiting,
                ) {
                    (false, _) => Job::Stale,
                    (true, Some(w)) => Job::Waiting {
                        engine: used.said(),
                        waiting: w.said(),
                    },
                    (true, None) => Job::Installed {
                        engine: used.said(),
                    },
                }
            }
        },
    };
    (job != Job::Missing).then(|| doctor_row(&job, x.inv))
}
