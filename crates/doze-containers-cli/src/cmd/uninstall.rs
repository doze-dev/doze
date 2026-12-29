//! `uninstall [--delete-data] [--force] [--dry-run]` on Linux: the package removed by its manager, a script install
//! by its own uninstaller, in one privileged script. Containers that are awake end with the engine, so it asks
//! first (or `--force`); the data goes only when asked, with the word typed (or `-y --force`). `--dry-run` says
//! what would go and what would stay (the script is in the document).

use super::install::{done, done_lines, not_linux, present};
use super::install_plan::{self as plan, DATA, GROUP, PACKAGE, PREFIX, Present};
use super::{Run, default, of_doze, users};
use crate::args::UninstallEngine;
use crate::out::Outcome;
use crate::place::{self, Conn};
use doze_containers_client::control::{Answer, Op};
use doze_containers_view::install::{self as words, Kept};
use doze_containers_view::problem::{Problem, codes};
use doze_containers_view::{Line, Os, container, disk};
use serde_json::json;
use std::path::{Path, PathBuf};

pub(crate) fn uninstall(x: &mut Run<'_, '_>, a: &UninstallEngine) -> Outcome {
    if cfg!(target_os = "macos") {
        return super::mac::uninstall(x, a);
    }
    if !cfg!(target_os = "linux") {
        return Err(not_linux(x, "uninstall"));
    }
    let now = present(x);
    if now.none() && now.untold.is_none() {
        return Err(Problem::new(
            codes::NOTHING_TO_DO,
            format!(
                "Doze Containers is not installed here (no {PACKAGE} package, nothing in {})",
                plan::lib(PREFIX)
            ),
        ));
    }
    if let Some(stuck) = stuck(&now) {
        return Err(stuck);
    }
    // One engine serves everybody in its group, and each of their homes.
    let users = users::beside_me(x);
    let homes = may_go(x, &users, a.delete_data)?;
    let mut shared = if !users.others.is_empty() || users.untold.is_some() {
        words::others_use_it(&users.others, users.untold.as_deref())
    } else {
        Vec::new()
    };
    if a.delete_data {
        shared.extend(projects_left(x));
    }
    let (awake, mut kept) = engine_now(x);
    kept.leads = leads(&x.io.host.system_file(DATA));
    let known = users.others.iter().map(String::as_str);
    let me = super::install::person(x);
    // Where the lists fail, the yes was given all the same.
    let told = users.untold.is_none();
    let joined = told.then(|| users::guard(known.chain(me.as_deref())));
    let script = joined.unwrap_or_default()
        + &crate::copies::guard(&homes.iter().map(PathBuf::as_path).collect::<Vec<_>>())
        + &script(x, &now, a.delete_data);
    let fields = |did: &str| {
        json!({"package": now.package.as_ref().map(|(pm, v)| json!({"manager": pm.name(), "version": v})),
            "script": now.script.is_some(), "deleteData": a.delete_data, "stops": awake, "did": did,
            "usedBy": users.others, "dryRun": a.dry_run, "rootScript": a.dry_run.then_some(script.as_str())})
    };
    if a.dry_run {
        let mut lines = shared;
        lines.extend(words::uninstall_preview(
            awake.len(),
            &kept,
            a.delete_data,
            Os::here(),
            x.inv,
        ));
        return Ok(done_lines(lines, crate::out::object(fields("uninstall"))));
    }
    agreed(x, a, (&awake, &shared), &kept)?;
    // Nothing is copied from here on; a home that is not there is not made for that.
    let _held =
        x.io.home
            .is_dir()
            .then(|| doze_os::copying::leave(&x.io.home));
    x.io.host.privileged("remove Doze Containers", &script)?;
    let mut said = removed(x, &kept, a.delete_data);
    if default::record_path(&x.io.home).exists() {
        said.push_str(&format!(
            "; /var/run/docker.sock still points at it: {}",
            x.inv.cmd("default --undo")
        ));
    }
    Ok(done(said, None, crate::out::object(fields("removed"))))
}

/// The doze homes that use the engine, when it may go now: no copy of any of them is under way, and the data, when it is to be
/// deleted, is nobody else's.
fn may_go(
    x: &Run<'_, '_>,
    users: &users::Users,
    delete_data: bool,
) -> Result<Vec<PathBuf>, Problem> {
    let homes: Vec<PathBuf> = users.homes.iter().chain([&x.io.home]).cloned().collect();
    homes.iter().try_for_each(|h| crate::copies::done(h))?;
    let dzc = super::leaving::own_dzc(x).filter(|_| delete_data);
    if delete_data && users.any() || dzc.is_some() {
        let others = users.others.iter().cloned();
        let all: Vec<String> = others.chain(users.homes_said()).chain(dzc).collect();
        let why = users.untold.as_deref();
        return Err(words::not_yours_alone(&all, why, x.inv));
    }
    if delete_data {
        not_of_doze(x, None)?;
    }
    Ok(homes)
}

/// `dzc` deletes no data that Doze uses. `door` is as [`of_doze::uses`] takes it.
pub(super) fn not_of_doze(x: &Run<'_, '_>, door: Option<&Path>) -> Result<(), Problem> {
    if !x.inv.standalone() {
        return Ok(());
    }
    let Some(who) = of_doze::uses(x, door) else {
        return Ok(());
    };
    let other = (!of_doze::own_home(x)).then(|| doze_os::fs::shown(&x.io.home));
    Err(words::data_of_doze(&who, other.as_deref(), x.inv))
}

/// What `dzc` says before it deletes the data of projects whose Doze is not here any more.
pub(super) fn projects_left(x: &Run<'_, '_>) -> Vec<Line> {
    let left = x.inv.standalone() && users::may_have_projects(&x.io.home);
    left.then(|| words::projects_left(&doze_os::fs::shown(&x.io.home)))
        .into_iter()
        .collect()
}

/// What went, and where the data is that stays.
fn removed(x: &Run<'_, '_>, kept: &Kept, delete_data: bool) -> String {
    match kept.still_there() {
        Some(still) if delete_data => {
            format!("removed Doze Containers and the {GROUP} group; {still}")
        }
        None if delete_data => {
            format!("removed Doze Containers; its data and the {GROUP} group are gone")
        }
        _ => format!(
            "removed Doze Containers; its data stays in {DATA} ({} removes it)",
            x.inv.cmd("uninstall --delete-data")
        ),
    }
}

/// Where `data` leads, when it is a link.
pub(super) fn leads(data: &Path) -> Option<String> {
    let to = std::fs::read_link(data).ok()?;
    let to = data.parent().map_or(to.clone(), |dir| dir.join(&to));
    Some(
        std::fs::canonicalize(&to)
            .unwrap_or(to)
            .display()
            .to_string(),
    )
}

/// Why doze cannot remove the engine that is here: it has no uninstaller beside it, or its package cannot be told.
pub(super) fn stuck(now: &Present) -> Option<Problem> {
    if let Some(why) = &now.untold {
        return Some(
            Problem::new(
                codes::ENGINE_MACHINE,
                format!("whether the engine's package is installed cannot be told: {why}"),
            )
            .fix("put that right, and run it again"),
        );
    }
    (now.script.is_some() && !now.uninstaller).then(|| {
        Problem::new(
            codes::ENGINE_MACHINE,
            format!(
                "the engine in {} was installed without its uninstaller (a development install)",
                plan::lib(PREFIX)
            ),
        )
        .note("an engine tarball's own doze-containers/uninstall.sh removes it")
        .fix("sudo sh doze-containers/uninstall.sh   (from the tarball it came from, or any release's)")
    })
}

/// Root's script that removes what is `now` here, and the data when asked.
pub(super) fn script(x: &Run<'_, '_>, now: &Present, delete_data: bool) -> String {
    plan::uninstall_script(
        now,
        delete_data,
        &plan::At::of(|p| x.io.host.system_file(p)),
    )
}

/// The two questions: stopping the containers that are awake, then deleting the data. `Ok` when both are answered
/// yes (or not needed). `shared` says who else uses the engine: it is always said, whatever flags leave the question out.
pub(super) fn agreed(
    x: &mut Run<'_, '_>,
    a: &UninstallEngine,
    (awake, shared): (&[String], &[Line]),
    kept: &Kept,
) -> Result<(), Problem> {
    // A plain yes is the person's word for their own containers, not for other people's.
    if !shared.is_empty() && !a.force && x.mode.yes {
        return Err(words::others_need_force(shared, x.inv));
    }
    if a.force && !shared.is_empty() {
        let said = x.mode.err().block(shared);
        let _ = write!(x.io.err, "{said}");
    }
    if !(awake.is_empty() && shared.is_empty() || a.force || x.mode.yes) {
        let (stops, question) = words::stop_ask(awake);
        let mut lines = shared.to_vec();
        lines.extend(stops.into_iter().filter(|_| !awake.is_empty()));
        match x.confirm(&lines, &question) {
            Some(true) => {}
            Some(false) => return Err(Problem::declined("nothing removed")),
            None if !shared.is_empty() => return Err(words::others_need_force(shared, x.inv)),
            None => return Err(words::containers_awake(awake.len(), x.inv)),
        }
    }
    if !a.delete_data || (x.mode.yes && a.force) {
        return Ok(());
    }
    let (lines, question) = words::delete_ask(kept);
    match x.typed(&lines, &question, words::DELETE_WORD) {
        Some(true) => Ok(()),
        Some(false) => Err(Problem::declined("nothing removed")),
        None => Err(words::delete_needs_typing(x.inv)),
    }
}

/// The containers awake now, by name, and what the data holds; nothing when no engine answers. Asked even when no
/// daemon runs (the socket then starts one, which the uninstall stops a moment later): on Linux the agent keeps
/// containers running after an idle daemon exits, so no daemon does not mean no containers.
pub(super) fn engine_now(x: &Run<'_, '_>) -> (Vec<String>, Kept) {
    let place = place::of(x.io);
    let mut kept = Kept {
        data: DATA.to_owned(),
        ..Kept::default()
    };
    let Ok(mut conn) = Conn::open_as(x, &place, "cli") else {
        return (Vec::new(), kept);
    };
    let awake = conn
        .containers()
        .map(|cs| {
            cs.into_iter()
                .filter(container::is_awake)
                .map(|c| c.name.clone())
                .collect()
        })
        .unwrap_or_default();
    kept.bytes = conn.disk().ok().map(|d| disk::total(&d));
    kept.images = match conn.try_call(Op::ImageList) {
        Ok(Answer::Images(i)) => Some(i.len()),
        _ => None,
    };
    kept.volumes = match conn.try_call(Op::VolumeList) {
        Ok(Answer::Volumes(v)) => Some(v.len()),
        _ => None,
    };
    (awake, kept)
}
