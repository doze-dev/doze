//! The stacks that run and are not in the home's own `projects/`: one whose doze.hcl has a `data_dir` or a `home` of its
//! own keeps its records there. They are found by their daemon, a process of this user's, and by what the names registry
//! knows of who holds a name. One is only ever stopped when its daemon's lock proves which process it is; one that cannot
//! be told is named, and uninstall does not go on beside it.

use super::found::Stack;
use crate::cmd::down;
use crate::config::Loader;
use crate::ctx::{Ctx, Process};
use crate::project::Project;
use doze_daemon::ctl::ARG;
use doze_projects::{StackKey, shared};
use std::path::{Path, PathBuf};

/// Something of doze's runs, and which stack it is cannot be told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unplaced {
    /// It, for a person.
    pub(crate) who: String,
    /// What ends it.
    pub(crate) fix: String,
}

/// The stacks that run beside `known`, which are the home's own, and what could not be told. The person's `own` doze takes
/// every stack of theirs down, as its program goes; another home only those that are of it.
pub(crate) fn look(
    ctx: &Ctx<'_>,
    own: bool,
    homes: &[PathBuf],
    (known, of_doze): (&[Stack], bool),
) -> (Vec<Stack>, Vec<Unplaced>) {
    let (mut found, mut unplaced): (Vec<Stack>, Vec<Unplaced>) = (Vec::new(), Vec::new());
    let mut placed: Vec<u32> = known
        .iter()
        .filter_map(|s| down::identify(&s.key))
        .collect();
    let running = match ctx.host.processes() {
        Ok(all) => all,
        Err(e) => {
            unplaced.push(Unplaced {
                who: format!("the running programs could not be listed ({e})"),
                fix: "run doze uninstall again".to_owned(),
            });
            Vec::new()
        }
    };
    for p in &running {
        let Some(config) = config_of(p).filter(|_| !placed.contains(&p.pid)) else {
            continue;
        };
        match place(ctx, p, &config, homes) {
            Placed::At(stack, home) if own || same(&home, &ctx.home) => {
                placed.push(p.pid);
                let home = Some(home).filter(|home| !same(home, &ctx.home));
                found.push(Stack { home, ..stack });
            }
            Placed::At(..) => placed.push(p.pid),
            Placed::Unknown if own || may_be_of(p, &config, &ctx.home) => {
                placed.push(p.pid);
                let dir = config.parent().unwrap_or(&config);
                unplaced.push(Unplaced {
                    who: format!(
                        "the project of {} runs (pid {}), and where it keeps its data cannot be told",
                        doze_os::fs::shown(&config),
                        p.pid
                    ),
                    // Without the file as it was, `doze down` does not find this daemon either.
                    fix: format!(
                        "put {} back as it was when the project started and run doze down in {}, or end it: kill {}",
                        doze_os::fs::shown(&config),
                        doze_os::fs::shown(dir),
                        p.pid
                    ),
                });
            }
            Placed::Unknown => {}
        }
    }
    // A home that is not doze's has no registry of doze's.
    unplaced.extend(unread_registry(&ctx.home).filter(|_| of_doze));
    unplaced.extend(holders(&ctx.home, &placed));
    (found, unplaced)
}

/// The doze.hcl, or the folder of them, a stack's daemon serves; `None` for any other process.
fn config_of(p: &Process) -> Option<PathBuf> {
    let mut args = p.args.iter().skip(1);
    if args.next().map(String::as_str) != Some(ARG) || p.args.iter().any(|a| a == "--lint") {
        return None;
    }
    let at = args.skip_while(|a| *a != "--config").nth(1)?;
    let cwd = p.var("PWD").unwrap_or("/");
    Some(Path::new(cwd).join(at))
}

enum Placed {
    /// The stack, and the doze home it is of.
    At(Stack, PathBuf),
    Unknown,
}

/// Which stack the daemon `p` is of: its file is read as the daemon read it, and the lock in the data folder it names must
/// be that very process's.
fn place(ctx: &Ctx<'_>, p: &Process, config: &Path, homes: &[PathBuf]) -> Placed {
    let said = p.var(doze_os::home::HOME_ENV).map(PathBuf::from);
    let maybe = [ctx.host.person_home(), Some(ctx.home.clone())];
    let maybe: Vec<PathBuf> = match said {
        Some(home) => vec![home],
        // The system does not show every program's environment.
        None => maybe
            .into_iter()
            .flatten()
            .chain(homes.iter().cloned())
            .collect(),
    };
    for home in maybe {
        let is_shared = shared::is_config(&home, config);
        let (key, name, home) = if is_shared {
            (shared::key(&home), String::new(), home)
        } else {
            let dir = config.parent().unwrap_or(config);
            let project = Project {
                config: config.to_path_buf(),
                dir: dir.to_path_buf(),
                source: config.is_dir().then(|| config.to_path_buf()),
            };
            let Ok(cfg) = Loader::of_process(&p.env, dir, &home).shape(&project) else {
                continue;
            };
            let key = StackKey::new(&cfg.data_dir);
            (key, cfg.stack(), PathBuf::from(&cfg.home))
        };
        if down::identify(&key) == Some(p.pid) {
            let stack = Stack {
                name,
                key,
                shared: is_shared,
                home: None,
            };
            return Placed::At(stack, home);
        }
    }
    Placed::Unknown
}

/// Whether a daemon that cannot be placed may be of `home`: it says so, or its file does.
fn may_be_of(p: &Process, config: &Path, home: &Path) -> bool {
    p.var(doze_os::home::HOME_ENV)
        .is_some_and(|h| same(Path::new(h), home))
        || std::fs::read_to_string(config)
            .is_ok_and(|text| text.contains(&home.display().to_string()))
}

/// The registry of names, when it is there and does not say who holds a name.
fn unread_registry(home: &Path) -> Option<Unplaced> {
    let why = doze_names::unread(home)?;
    let at = doze_os::fs::shown(&home.join(super::ours::REGISTRY));
    Some(Unplaced {
        who: format!("whether a project holds a name cannot be told from {at}: {why}"),
        fix: format!("run doze down in each project's folder, and move {at} away"),
    })
}

/// The projects that hold a name in the home's registry and are none of `placed`.
fn holders(home: &Path, placed: &[u32]) -> Vec<Unplaced> {
    let live = doze_names::peek(home);
    let mut out: Vec<(u32, &str)> = Vec::new();
    for (host, e) in live.entries().filter(|(host, _)| !host.starts_with('_')) {
        let Some(pid) = u32::try_from(e.pid).ok().filter(|p| *p != 0) else {
            continue;
        };
        let known = placed.contains(&pid) || out.iter().any(|(p, _)| *p == pid);
        // The number may be another program's by now.
        let another = doze_os::identity::arguments(pid)
            .is_some_and(|args| args.get(1).map(String::as_str) != Some(ARG));
        if e.owner == doze_daemon::names::OWNER && !known && !another {
            out.push((pid, host));
        }
    }
    out.into_iter()
        .map(|(pid, host)| Unplaced {
            who: format!("the project that serves {host} runs (pid {pid})"),
            fix: format!("run doze down in its folder, or end it: kill {pid}"),
        })
        .collect()
}

/// Whether two folders are one, wherever links lead.
pub(crate) fn same(a: &Path, b: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    real(a) == real(b)
}
