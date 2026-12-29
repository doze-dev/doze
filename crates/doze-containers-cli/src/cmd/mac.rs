//! `install`, `install --previous` (one step back), `install --dry-run` (the plan and the plist, nothing changed) and
//! `uninstall` on a Mac: the engine as a per-user launchd job, run from a versioned copy under
//! `<home>/containers/engine/`. The same code behind `dzc install` and `doze containers install`, so either front door
//! installs the
//! one engine of this home and adopts the one the other installed.
//!
//! - The newer set provides the engine (`engine_set::adopt`); the copy in use and the one before stay.
//! - A newer engine is switched to only when no container runs: the engine is asked to stop and exit, and refuses
//!   while containers run; the copy then waits (`pending`) and the next `install` or `stop` switches.
//! - launchd is asked only through `launchctl` (`Host::output`), the job's file and links are written here; a
//!   test's host answers for launchd and its home is a temporary folder.

use super::engine_set::{self as set, Adopt, Set, State, Why};
use super::launchd_plan::{self as plan, File, Link, Machine, Step};
use super::{Run, install, uninstall as linux};
use crate::args::{InstallEngine, UninstallEngine};
use crate::out::{Done, Outcome};
use crate::place::{self, Conn};
use doze_containers_client::control::Op;
use doze_containers_client::launchd::{Job, agent_file, domain};
use doze_containers_client::{ErrorCode, dirs};
use doze_containers_view::activation::{self as words, Kept};
use doze_containers_view::install as leaving;
use doze_containers_view::problem::codes;
use doze_containers_view::{Line, Problem};
use doze_order::Order as _;
use serde_json::json;
use std::path::{Path, PathBuf};

/// This home's engine on this Mac: who the user is and where everything goes.
pub(crate) struct Mac {
    pub uid: u32,
    pub user_home: PathBuf,
    pub home: PathBuf,
    pub tmp: PathBuf,
    pub engines: PathBuf,
}

impl Mac {
    pub(crate) fn of(x: &Run<'_, '_>) -> Result<Mac, Problem> {
        let uid = install::ask(x, "id", &["-u"])
            .and_then(|u| u.parse().ok())
            .ok_or_else(|| machine("this user's id could not be read (`id -u`)"))?;
        let user_home = x
            .person_home()
            .map(PathBuf::from)
            .ok_or_else(|| machine("HOME is not set"))?;
        let tmp =
            x.io.var("TMPDIR")
                .map_or_else(std::env::temp_dir, PathBuf::from);
        Ok(Mac {
            uid,
            user_home,
            engines: set::engines(&x.io.home),
            home: x.io.home.clone(),
            tmp,
        })
    }

    pub(crate) fn job(&self, copy: &Path) -> Job {
        Job::engine(&self.home, &self.user_home, &self.tmp, copy)
    }

    /// The copy the installed job runs, read from its plist (the program's folder).
    pub(crate) fn in_use(&self) -> Option<Set> {
        let label = self.job(Path::new("/")).label;
        let text = std::fs::read_to_string(agent_file(&self.user_home, &label)).ok()?;
        let program = program_of(&text)?;
        Set::read(program.parent()?).ok()
    }
}

pub(super) fn machine(why: &str) -> Problem {
    Problem::new(codes::ENGINE_MACHINE, why.to_owned())
}

/// The first `<string>` of `ProgramArguments` in a plist this module wrote: the daemon's path.
pub(crate) fn program_of(plist: &str) -> Option<PathBuf> {
    let (_, rest) = plist.split_once("<key>ProgramArguments</key>")?;
    let (_, rest) = rest.split_once("<string>")?;
    let (text, _) = rest.split_once("</string>")?;
    let text = text
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    Some(PathBuf::from(text))
}

/// What the machine has of `job`, as the plans need it.
pub(crate) fn observe(x: &Run<'_, '_>, m: &Mac, job: &Job) -> Machine {
    let file = match std::fs::read_to_string(agent_file(&m.user_home, &job.label)) {
        Ok(text) if text == job.plist() => File::Same,
        Ok(_) => File::Different,
        Err(_) => File::Absent,
    };
    let target = format!("{}/{}", domain(m.uid), job.label);
    let loaded = install::ask(x, "launchctl", &["print", &target]).is_some();
    let link = job.docker_link();
    let docker_link = match std::fs::read_link(&link) {
        Ok(to) if to == Path::new(dirs::CONTROL_SOCKET) => Link::Right,
        _ if std::fs::symlink_metadata(&link).is_ok() => Link::Other,
        _ => Link::Absent,
    };
    Machine {
        file,
        loaded,
        run_dir: job.run_dir().is_dir(),
        docker_link,
        socket: std::fs::symlink_metadata(&job.socket).is_ok(),
    }
}

/// Carries `steps` out, in order; the first that fails stops it, in words.
pub(crate) fn apply(x: &Run<'_, '_>, steps: &[Step]) -> Result<(), Problem> {
    for step in steps {
        let failed = |why: String| machine(&format!("`{step}` failed: {why}"));
        match step {
            Step::MakeDir(path) => {
                doze_os::fs::create_private(path).map_err(|e| failed(e.to_string()))?
            }
            Step::WriteFile { path, contents } => write_whole(path, contents).map_err(failed)?,
            Step::Link { link, target } => {
                std::os::unix::fs::symlink(target, link).map_err(|e| failed(e.to_string()))?;
            }
            Step::Remove(path) => match std::fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(failed(e.to_string()));
                }
                _ => {}
            },
            Step::Bootout { target } => bootout(x, target).map_err(failed)?,
            Step::Bootstrap {
                domain,
                plist,
                socket,
            } => {
                let plist = plist.display().to_string();
                launchctl(x, &["bootstrap", domain, &plist]).map_err(failed)?;
                waited(|| std::fs::symlink_metadata(socket).is_ok()).map_err(|()| {
                    failed(format!(
                        "launchd made no socket at {} within 5 s",
                        socket.display()
                    ))
                })?;
            }
        }
    }
    Ok(())
}

fn write_whole(path: &Path, contents: &str) -> Result<(), String> {
    let dir = path.parent().ok_or("no folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!(
        ".{}.new",
        path.file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default()
    ));
    std::fs::write(&tmp, contents)
        .and_then(|()| std::fs::rename(&tmp, path))
        .map_err(|e| e.to_string())
}

/// `launchctl bootout`, and then until launchd has let go of the job: launchctl answers before it has (a bootstrap
/// of the same label straight after fails, seen on a Mac 2026-12-08). A job that is already gone (`3`, no such
/// process) is what was wanted.
fn bootout(x: &Run<'_, '_>, target: &str) -> Result<(), String> {
    match launchctl(x, &["bootout", target]) {
        Err(why) if !why.starts_with("launchctl exited 3:") => return Err(why),
        _ => {}
    }
    waited(|| install::ask(x, "launchctl", &["print", target]).is_none())
        .map_err(|()| format!("launchd still holds {target} 5 s after it was booted out"))
}

/// Waits up to 5 s for `done`, looking every 20 ms.
fn waited(done: impl Fn() -> bool) -> Result<(), ()> {
    for _ in 0..250 {
        if done() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    if done() { Ok(()) } else { Err(()) }
}

fn launchctl(x: &Run<'_, '_>, args: &[&str]) -> Result<(), String> {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    match x.io.host.output(Path::new("launchctl"), &args) {
        Ok((0, _)) => Ok(()),
        Ok((code, out)) => Err(format!(
            "launchctl exited {code}: {}",
            String::from_utf8_lossy(&out).trim()
        )),
        Err(e) => Err(format!("launchctl: {e}")),
    }
}

/// Whether the engine may be changed now: it is asked to stop and exit, which it refuses while containers run.
/// `Err(n)`: `n` containers run. An engine that does not answer is idle.
pub(crate) fn quiesce_now(x: &Run<'_, '_>) -> Result<(), usize> {
    let place = place::of(x.io);
    let Ok(mut conn) = Conn::open_as(x, &place, "cli") else {
        return Ok(());
    };
    match conn.try_call(Op::EngineStop {
        force: false,
        exit: true,
    }) {
        Err(f) if f.code == ErrorCode::Conflict => Err(conn
            .containers()
            .map(|cs| {
                cs.iter()
                    .filter(|c| doze_containers_view::container::is_awake(c))
                    .count()
            })
            .unwrap_or(1)
            .max(1)),
        _ => Ok(()),
    }
}

/// Stops every container and the engine, which then exits: before its job is removed.
pub(crate) fn stop_all(x: &Run<'_, '_>) {
    let place = place::of(x.io);
    if let Ok(mut conn) = Conn::open_as(x, &place, "cli") {
        let _ = conn.try_call(Op::EngineStop {
            force: true,
            exit: true,
        });
    }
}

/// Points the job at `copy`, with whatever the machine needs for it.
fn point(x: &Run<'_, '_>, m: &Mac, copy: &Path) -> Result<bool, Problem> {
    let job = m.job(copy);
    let steps = plan::install(&job, m.uid, &m.user_home, observe(x, m, &job));
    apply(x, &steps)?;
    Ok(!steps.is_empty())
}

/// An engine that answers on the job's socket while no job is loaded was started by hand.
fn hand_started(x: &Run<'_, '_>, m: &Mac, job: &Job) -> Result<(), Problem> {
    let now = observe(x, m, job);
    if !now.loaded && std::os::unix::net::UnixStream::connect(&job.socket).is_ok() {
        return Err(words::started_by_hand(
            &job.socket.display().to_string(),
            x.inv,
        ));
    }
    Ok(())
}

/// How long another install of this home is waited for: it copies the engine's files and starts it.
const INSTALLS_WITHIN: std::time::Duration = std::time::Duration::from_secs(120);

/// Holds the installs of this home off each other (the app at its start and a command typed at the same moment).
pub(super) fn lock(engines: &Path) -> Result<doze_os::fs::Lock, Problem> {
    doze_os::fs::create_private(engines).map_err(|e| {
        doze_containers_view::context::unwritable(&engines.display().to_string(), &e.to_string())
    })?;
    doze_os::fs::lock_within(&engines.join(".install.lock"), INSTALLS_WITHIN)
        .map_err(|e| machine(&format!("{}: {e}", engines.display())))
}

/// The set this program carries (or `--from DIR`).
pub(super) fn own_set(x: &Run<'_, '_>, a: &InstallEngine) -> Result<Set, Problem> {
    let dir = match &a.from {
        Some(dir) => dir.clone(),
        None => super::doctor::set_dirs(x)
            .into_iter()
            .find(|d| d.join(set::MANIFEST).is_file())
            .ok_or_else(|| words::no_set(x.inv))?,
    };
    let dir = dir.canonicalize().unwrap_or(dir);
    Set::read(&dir).map_err(|why| words::bad_set(&why))
}

fn kept_word(why: Why) -> Kept {
    match why {
        Why::NewerThere => Kept::NewerThere,
        Why::SameVersion => Kept::SameVersion,
        Why::DirtyOverClean => Kept::DirtyOverClean,
        Why::Unknown => Kept::Unknown,
    }
}

pub(crate) fn install(x: &mut Run<'_, '_>, a: &InstallEngine) -> Outcome {
    let m = Mac::of(x)?;
    // A dry run only looks: it makes no lock file, and waits for no install.
    let held = (!a.dry_run).then(|| lock(&m.engines)).transpose()?;
    let mut state = State::read(&m.engines);
    let in_use = m.in_use();
    if a.previous {
        return previous(x, &m, &mut state, in_use.as_ref(), a.dry_run);
    }
    let own = own_set(x, a)?;
    let decided = adopt_now(&own, in_use.as_ref(), &state);
    if a.dry_run {
        return dry_run(x, &m, &own, in_use.as_ref(), decided);
    }
    let said = match (decided, in_use.as_ref()) {
        (Adopt::Fresh | Adopt::Newer, _) => put(x, &m, &own, in_use.as_ref(), &mut state)?,
        (Adopt::Already, Some(used)) => words::already(&used.said(), point(x, &m, &used.dir)?),
        (Adopt::Keep(why), Some(used)) => {
            let repaired = point(x, &m, &used.dir)?;
            let mut said = words::kept(kept_word(why), &own.said(), &used.said());
            if repaired {
                said.push_str("; its launchd job was put right");
            }
            said
        }
        (Adopt::Already | Adopt::Keep(_), None) => put(x, &m, &own, None, &mut state)?,
    };
    if a.from.is_none() {
        state.door(x.inv.program(), &own.dir);
    }
    // Installed again: the note that it was uninstalled on purpose goes.
    state.uninstalled = None;
    state.write(&m.engines).map_err(|why| machine(&why))?;
    let mut fields = json!({"engine": own.manifest.engine, "name": own.name(), "decided": decided.word(),
        "inUse": state.in_use, "previous": state.previous, "pending": state.pending});
    let mut lines = vec![Line::new().good("✓").text(format!("  {said}"))];
    // The engine is in: nobody waits for it while a person reads a question.
    drop(held);
    let problem = names(x, &mut lines, &mut fields);
    Ok(Done {
        problem,
        ..install::done_lines(lines, fields)
    })
}

/// `install`'s last step: `.doze` names, offered when they are not set up. The engine is in whatever comes of it.
#[cfg(target_os = "macos")]
fn names(
    x: &mut Run<'_, '_>,
    lines: &mut Vec<Line>,
    fields: &mut serde_json::Value,
) -> Option<Problem> {
    let went = super::mac_names::turn_on(x);
    if let Some(f) = fields.as_object_mut() {
        f.insert("names".to_owned(), went.word().into());
    }
    lines.extend(went.lines(x));
    went.problem(x)
}

#[cfg(not(target_os = "macos"))]
fn names(_: &mut Run<'_, '_>, _: &mut Vec<Line>, _: &mut serde_json::Value) -> Option<Problem> {
    None
}

/// Which way: a copy waiting for the engine to be idle is this set's, so it is installed now if it can be.
fn adopt_now(own: &Set, in_use: Option<&Set>, state: &State) -> Adopt {
    let decided = set::adopt(own, in_use);
    if state.pending.as_deref() == Some(own.name().as_str()) && decided != Adopt::Already {
        return Adopt::Newer;
    }
    decided
}

/// Copies `own` in and points the job at it, now if the engine is idle, else when it next is.
pub(super) fn put(
    x: &Run<'_, '_>,
    m: &Mac,
    own: &Set,
    in_use: Option<&Set>,
    state: &mut State,
) -> Result<String, Problem> {
    let copy = set::copy(own, &m.engines).map_err(|why| words::bad_set(&why))?;
    clear_quarantine(x, &copy);
    let name = own.name();
    let job = m.job(&copy);
    hand_started(x, m, &job)?;
    if in_use.is_some()
        && let Err(running) = quiesce_now(x)
    {
        state.pending = Some(name);
        return Ok(words::pending(&own.said(), running, x.inv));
    }
    point(x, m, &copy)?;
    state.switched(&name);
    keep_two(m, state);
    Ok(match in_use {
        Some(was) => words::switched(&own.said(), &was.said(), x.inv),
        None => words::installed(&own.said(), x.inv),
    })
}

/// The copy in use, the one before it, and one waiting; nothing else.
pub(crate) fn keep_two(m: &Mac, state: &State) {
    let keep: Vec<&str> = [&state.in_use, &state.previous, &state.pending]
        .into_iter()
        .filter_map(|n| n.as_deref())
        .collect();
    set::prune(&m.engines, &keep);
}

/// A copy of an app opened from a downloaded disk image carries the download's quarantine mark; launchd's start of
/// a bare program with it would be assessed again. The copies were checked against the manifest first.
fn clear_quarantine(x: &Run<'_, '_>, copy: &Path) {
    let dir = copy.display().to_string();
    let _ = install::ask(x, "xattr", &["-dr", "com.apple.quarantine", &dir]);
}

/// After `stop`: a copy that waited for the engine to be idle is switched to now. Says what it did, if anything.
pub(crate) fn settle(x: &Run<'_, '_>) -> Option<String> {
    let m = Mac::of(x).ok()?;
    let _held = lock(&m.engines).ok()?;
    let mut state = State::read(&m.engines);
    let waiting = state.pending.clone()?;
    let copy = Set::read(&m.engines.join(&waiting)).ok()?;
    let was = m.in_use();
    point(x, &m, &copy.dir).ok()?;
    state.switched(&waiting);
    keep_two(&m, &state);
    state.write(&m.engines).ok()?;
    Some(match was {
        Some(was) => words::switched(&copy.said(), &was.said(), x.inv),
        None => words::installed(&copy.said(), x.inv),
    })
}

/// Before a command: a job this home installed that no longer matches its copy is put right (a file edited, the
/// docker link gone). Only files are looked at, so a command pays no process for it.
pub(crate) fn repair(x: &Run<'_, '_>) -> Option<String> {
    let engines = set::engines(&x.io.home);
    let name = State::read(&engines).in_use?;
    let copy = Set::read(&engines.join(&name)).ok()?;
    let m = Mac::of(x).ok()?;
    let job = m.job(&copy.dir);
    let plist = std::fs::read_to_string(agent_file(&m.user_home, &job.label)).ok();
    let link_right =
        std::fs::read_link(job.docker_link()).is_ok_and(|t| t == Path::new(dirs::CONTROL_SOCKET));
    if plist.as_deref() == Some(job.plist().as_str()) && link_right {
        return None;
    }
    let _held = lock(&m.engines).ok()?;
    point(x, &m, &copy.dir)
        .ok()?
        .then(|| words::repaired(&copy.said()))
}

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
    #[cfg(target_os = "macos")]
    shown.extend(super::mac_names::would(x));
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
    let fields = json!({"engine": own.manifest.engine, "name": own.name(), "decided": decided.word(),
        "dryRun": true});
    Ok(install::done(said, Some(shown.join("\n")), fields))
}

/// `uninstall` on a Mac: the containers that run are stopped (asked first), the job goes from launchd and its file
/// with it, the Docker link, and the engine's copies; the data stays unless `--delete-data`. The install record is
/// left holding only the note that it was uninstalled on purpose, so nothing sets it up again by itself (the app's
/// start, `dzc`'s first run) until `install`. Twice is the same as once: the second says so and keeps the first's day.
pub(crate) fn uninstall(x: &mut Run<'_, '_>, a: &UninstallEngine) -> Outcome {
    let here = here(x)?;
    let (state, steps) = (&here.state, &here.steps);
    #[cfg(target_os = "macos")]
    let names = super::mac_names::going(x);
    if here.nothing() {
        #[cfg(target_os = "macos")]
        if let Some(done) = super::mac_names::alone(x, &names, a.dry_run) {
            return done;
        }
        return Err(match &state.uninstalled {
            Some(gone) => words::already_uninstalled(&day(gone.at_ms), x.inv),
            None => words::not_installed(),
        });
    }
    if let Some(stuck) = here.behind_a_link() {
        return Err(stuck);
    }
    let place = place::of(x.io);
    crate::copies::done(&x.io.home)?;
    if a.delete_data {
        no_disk_in(&place.data)?;
    }
    let (awake, mut kept) = if here.loaded() {
        linux::engine_now(x)
    } else {
        (Vec::new(), Default::default())
    };
    kept.data = place.data.display().to_string();
    kept.leads = linux::leads(&place.data);
    // A record that does not read is not "nobody".
    let (others, untold) = (here.others(x), here.untold());
    let shared = untold.as_deref().map(leaving::users_untold);
    let mut shared = shared.unwrap_or_default();
    if a.delete_data {
        here.may_delete(&others, untold.as_deref(), x)?;
        shared.extend(linux::projects_left(x));
    }
    let fields = |did: &str| {
        json!({"deleteData": a.delete_data, "stops": awake, "did": did, "dryRun": a.dry_run,
        "steps": steps.iter().map(ToString::to_string).collect::<Vec<_>>()})
    };
    if a.dry_run {
        #[cfg_attr(not(target_os = "macos"), allow(unused_mut))] // WHY: names are a Mac's
        let mut lines = shared;
        lines.extend(leaving::uninstall_preview(
            awake.len(),
            &kept,
            a.delete_data,
            doze_containers_view::Os::Mac,
            x.inv,
        ));
        // Above "nothing removed", the preview's last line.
        #[cfg(target_os = "macos")]
        if let Some(line) = names.would(x) {
            lines.insert(lines.len().saturating_sub(1), line);
        }
        return Ok(install::done_lines(
            lines,
            crate::out::object(fields("uninstall")),
        ));
    }
    linux::agreed(x, a, (&awake, &shared), &kept)?;
    let theirs = go(x, &here, a.delete_data.then_some(&*place.data))?;
    let said = removed(x, &kept, a.delete_data, &others) + &stays(&theirs);
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))] // WHY: names are a Mac's
    let mut lines = vec![Line::new().good("✓").text(format!("  {said}"))];
    #[cfg(target_os = "macos")]
    lines.extend(names.go(x));
    Ok(install::done_lines(
        lines,
        crate::out::object(fields("removed")),
    ))
}

/// Takes the engine off, and deletes `data` when it goes too. Given back: what is somebody else's, which stays.
fn go(x: &Run<'_, '_>, here: &Installed, data: Option<&Path>) -> Result<Vec<PathBuf>, Problem> {
    // The question may have waited: nothing is copied from here on.
    let home = &x.io.home;
    let _held =
        doze_os::copying::leave(home).map_err(|e| machine(&format!("{}: {e}", home.display())))?;
    crate::copies::done(home)?;
    let mut theirs = here.take_off(x)?;
    if let Some(data) = data {
        theirs.extend(delete_data(x, data)?);
    }
    Ok(theirs)
}

/// Of a link only the link goes, whatever is mounted where it leads.
fn no_disk_in(data: &Path) -> Result<(), Problem> {
    if std::fs::symlink_metadata(data).is_ok_and(|m| m.is_symlink()) {
        return Ok(());
    }
    doze_os::fs::no_disk_in(data).map_err(|e| {
        machine(&format!("nothing was removed: {}: {e}", data.display()))
            .fix("unmount it first, or leave --delete-data out")
    })
}

/// Names what somebody else put beside the engine's files.
fn stays(theirs: &[PathBuf]) -> String {
    let theirs: Vec<String> = theirs.iter().map(|p| p.display().to_string()).collect();
    if theirs.is_empty() {
        return String::new();
    }
    format!("; {} stays: doze did not write it", theirs.join(", "))
}

/// Deletes the engine's data, and its own log. Given back: what somebody else put beside the log, which stays.
fn delete_data(x: &Run<'_, '_>, data: &Path) -> Result<Vec<PathBuf>, Problem> {
    let failed = |at: &Path, e: &std::io::Error| {
        machine(&format!(
            "the engine is gone, its data is not: {}: {e}",
            at.display()
        ))
    };
    let theirs = crate::engine_data::delete(data).map_err(|(at, e)| failed(&at, &e))?;
    let logs = x.io.home.join("containers").join("logs");
    let went = doze_os::fs::remove(&logs, &|at| crate::leaving::whose_log(&logs, at));
    match went.left.first() {
        Some((at, e)) => Err(failed(at, e)),
        None => Ok([theirs, went.theirs].concat()),
    }
}

/// What of the engine is on this Mac, and the steps that take it off.
pub(super) struct Installed {
    m: Mac,
    state: State,
    now: Machine,
    steps: Vec<Step>,
}

/// Looks at the engine's job, files and copies. Nothing is changed.
pub(super) fn here(x: &Run<'_, '_>) -> Result<Installed, Problem> {
    let m = Mac::of(x)?;
    let state = State::read(&m.engines);
    let job = m.job(&m.in_use().map_or_else(|| m.engines.join("none"), |s| s.dir));
    let now = observe(x, &m, &job);
    let steps = plan::remove(&job, m.uid, &m.user_home, now);
    Ok(Installed {
        m,
        state,
        now,
        steps,
    })
}

impl Installed {
    /// Nothing of it is here (the note that it was uninstalled alone is nothing).
    pub(super) fn nothing(&self) -> bool {
        self.steps.is_empty() && !has_copies(&self.m.engines)
    }

    /// The socket of an engine that somebody started by hand: its daemon runs, and launchd has no job of it.
    pub(super) fn by_hand(&self, socket: &Path) -> Option<String> {
        let runs = !self.now.loaded && doze_containers_client::daemon_runs(socket);
        runs.then(|| socket.display().to_string())
    }

    /// Why its copies cannot be deleted: their folder is a link.
    pub(super) fn behind_a_link(&self) -> Option<Problem> {
        let at = &self.m.engines;
        let to = std::fs::read_link(at).ok()?;
        let to = at.parent().map_or(to.clone(), |up| up.join(&to));
        // Somebody may keep more than the engine there.
        let doze_wrote = |p: &PathBuf| {
            let of = doze_os::fs::sort(p, &|p| set::whose(&to, p));
            !of.doze.is_empty()
        };
        let all = std::fs::read_dir(&to).into_iter().flatten().flatten();
        let mut its: Vec<PathBuf> = all.map(|e| e.path()).filter(doze_wrote).collect();
        its.order();
        let its: Vec<String> = its.iter().map(|p| p.display().to_string()).collect();
        Some(doze_containers_view::activation::copies_behind_a_link(
            &at.display().to_string(),
            &to.display().to_string(),
            &its,
        ))
    }

    /// Whether launchd has its job, so the engine can be asked.
    pub(super) fn loaded(&self) -> bool {
        self.now.loaded
    }

    /// The images and volumes are those of doze and of a `dzc` alike: neither deletes them while the other is there.
    fn may_delete(
        &self,
        others: &[String],
        untold: Option<&str>,
        x: &Run<'_, '_>,
    ) -> Result<(), Problem> {
        if let Some(why) = untold {
            return Err(leaving::data_untold(why, x.inv));
        }
        if x.inv.standalone() {
            let doze = self.state.doors.iter().find(|d| d.program == "doze");
            let set = doze.map(|d| &*d.set);
            return linux::not_of_doze(x, set.filter(|set| set.join(set::MANIFEST).is_file()));
        }
        match others {
            [] => Ok(()),
            _ => Err(leaving::data_of_others(others, x.inv)),
        }
    }

    /// The other programs that use it: they are left without it too. `dzc` is looked for itself, for the record names it
    /// only when it installed an engine, and with a folder that Homebrew removes at an upgrade.
    pub(super) fn others(&self, x: &Run<'_, '_>) -> Vec<String> {
        let dzc = super::leaving::own_dzc(x);
        let known = |d: &&set::Door| d.program == "dzc" && dzc.is_some();
        let doors = self.state.doors.iter().filter(|d| !known(d));
        let here = doors
            .filter(|d| d.program != x.inv.program() && d.set.join(set::MANIFEST).is_file())
            .map(|d| match d.program.as_str() {
                "dzc" => "doze-containers (dzc)".to_owned(),
                _ => "Doze".to_owned(),
            });
        here.chain(dzc.clone()).collect()
    }

    /// Why it cannot be told who else installed it: its record is there and does not read.
    pub(super) fn untold(&self) -> Option<String> {
        State::unread(&self.m.engines)
    }

    /// The engine off this Mac: its containers stopped, its job, files and copies gone, and the note left that it went on
    /// purpose. Its data stays, and so does what somebody else put beside its copies, which is given back.
    pub(super) fn take_off(&self, x: &Run<'_, '_>) -> Result<Vec<PathBuf>, Problem> {
        if let Some(stuck) = self.behind_a_link() {
            return Err(stuck);
        }
        if self.now.loaded {
            stop_all(x);
        }
        apply(x, &self.steps)?;
        let went = doze_os::fs::remove(&self.m.engines, &|at| set::whose(&self.m.engines, at));
        leave_note(x, &self.m.engines)?;
        if let Some((at, e)) = went.left.first() {
            return Err(machine(&format!("{}: {e}", at.display())));
        }
        Ok(went.theirs)
    }
}

/// What `uninstall` says when it is done, with the machine's Docker socket when that still points here.
fn removed(x: &Run<'_, '_>, kept: &leaving::Kept, deleted: bool, others: &[String]) -> String {
    let mut said = words::removed(kept, deleted, others, x.inv);
    if super::default::record_path(&x.io.home).exists() {
        said.push_str(&format!(
            "; /var/run/docker.sock still points at it: {}",
            x.inv.cmd("default --undo")
        ));
    }
    said
}

/// The install record left holding only the note that the engine was uninstalled on purpose: when, and by which
/// front door.
fn leave_note(x: &Run<'_, '_>, engines: &Path) -> Result<(), Problem> {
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

/// Whether any engine copy (a folder) is under `engines`: the install record and its lock alone are none, and so is a folder
/// with nothing of doze's in it.
fn has_copies(engines: &Path) -> bool {
    let is_copy = |at: &Path| {
        let of = doze_os::fs::sort(at, &|at| set::whose(engines, at));
        at.is_dir() && !of.doze.is_empty()
    };
    std::fs::read_dir(engines).is_ok_and(|d| d.flatten().any(|e| is_copy(&e.path())))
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

#[cfg(all(test, target_os = "macos"))]
#[path = "mac_tests.rs"]
mod tests;
