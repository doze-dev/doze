//! What of doze is on this computer now. The look only reads, and it is made again after the steps: what is still there
//! is what did not go.

use super::app;
use super::files::{self, Files, Keep};
use super::programs::{self, Program};
use crate::cmd::{containers, down};
use crate::ctx::Ctx;
use crate::machine;
use doze_containers_cli::leaving as engine;
use doze_doctor::leaving::{self, Link};
use doze_doctor::{Machine, others};
use doze_projects::StackKey;
use std::path::{Path, PathBuf};

/// A project whose daemon runs, or whose daemon died and left what it ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stack {
    pub(crate) name: String,
    pub(crate) key: StackKey,
    /// The daemon of the containers that projects share: a word of its own, and the last to go.
    pub(crate) shared: bool,
}

/// What becomes of the names' set-up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Names {
    /// None of it is here.
    Nothing,
    /// Nobody else uses it: all of it goes.
    All,
    /// It is another doze home's, or not here; this home's routes and trust are, and go.
    Home,
    /// Somebody else uses it.
    Kept(Vec<String>),
}

impl Names {
    fn goes(&self) -> bool {
        matches!(self, Names::All | Names::Home)
    }
}

/// Everything found.
#[derive(Debug)]
pub(crate) struct Found {
    pub(crate) machine: Machine,
    /// Whether the home is the person's own, so what there is one of on a computer is its to take away.
    pub(crate) own: bool,
    pub(crate) app_open: bool,
    pub(crate) stacks: Vec<Stack>,
    pub(crate) engine: engine::Here,
    pub(crate) names: Names,
    /// Who else uses the names, whatever goes.
    pub(crate) users: Vec<String>,
    pub(crate) link: Option<Link>,
    /// Where the link on the `PATH` leads, when that is a doze this one did not put there.
    pub(crate) other_link: Option<Link>,
    pub(crate) login: Option<PathBuf>,
    pub(crate) programs: Vec<Program>,
    pub(crate) files: Files,
    /// The home is a folder with the person's own in it (`DOZE_HOME=$HOME`): nothing is deleted from it.
    pub(crate) mixed: bool,
    /// The container engine's data, where it is not in the home (Linux).
    pub(crate) engine_data: Option<PathBuf>,
    /// Other doze homes on this computer.
    pub(crate) homes: Vec<PathBuf>,
    /// The shell's start-up files that run doze.
    pub(crate) shells: Vec<PathBuf>,
}

/// Looks. With `delete_data` the engine's data is part of what its removal takes.
pub(crate) fn look(ctx: &Ctx<'_>, delete_data: bool) -> Found {
    let m = machine::machine(ctx);
    let own = own_home(ctx);
    // On Linux the engine is the machine's, not a home's.
    let engine = if own || cfg!(target_os = "macos") {
        containers::leaving(ctx, delete_data)
    } else {
        engine::Here::default()
    };
    let users = others::using_beside_doze(&m, &places(ctx));
    let names = names(&m, &users);
    let programs = if own { programs::look(ctx) } else { Vec::new() };
    let keep = Keep {
        names: matches!(names, Names::Kept(_)),
        engine: engine.engine.as_ref().is_some_and(|e| !e.others.is_empty()),
    };
    let mixed = holds_the_person(ctx);
    let files = if mixed {
        Files::default()
    } else {
        Files::look(&ctx.home, keep)
    };
    let link = own.then(|| link(ctx, &m, &programs)).flatten();
    let in_home = |d: &PathBuf| d.starts_with(&ctx.home);
    Found {
        app_open: app::open(&ctx.home),
        stacks: stacks(&ctx.home),
        other_link: other_link(&m, &programs).filter(|_| own && link.is_none()),
        link,
        login: own.then(|| login(ctx)).flatten(),
        engine_data: engine.data.clone().filter(|d| !in_home(d)),
        homes: if own { homes(ctx) } else { Vec::new() },
        shells: if own {
            programs::shell_lines(ctx)
        } else {
            Vec::new()
        },
        machine: m,
        own,
        engine,
        names,
        users,
        programs,
        files,
        mixed,
    }
}

impl Found {
    /// The files that may go now: what a part that is still here needs is left out, so another run can finish it.
    pub(crate) fn files_now(&self, home: &Path) -> Files {
        if self.mixed {
            return Files::default();
        }
        let engine = self.engine.engine.is_some() || self.engine.socket.is_some();
        let keep = Keep {
            names: self.names != Names::Nothing,
            engine,
        };
        Files::look(home, keep)
    }

    /// Whether the names' set-up, or this home's part of it, is to go.
    pub(crate) fn names_go(&self) -> bool {
        self.names.goes()
    }
}

/// Whether the home is the person's own: the one doze uses when nothing says otherwise. The user database says where that
/// is, so a changed `HOME` does not make another home theirs.
fn own_home(ctx: &Ctx<'_>) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    if cfg!(windows) && ctx.var(doze_os::home::HOME_ENV).is_none() {
        return true;
    }
    ctx.host
        .person_home()
        .is_some_and(|own| real(&own) == real(&ctx.home))
}

/// Whether the person's own folder is the home, or in it.
fn holds_the_person(ctx: &Ctx<'_>) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    ctx.home.parent().is_none()
        || ctx
            .person()
            .is_some_and(|p| real(&p).starts_with(real(&ctx.home)))
}

fn names(m: &Machine, users: &[String]) -> Names {
    let another = others::another_home(m).is_some();
    let here = m.setup.remains();
    // Somebody else at this home uses its certificate authority too.
    if users.len() > usize::from(another) {
        return if here {
            Names::Kept(users.to_vec())
        } else {
            Names::Nothing
        };
    }
    if here && !another {
        return Names::All;
    }
    let (routes, trusted) = m.setup.home_remains();
    if trusted || !routes.is_empty() {
        Names::Home
    } else {
        Names::Nothing
    }
}

/// Where another program that uses the names may be.
fn places(ctx: &Ctx<'_>) -> others::Places {
    let mut bins: Vec<PathBuf> = ctx
        .var("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    bins.extend(programs::installer_folders(ctx));
    others::Places {
        apps: Vec::new(),
        bins,
    }
}

/// The link on the `PATH` that leads to this doze, to the app, or nowhere any more.
fn link(ctx: &Ctx<'_>, m: &Machine, programs: &[Program]) -> Option<Link> {
    let own = ctx.host.exe();
    let theirs = programs.iter().map(|p| p.at.join("Contents/MacOS/doze"));
    own.into_iter()
        .chain(theirs)
        .chain(programs.iter().map(|p| p.at.clone()))
        .find_map(|p| leaving::link(m, &p, true))
}

/// The link when it is not doze's to remove, and no program that is said already.
fn other_link(m: &Machine, programs: &[Program]) -> Option<Link> {
    let at = m.paths().path_link.clone();
    let to = std::fs::read_link(&at).ok()?;
    let real = std::fs::canonicalize(&at).ok();
    let said = programs
        .iter()
        .any(|p| std::fs::canonicalize(&p.at).ok() == real);
    (!said).then_some(Link { at, to })
}

fn login(ctx: &Ctx<'_>) -> Option<PathBuf> {
    let config = ctx.var("XDG_CONFIG_HOME").map(PathBuf::from);
    doze_os::autostart::path_in(&ctx.person()?, config.as_deref()).filter(|p| p.is_file())
}

fn homes(ctx: &Ctx<'_>) -> Vec<PathBuf> {
    let mut all = doze_names::ca_history::known_homes(&ctx.home);
    all.retain(|h| *h != ctx.home && h.is_dir());
    all
}

/// The projects to take down, by name, and the shared containers' daemon after them.
fn stacks(home: &Path) -> Vec<Stack> {
    let shared = doze_projects::shared::key(home);
    let mut out: Vec<Stack> = std::fs::read_dir(home.join("projects"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| StackKey::new(e.path()))
        .filter(runs)
        .map(|key| Stack {
            name: name(&key),
            shared: key == shared,
            key,
        })
        .collect();
    out.sort_by(|a, b| (a.shared, &a.name).cmp(&(b.shared, &b.name)));
    out
}

/// Whether a daemon holds the stack, or one that is gone left something running.
fn runs(key: &StackKey) -> bool {
    use doze_daemon::LockHolder;
    if !key.run_dir().is_dir() {
        return false;
    }
    down::identify(key).is_some()
        || !matches!(doze_daemon::lock_holder(key.dir()), LockHolder::Nobody)
        || !doze_daemon::leftovers_now(key.dir()).is_empty()
}

fn name(key: &StackKey) -> String {
    let recorded = doze_projects::load(key.dir()).ok().flatten();
    recorded
        .map(|p| p.name)
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| key.slug())
}

/// What `path` takes, for a person.
pub(crate) fn taken(path: &Path) -> String {
    doze_display::size(i64::try_from(files::size(path)).unwrap_or(i64::MAX))
}
