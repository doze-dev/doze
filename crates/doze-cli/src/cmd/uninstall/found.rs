//! What of doze is on this computer now. The look only reads, and it is made again after the steps: what is still there
//! is what did not go.

use super::daemons::{self, Unplaced, same};
use super::files::{self, Files, Keep};
use super::programs::{self, Program};
use super::{app, backups, ours};
use crate::cmd::{containers, down};
use crate::ctx::Ctx;
use crate::machine;
use doze_containers_cli::leaving as engine;
use doze_doctor::leaving::{self, Link};
use doze_doctor::{Machine, https, others};
use doze_names::ca_roots::Roots;
use doze_order::Order;
use doze_os::after_restart::Item;
use doze_projects::StackKey;
use std::path::{Path, PathBuf};

/// A project whose daemon runs, or whose daemon died and left what it ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stack {
    pub(crate) name: String,
    pub(crate) key: StackKey,
    /// The daemon of the containers that projects share: a word of its own, and the last to go.
    pub(crate) shared: bool,
    /// The doze home it is of, when that is another than the one that is leaving.
    pub(crate) home: Option<PathBuf>,
}

impl Stack {
    /// It, for a person.
    pub(crate) fn said(&self) -> String {
        let name = if self.shared {
            "the containers projects share"
        } else {
            self.name.as_str()
        };
        match &self.home {
            Some(home) => format!("{name} (of the doze home {})", doze_os::fs::shown(home)),
            None => name.to_owned(),
        }
    }

    /// Its data folder, when that is not in the doze home `home`.
    pub(crate) fn outside(&self, home: &Path) -> Option<&Path> {
        let up = self.key.dir().parent()?;
        (!same(up, &home.join("projects"))).then(|| self.key.dir())
    }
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
    /// Somebody else uses it, or this home's names without it.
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
    /// What runs and could not be told: nothing is done beside it.
    pub(crate) unplaced: Vec<Unplaced>,
    pub(crate) engine: engine::Here,
    pub(crate) names: Names,
    /// Who else uses the names, whatever goes.
    pub(crate) users: Vec<String>,
    pub(crate) link: Option<Link>,
    /// Where the link on the `PATH` leads, when that is a doze this one did not put there.
    pub(crate) other_link: Option<Link>,
    pub(crate) login: Option<PathBuf>,
    /// The login item that brings projects back after a restart, in each form it is there.
    pub(crate) after_restart: Vec<Item>,
    pub(crate) programs: Vec<Program>,
    pub(crate) files: Files,
    /// Why nothing is deleted from the home: it cannot be looked into, or is not the person's own nor shown to be doze's.
    pub(crate) doubt: Option<String>,
    /// The folder of a certificate authority whose root cannot be told.
    pub(crate) untold: Option<PathBuf>,
    /// The fingerprints of older doze certificates that macOS still trusts, and no home stands for.
    pub(crate) old_roots: Vec<String>,
    /// Why it cannot be told which other homes and older certificates there are.
    pub(crate) unread: Option<String>,
    /// Apps called Doze that are not doze's.
    pub(crate) other_apps: Vec<PathBuf>,
    /// The home is a folder with the person's own in it (`DOZE_HOME=$HOME`): nothing is deleted from it.
    pub(crate) mixed: bool,
    /// The container engine's data, where it is not in the home (Linux).
    pub(crate) engine_data: Option<PathBuf>,
    /// The folder of the apps that every user of this computer has.
    pub(crate) all_users: Option<PathBuf>,
    /// Other doze homes on this computer.
    pub(crate) homes: Vec<PathBuf>,
    /// The shell's start-up files that run doze.
    pub(crate) shells: Vec<PathBuf>,
}

/// Looks. With `delete_data` the engine's data is part of what its removal takes.
pub(crate) fn look(ctx: &Ctx<'_>, delete_data: bool) -> Found {
    let m = machine::machine(ctx);
    let own = own_home(ctx);
    let mixed = holds_the_person(ctx);
    let doubt = (!mixed).then(|| ours::doubt(&ctx.home, own)).flatten();
    // On Linux the engine is the machine's, not a home's. A Mac's has its programs in the home.
    let engine = if own || cfg!(target_os = "macos") && doubt.is_none() {
        containers::leaving(ctx, delete_data)
    } else {
        engine::Here::default()
    };
    let users = others::using_beside_doze(&m, &places(ctx));
    let names = names(&m, &users);
    let programs = if own { programs::look(ctx) } else { Vec::new() };
    let untold = Roots::of(&ctx.home).untold;
    let (homes, homes_unread) = homes(ctx);
    let keep = Keep {
        names: matches!(names, Names::Kept(_)),
        ca: untold.is_some(),
        engine: engine_stays(&engine) && has_engine_files(&engine),
        homes: homes_stay(&engine),
    };
    let files = if mixed || doubt.is_some() {
        Files::default()
    } else {
        Files::look(&ctx.home, keep)
    };
    let link = own.then(|| link(ctx, &m, &programs)).flatten();
    let in_home = |d: &PathBuf| {
        let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        d.starts_with(&ctx.home) || real(d).starts_with(real(&ctx.home))
    };
    let (old_roots, roots_unread) = if own {
        old_roots(&m)
    } else {
        Default::default()
    };
    let (stacks, unplaced) = running(ctx, (own, doubt.is_none(), mixed), &homes);
    let app_open = app::open(&ctx.home);
    let (login, after_restart) = own.then(|| logins(ctx)).unwrap_or_default();
    Found {
        app_open,
        stacks,
        unplaced,
        other_link: other_link(&m, &programs).filter(|_| own && link.is_none()),
        link,
        login,
        after_restart,
        all_users: all_users(ctx),
        engine_data: engine.data.clone().filter(|d| !in_home(d)),
        homes: if own { homes } else { Vec::new() },
        old_roots,
        unread: homes_unread.filter(|_| own).or(roots_unread),
        other_apps: if own {
            programs::other_apps(ctx)
        } else {
            Vec::new()
        },
        doubt,
        untold,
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

/// The stacks that run, and what is under way and stops an uninstall. `of_doze`: the home is shown to be doze's, or
/// is `mixed`: then doze was told to use it all the same, and its data is in it.
fn running(
    ctx: &Ctx<'_>,
    (own, of_doze, mixed): (bool, bool, bool),
    homes: &[PathBuf],
) -> (Vec<Stack>, Vec<Unplaced>) {
    let mut stacks = stacks(&ctx.home);
    let (more, mut unplaced) = daemons::look(ctx, own, homes, (&stacks, of_doze && !mixed));
    stacks.extend(more);
    stacks.order_by(|a, b| (a.shared, &a.name).cmp(&(b.shared, &b.name)));
    let this = [&ctx.home].into_iter().filter(|_| of_doze);
    // The program and the engine that would finish it go with one's own home.
    let others = homes.iter().filter(|_| own);
    unplaced.extend(this.chain(others).flat_map(|h| backups::not_done(h)));
    (stacks, unplaced)
}

impl Found {
    /// The files that may go now: what a part that is still here needs is left out, so another run can finish it. Whether
    /// they are doze's at all was seen when the yes was given (`agreed`): the steps before took marks of it away.
    pub(crate) fn files_now(&self, home: &Path, agreed: &Files) -> Files {
        if self.mixed || *agreed == Files::default() || ours::doubt(home, true).is_some() {
            return Files::default();
        }
        let engine = has_engine_files(&self.engine);
        let keep = Keep {
            names: self.names != Names::Nothing,
            ca: self.untold.is_some(),
            engine,
            homes: self.homes_stay(),
        };
        Files::look(home, keep)
    }

    /// What of the names' set-up is here, for a person.
    pub(crate) fn names_left(&self) -> String {
        let (routes, trusted) = self.machine.setup.home_remains();
        let mut parts = Vec::new();
        if self.names == Names::All {
            parts.push("the helpers and look-ups of the .doze names".to_owned());
        }
        if !routes.is_empty() {
            parts.push(format!("the look-ups of {}", routes.join(", ")));
        }
        if trusted {
            parts.push("this computer's trust in doze's certificate".to_owned());
        }
        parts.join(" and ")
    }

    /// What runs now, by name: nothing's files go while it does.
    pub(crate) fn running(&self) -> Vec<String> {
        let app = self.app_open.then(|| "the Doze app".to_owned());
        let stacks = self.stacks.iter().map(Stack::said);
        let rest = self.unplaced.iter().map(|u| u.who.clone());
        app.into_iter().chain(stacks).chain(rest).collect()
    }

    /// What runs now and did not in the look `before`.
    pub(crate) fn started_since(&self, before: &Found) -> Vec<String> {
        let app = (self.app_open && !before.app_open).then(|| "the Doze app".to_owned());
        let new = |s: &&Stack| !before.stacks.iter().any(|b| b.key == s.key);
        let stacks = self.stacks.iter().filter(new).map(Stack::said);
        app.into_iter().chain(stacks).collect()
    }

    /// Whether the list of the other doze homes stays, for one of them uses the engine that does.
    pub(crate) fn homes_stay(&self) -> bool {
        homes_stay(&self.engine)
    }

    /// Whether the names' set-up, or this home's part of it, is to go.
    pub(crate) fn names_go(&self) -> bool {
        self.names.goes()
    }
}

/// Whether the engine stays, for it is, or may be, somebody else's too.
pub(crate) fn engine_stays(here: &engine::Here) -> bool {
    here.engine.as_ref().is_some_and(|e| e.kept_for().is_some())
}

fn homes_stay(engine: &engine::Here) -> bool {
    engine.engine.as_ref().is_some_and(|e| e.by_list)
}

/// Whether what is here of the engine has files of its own in the home: a Mac's programs, and the record that gives
/// Docker's place back. On Linux the engine is the machine's.
fn has_engine_files(here: &engine::Here) -> bool {
    here.socket.is_some() || cfg!(target_os = "macos") && here.engine.is_some()
}

/// Whether the home is the person's own: the one doze uses when nothing says otherwise. The user database says where that
/// is, so a changed `HOME` does not make another home theirs.
fn own_home(ctx: &Ctx<'_>) -> bool {
    if cfg!(windows) && ctx.var(doze_os::home::HOME_ENV).is_none() {
        return true;
    }
    ctx.host
        .person_home()
        .is_some_and(|own| same(&own, &ctx.home))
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
    // Somebody else at this home uses its names, routes and certificate authority too, with the machine's set-up or without.
    if users.len() > usize::from(another) {
        return Names::Kept(users.to_vec());
    }
    if m.setup.remains() && !another {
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
    others::Places {
        apps: Vec::new(),
        bins: programs::bins(ctx),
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

/// The folder of applications that is not in the person's own.
fn all_users(ctx: &Ctx<'_>) -> Option<PathBuf> {
    let person = ctx.person();
    let mut all = ctx.host.applications().into_iter();
    all.find(|d| !person.as_ref().is_some_and(|p| d.starts_with(p)))
}

/// What starts at the person's login: the app, and what brings projects back after a restart.
fn logins(ctx: &Ctx<'_>) -> (Option<PathBuf>, Vec<Item>) {
    let config = ctx.var("XDG_CONFIG_HOME").map(PathBuf::from);
    let Some(person) = ctx.person() else {
        return (None, Vec::new());
    };
    let app = doze_os::autostart::path_in(&person, config.as_deref());
    (
        app.filter(|p| p.is_file()),
        doze_os::after_restart::there(&person, config.as_deref()),
    )
}

/// The other doze homes, or why they cannot be told.
fn homes(ctx: &Ctx<'_>) -> (Vec<PathBuf>, Option<String>) {
    let (mut all, why) = told(doze_names::known_homes::known(&ctx.home));
    all.retain(|h| *h != ctx.home && h.is_dir());
    (all, why)
}

fn told<T>(read: Result<Vec<T>, doze_doctor::Unread>) -> (Vec<T>, Option<String>) {
    match read {
        Ok(all) => (all, None),
        Err(why) => (Vec::new(), Some(why.to_string())),
    }
}

/// The projects of the home to take down, and the shared containers' daemon among them.
fn stacks(home: &Path) -> Vec<Stack> {
    let shared = doze_projects::shared::key(home);
    std::fs::read_dir(home.join("projects"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| StackKey::new(e.path()))
        .filter(runs)
        .map(|key| Stack {
            name: name(&key),
            shared: key == shared,
            home: None,
            key,
        })
        .collect()
}

/// The older doze certificates that nothing uses any more.
fn old_roots(m: &Machine) -> (Vec<String>, Option<String>) {
    let (all, why) = told(https::orphans(m));
    (all.into_iter().map(|o| o.fingerprint).collect(), why)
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

/// What `path`, or the folder it leads to, takes, for a person.
pub(crate) fn taken(path: &Path) -> String {
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    size(files::size(&real))
}

/// `bytes`, for a person.
pub(crate) fn size(bytes: u64) -> String {
    doze_display::size(i64::try_from(bytes).unwrap_or(i64::MAX))
}
