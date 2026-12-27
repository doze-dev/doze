//! What this library put on the machine, for a program that takes all of doze away (`doze uninstall`): what is there, as
//! facts, root's scripts for what needs root, and the steps that need none. They are the ones `uninstall`, `default --undo`
//! and `context --remove` run themselves. That program asks its own questions and runs root's scripts under its own one
//! password. On Windows there is nothing of it.

#[cfg(unix)]
use crate::{Globals, Invocation, Io, Terminals, cmd, out};
use crate::{Host, Problem};
#[cfg(unix)]
use std::io;
use std::path::{Path, PathBuf};

/// What is on the machine now.
#[derive(Debug, Clone, Default)]
pub struct Here {
    /// The machine's default Docker socket, when doze's take of it can be given back.
    pub socket: Option<Socket>,
    /// The folder of the `doze` Docker context, when it is this engine's.
    pub context: Option<PathBuf>,
    /// Whether docker's configuration, or this shell's `DOCKER_CONTEXT`, names that context, or [`Here::context_old`], as the
    /// one in use.
    pub context_in_use: bool,
    /// Whether this shell's `DOCKER_CONTEXT` does: docker removes no context that it names.
    pub context_in_shell: bool,
    /// Docker's configuration, when it is there and cannot be read: whether the context is in use cannot be told.
    pub context_untold: Option<PathBuf>,
    /// The folder of a `doze` context that doze wrote and that leads to another engine's socket than this one's.
    pub context_old: Option<PathBuf>,
    /// Where the default socket leads, when a record of doze's says that doze made it lead there and it is not this
    /// engine's socket: whose it is cannot be told, so it is left.
    pub socket_doubt: Option<(String, String)>,
    /// The engine.
    pub engine: Option<Engine>,
    /// The folder of its images, containers and volumes, when it is there.
    pub data: Option<PathBuf>,
    /// The volumes in it that no project of this doze home made (docker's, compose's), by name; `None` when neither the
    /// engine nor its record told. Known only when its data was asked for.
    pub foreign: Option<Vec<String>>,
}

/// The default Docker socket, taken for this engine.
#[derive(Debug, Clone)]
pub struct Socket {
    /// Where it is.
    pub path: String,
    /// The link that was there before, and is put back.
    pub was: Option<String>,
    /// Root's script that gives it back: it looks again, and touches nothing that is no longer doze's.
    pub script: String,
}

/// The installed engine.
#[derive(Debug, Clone, Default)]
pub struct Engine {
    /// Whether it is installed. When it is not, only its data is left here.
    pub installed: bool,
    /// Its containers that are awake, by name: they stop with it. Known only while the engine runs ([`Engine::asked`]).
    pub awake: Vec<String>,
    /// Whether the engine ran and was asked. One that sleeps is not woken to be asked.
    pub asked: bool,
    /// What its data takes, when it says.
    pub bytes: Option<u64>,
    /// Root's script that removes it (Linux); `None` where the person's own steps do ([`take_off`], a Mac). While there are
    /// [`Engine::others`] it removes nothing: it takes the person out of the group whose members use the engine, and is
    /// `None` when they are not in it, or need it for a `dzc` or another doze home of their own.
    pub script: Option<String>,
    /// Why it cannot be removed from here.
    pub stuck: Option<Problem>,
    /// Who else uses it: the other programs that installed it and are still here, a `dzc` of its own, and on Linux, where
    /// one engine serves the whole machine, the other members of its group and the person's other doze homes with projects.
    pub others: Vec<String>,
    /// Why it cannot be told who else uses it. It is then as if somebody did.
    pub untold: Option<String>,
    /// One of the others is a program or a doze home of the person's own: they go on using it themselves.
    pub still_yours: bool,
    /// The list of the person's doze homes is what keeps it, so that stays too: without it the next look would say "nobody".
    pub by_list: bool,
    /// Whose volumes its data has besides those of this doze home, by project: the data stays then, and only the engine goes.
    /// Known only when its data was asked for.
    pub volumes_of: Vec<String>,
}

impl Engine {
    /// For whom it, its data and its group stay, in a few words; `None` when nobody else uses it.
    #[must_use]
    pub fn kept_for(&self) -> Option<String> {
        let used = (!self.others.is_empty()).then(|| format!("used by {}", self.others.join(", ")));
        let untold = self.untold.as_ref().map(|why| {
            let who = if used.is_some() {
                "who more"
            } else {
                "who else"
            };
            format!("{who} uses it cannot be told: {why}")
        });
        match (used, untold) {
            (Some(used), Some(untold)) => Some(format!("{used}; {untold}")),
            (used, untold) => used.or(untold),
        }
    }
}

/// Looks at the machine: nothing is changed. `home` is the Doze home, `version` the asking program's. With `delete_data`,
/// the names of this home's projects, the engine's script takes its data too, unless other projects have volumes in it; on Linux
/// there is then a script for data an earlier removal left.
#[must_use]
pub fn look(host: &dyn Host, home: &Path, version: &str, delete_data: Option<&[String]>) -> Here {
    #[cfg(unix)]
    return with(host, home, version, |x| cmd::leaving::look(x, delete_data));
    #[cfg(not(unix))]
    {
        let _ = (host, home, version, delete_data);
        Here::default()
    }
}

/// Whether `dir` is a set of the engine's files as doze's and dzc's installers lay it down beside the program, and nothing
/// else is in it.
#[must_use]
pub fn engine_set(dir: &Path) -> bool {
    #[cfg(unix)]
    return cmd::is_set(dir);
    #[cfg(not(unix))]
    {
        let _ = dir;
        false
    }
}

/// Whose `at` is, which is the folder of the engine's copies in the doze home `home` or in it.
#[must_use]
pub fn whose(home: &Path, at: &Path) -> doze_os::fs::Whose {
    #[cfg(unix)]
    return cmd::whose(&cmd::engines(home), at);
    #[cfg(not(unix))]
    {
        let _ = (home, at);
        doze_os::fs::Whose::Theirs
    }
}

/// Whose `at` is, which is the folder `logs` of the engine's own log or in it: the log is `engine.log`, and `engine.log.1`
/// before it.
#[must_use]
pub fn whose_log(logs: &Path, at: &Path) -> doze_os::fs::Whose {
    use doze_os::fs::Whose;
    let log = ["engine.log", "engine.log.1"]
        .iter()
        .any(|name| at == logs.join(name));
    match (at == logs, log) {
        (true, _) => Whose::Folder,
        (_, true) => Whose::Doze,
        _ => Whose::Theirs,
    }
}

/// The beginning of root's script that keeps the engine while a backup or a restore of one of the doze homes `homes` is not
/// done (Linux). It leaves `free <lock>…`, `in_use <what>`, `untold <what>` and `looks <folder>…` for what comes after.
#[must_use]
pub fn unless_copied(homes: &[&Path]) -> String {
    #[cfg(unix)]
    return crate::copies::guard(homes);
    #[cfg(not(unix))]
    {
        let _ = homes;
        String::new()
    }
}

/// Takes the `doze` Docker context away: `folder` is [`Here::context`].
///
/// # Errors
/// The folder could not be removed.
pub fn drop_context(folder: &Path) -> std::io::Result<()> {
    doze_os::fs::remove_whole(folder)
}

/// Takes the engine off a Mac: its containers stopped, its launchd job and its copies gone. Its data stays.
///
/// # Errors
/// The first step that failed.
pub fn take_off(host: &dyn Host, home: &Path, version: &str) -> Result<(), Problem> {
    #[cfg(unix)]
    return with(host, home, version, cmd::leaving::take_off);
    #[cfg(not(unix))]
    {
        let _ = (host, home, version);
        Ok(())
    }
}

/// A run of this library that prints nothing.
#[cfg(unix)]
fn with<T>(
    host: &dyn Host,
    home: &Path,
    version: &str,
    f: impl FnOnce(&cmd::Run<'_, '_>) -> T,
) -> T {
    let (mut out, mut err) = (io::sink(), io::sink());
    let mut io = Io {
        host,
        out: &mut out,
        err: &mut err,
        term: Terminals::default(),
        home: home.to_path_buf(),
        version,
    };
    let mode = out::Mode::new(None, &Globals::default(), &io);
    f(&cmd::Run {
        io: &mut io,
        mode: &mode,
        inv: &Invocation::DOZE,
    })
}
