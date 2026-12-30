//! The running stack a command talks to: the project's `doze.hcl` names a state folder under the doze home
//! (`projects/<slug>`, named by the project folder's real path), and the daemon that runs the stack listens on
//! `run/doze.admin.sock` in it. The CLI is a client of that daemon, as the app is: it asks, the daemon does.
//!
//! With the daemon up, the daemon says what the stack declares. With it down, doze.hcl's shape does
//! ([`check_offline`], through doze-config). The state folder is the loaded config's (`home`, `data_dir`), where the
//! daemon puts it; a doze.hcl that does not load leaves the default place (`<home>/projects/<slug>`), as Go's degraded
//! path has it.

use crate::cmd::modules;
use crate::cmd::old_name::{self, Stays};
use crate::cmd::taken_data;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::Mode;
use crate::project::Project;
use doze_control::{Client, Connection, Error, InstanceView, Snapshot, fault};
use doze_daemon::ctl::{RunDir, StackLock, Waited};
use doze_projects::{StackKey, half_way};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How long a read (status, logs) waits for the daemon's answer.
pub(crate) const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// This project's stack.
#[derive(Debug, Clone)]
pub(crate) struct Stack {
    pub(crate) project: Project,
    pub(crate) key: StackKey,
    /// How to read its doze.hcl, for when the daemon cannot say (it is down).
    pub(crate) loader: crate::config::Loader,
}

impl Stack {
    /// The stack of the project here (or at `-c`); exit 6 when there is no `doze.hcl`.
    pub(crate) fn find(ctx: &Ctx<'_>, mode: &Mode) -> Result<Stack, Diagnostic> {
        let project = modules::find(ctx, mode)?;
        // The state folder's slug comes from the project folder's real path: the folder `-c` named, or the one holding
        // the file (#186). A stack an older doze runs from a legacy folder is talked to there (`doze_projects::legacy`).
        let loader = crate::config::Loader::new(ctx, mode);
        let mut key = key_of(ctx, &project, loader.shape(&project).ok().as_ref());
        if is_default(ctx, &project, &key)
            && let Some(old) = doze_projects::legacy::running(&ctx.home, source_of(&project))
        {
            key = old;
        }
        Ok(Stack {
            project,
            key,
            loader,
        })
    }

    /// [`Stack::find`] for a command that starts or stops the stack (`up`, `run`, `down`): a state folder an older doze
    /// named another way is moved to this project's first, when it is this project's and nothing runs from it, and
    /// what was found is said in one line on stderr (#186). The adoption runs under the stack's lock, taken and let go
    /// before the command takes it for itself.
    ///
    /// One that is this project's and stays where it is is returned too: nothing may start the stack then.
    pub(crate) fn find_adopting(
        ctx: &mut Ctx<'_>,
        mode: &Mode,
    ) -> Result<(Stack, Option<Stays>), Diagnostic> {
        let mut stays = None;
        if let Ok(project) = modules::find(ctx, mode) {
            let loader = crate::config::Loader::new(ctx, mode);
            let key = key_of(ctx, &project, loader.shape(&project).ok().as_ref());
            stays = old_name::adopt(ctx, &project, &key);
        }
        Ok((Stack::find(ctx, mode)?, stays))
    }

    /// [`Stack::find_adopting`], but for a dry run, which moves nothing (#186).
    pub(crate) fn find_to_change(
        ctx: &mut Ctx<'_>,
        mode: &Mode,
        dry: &crate::cli::args::DryRun,
    ) -> Result<(Stack, Option<Stays>), Diagnostic> {
        match dry.dry_run {
            true => Ok((Stack::find(ctx, mode)?, None)),
            false => Stack::find_adopting(ctx, mode),
        }
    }

    /// The stack's run folder (the socket, pid file, log and lock).
    pub(crate) fn run_dir(&self) -> doze_daemon::ctl::RunDir {
        doze_daemon::ctl::RunDir::of(self.key.dir())
    }

    /// Refused when no daemon could serve this stack: the way out is another name or a shorter folder, and never a bug
    /// report.
    pub(crate) fn fits(&self, cfg: &doze_config::Config) -> Result<(), Diagnostic> {
        doze_config::validate::stack_name(cfg)
            .map_err(|e| Diagnostic::new(ids::CONFIG_INVALID, e.to_string()))?;
        let Some(why) = self.run_dir().too_long() else {
            return Ok(());
        };
        let fix = "write data_dir = \"/a/short/folder\" in doze.hcl, or set DOZE_HOME to a shorter folder, or give the project's folder a shorter name";
        Err(Diagnostic::new(ids::DAEMON_REFUSED, why).fix(fix))
    }

    fn client(&self, timeout: Duration) -> Client {
        Client::socket(self.key.socket())
            .named("cli")
            .with_timeout(Some(timeout))
    }

    /// A connection to the daemon, `None` when nothing is listening. A daemon that answers but cannot be talked to
    /// (another protocol) is an error, not "down".
    pub(crate) fn open(&self, timeout: Duration) -> Result<Option<Connection>, Diagnostic> {
        match self.client(timeout).dial() {
            Ok(c) => Ok(Some(c)),
            Err(Error::Connect(_)) => Ok(None),
            Err(Error::NoHello(why)) => Err(self.silent(&why)),
            Err(e) => Err(daemon_error(&e, None)),
        }
    }

    /// The daemon takes a connection and says nothing: `why`.
    fn silent(&self, why: &str) -> Diagnostic {
        let pid = doze_projects::daemon_pid(&self.key).filter(|p| p.alive);
        let (who, stopped) = match pid {
            Some(p) => (
                format!(" (pid {})", p.pid),
                doze_os::identity::stopped(p.pid),
            ),
            None => (String::new(), false),
        };
        let what = format!("doze runs{who} but does not answer: {why}");
        let first = match pid.filter(|_| stopped) {
            Some(p) => format!(
                "it is suspended: kill -CONT {} lets it go on. Or else",
                p.pid
            ),
            None => "try again in a moment; if it stays so,".to_owned(),
        };
        Diagnostic::new(ids::DAEMON_UNREADABLE, what).fix(format!(
            "{first} doze down --now ends it and what it runs: each has 2 s to save, and unsaved data may be lost"
        ))
    }

    /// A connection for reading (status, logs).
    pub(crate) fn read(&self) -> Result<Option<Connection>, Diagnostic> {
        self.open(READ_TIMEOUT)
    }

    /// A connection the command cannot do without; exit 7 when doze is not running this stack.
    pub(crate) fn require(&self, timeout: Duration, what: &str) -> Result<Connection, Diagnostic> {
        self.open(timeout)?.ok_or_else(|| down(what))
    }
}

/// The state folder of `project`: the one its loaded config names (the daemon's `data_dir`, a relative one from where
/// doze runs, as the daemon started from here reads it), or the default place (`<home>/projects/<slug>`) when doze.hcl
/// does not load. Every command that looks in the state folder (`doctor`, `bug` too) finds it here.
pub(crate) fn key_of(
    ctx: &Ctx<'_>,
    project: &Project,
    loaded: Option<&doze_config::Config>,
) -> StackKey {
    match loaded {
        Some(cfg) => StackKey::new(doze_config::paths::clean(&ctx.cwd.join(&cfg.data_dir))),
        None => StackKey::for_config(
            &ctx.home,
            project.source.as_ref().unwrap_or(&project.config),
        ),
    }
}

/// The path the project's slug is taken from: the folder `-c` named, else its doze.hcl.
pub(crate) fn source_of(project: &Project) -> &std::path::Path {
    project.source.as_ref().unwrap_or(&project.config)
}

/// Whether `key` is the default place (`<home>/projects/<slug>`), not a `data_dir` the config names: only there can a
/// legacy folder stand in for it.
pub(crate) fn is_default(ctx: &Ctx<'_>, project: &Project, key: &StackKey) -> bool {
    *key == StackKey::for_config(&ctx.home, source_of(project))
}

/// The stack lock (`run/doze.ctl.lock`), held while `up` starts or boots the stack, `run` starts it and `down`
/// stops it, so none of them races another. Its folder is made when it is missing. Waiting for another holder is said
/// on stderr. So is waiting for one that moves the stack's data: between two of its steps the folder is not there, and the lock
/// of one made meanwhile keeps nobody out. A plan that is there after this was stopped half way.
pub(crate) fn lock(ctx: &mut Ctx<'_>, stack: &Stack) -> Result<StackLock, Diagnostic> {
    loop {
        if let Some(held) = lock_within(ctx, stack, None)? {
            return Ok(held);
        }
    }
}

/// The same for one who does not wait longer than `most`: `None`, somebody has it still.
pub(crate) fn lock_within(
    ctx: &mut Ctx<'_>,
    stack: &Stack,
    most: Option<Duration>,
) -> Result<Option<StackLock>, Diagnostic> {
    let run = stack.run_dir();
    let failed = |e: std::io::Error| {
        Diagnostic::new(
            ids::DAEMON_REFUSED,
            format!(
                "could not take the stack's lock in {}: {e}",
                run.path().display()
            ),
        )
        .fix("check that the doze home is writable")
    };
    let mut said = false;
    let mut say = |waited: &Waited| {
        // A move of its data and a lock that is held are one wait.
        if !std::mem::replace(&mut said, true) || !waited.so_far.is_zero() {
            let _ = writeln!(ctx.err, "{waited}…");
        }
    };
    let dir = stack.key.dir();
    loop {
        // Nothing of it runs meanwhile, and that wait has an end of its own.
        if half_way::is_moving(dir) {
            say(&Waited::now(&run));
            taken_data::wait_for(dir)?;
        }
        let Some(held) = StackLock::take_saying(&run, most, &mut say).map_err(failed)? else {
            return Ok(None);
        };
        // In this order: nobody begins to move it while the lock of the folder that is there is held.
        if !half_way::is_moving(dir) && held.is_of(&run) {
            return Ok(Some(held));
        }
    }
}

/// How long a daemon that hangs up is given to be gone.
const ENDS_WITHIN: Duration = Duration::from_secs(5);

/// The stack lock as `doze up` has it while the stack boots. An image can take half an hour to come, and nothing of the
/// stack is half done meanwhile, so the lock is let go of for that long: a `doze down` elsewhere stops the stack at once.
#[derive(Debug)]
pub(crate) struct BootLock {
    data: PathBuf,
    run: RunDir,
    held: Option<StackLock>,
}

impl BootLock {
    pub(crate) fn of(stack: &Stack, held: StackLock) -> BootLock {
        BootLock {
            data: stack.key.dir().to_path_buf(),
            run: stack.run_dir(),
            held: Some(held),
        }
    }

    /// Whether the boot only waits for an image. When that is over the lock is taken again, unless somebody has it: they
    /// stop the stack, or start it as this does.
    pub(crate) fn is_waiting(&mut self, for_an_image: bool) {
        if for_an_image {
            self.held = None;
        } else if self.held.is_none() {
            self.held = StackLock::try_take(&self.run).ok().flatten();
        }
    }

    /// Whether the daemon, whose connection was cut, was told to stop: somebody has the lock for it, or it took its pid file
    /// with it as it ended. One that crashed did neither.
    pub(crate) fn was_stopped(&self) -> bool {
        let from = Instant::now();
        while from.elapsed() < ENDS_WITHIN {
            let theirs = self.held.is_none() && matches!(StackLock::try_take(&self.run), Ok(None));
            if theirs || !self.run.pid_file().exists() {
                return true;
            }
            let gone = doze_daemon::lock_holder(&self.data) == doze_daemon::LockHolder::Nobody;
            if gone && self.run.pid_file().exists() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    /// Whether the daemon ended on its own terms, or somebody who has the lock is ending it now. A start that a `doze down`
    /// cancels can be answered just before the connection is cut. False at once while nobody else has the lock and it runs.
    pub(crate) fn is_stopped(&self) -> bool {
        let from = Instant::now();
        loop {
            // Asked first: whoever ends the daemon lets go of the lock after it is gone.
            let theirs = self.held.is_none() && matches!(StackLock::try_take(&self.run), Ok(None));
            let gone = doze_daemon::lock_holder(&self.data) == doze_daemon::LockHolder::Nobody;
            if gone && !self.run.pid_file().exists() {
                return true;
            }
            if !theirs || from.elapsed() > ENDS_WITHIN {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// The names in the order given, each once: a name typed twice is acted on once.
pub(crate) fn unique(names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(names.len());
    for n in names {
        if !out.contains(n) {
            out.push(n.clone());
        }
    }
    out
}

/// "doze is not running", for a command that needs it to be (exit 7).
pub(crate) fn down(what: &str) -> Diagnostic {
    Diagnostic::new(
        ids::DAEMON_DOWN,
        format!("{what} needs the stack running, and doze is not running it"),
    )
    .fix("doze up")
}

/// What the daemon said, as a diagnostic: its words, its kind as the exit class. Its first line is the message and
/// each further line a note: a module that refuses a block names each problem on a line of its own. A second line
/// `fix: …` is what to do, from who knows better than the kind of error does.
pub(crate) fn daemon_error(e: &Error, subject: Option<&str>) -> Diagnostic {
    let text = e.to_string();
    let mut lines = text.lines();
    let first = lines.next().unwrap_or_default();
    let mut d = refusal(e, subject, first);
    let mut lines = lines.map(str::trim_end).peekable();
    // The first alone: what follows may be a program's own output.
    if let Some(fix) = lines.next_if(|l| l.starts_with("fix: ")) {
        d = d.fix(fix.trim_start_matches("fix: "));
    }
    lines.filter(|l| !l.is_empty()).fold(d, Diagnostic::note)
}

fn refusal(e: &Error, subject: Option<&str>, first: &str) -> Diagnostic {
    let what = subject.map_or_else(|| "this".to_owned(), str::to_owned);
    let words = match subject {
        Some(s) => format!("{s}: {first}"),
        None => first.to_owned(),
    };
    match e.code() {
        Some(fault::NOT_FOUND) => Diagnostic::new(ids::NO_SUCH_SERVICE, words).fix("doze status"),
        // Its own time was over, which no `--timeout` of a command makes longer.
        Some(fault::TIMEOUT) => Diagnostic::new(ids::TOO_SLOW, words).fix(match subject {
            Some(name) => {
                format!("doze logs {name} says why · `ready_timeout` in doze.hcl gives it longer")
            }
            None => {
                "doze status says what it waits for · `ready_timeout` in doze.hcl gives it longer"
                    .to_owned()
            }
        }),
        Some(fault::DAEMON_DOWN) => down(&what),
        Some(fault::NEEDS_CONFIRMATION) => Diagnostic::new(ids::NEEDS_YES, words).fix("-y"),
        _ => match e {
            Error::Timeout(_) => Diagnostic::new(ids::TOO_SLOW, words)
                .note("the daemon may still finish it")
                .fix("doze status · --timeout gives it longer"),
            Error::Daemon { .. } => Diagnostic::new(ids::DAEMON_REFUSED, words),
            // So many at once are soon gone again, and the stack is well.
            Error::Refused(why) if why.contains("control connections") => {
                Diagnostic::new(ids::DAEMON_UNREADABLE, words).fix("try again in a few seconds")
            }
            _ => Diagnostic::new(ids::DAEMON_UNREADABLE, words).fix("doze down, then doze up"),
        },
    }
}

/// The snapshot, or what kept the daemon from giving it.
pub(crate) fn snapshot(c: &Connection) -> Result<Snapshot, Diagnostic> {
    c.snapshot().map_err(|e| daemon_error(&e, None))
}

/// The instances the config declares, in the daemon's order. An older daemon also reports instances added at run
/// time (`declared: false`); the stack's own views (status, the name checks) are about what doze.hcl says, as Go's are.
pub(crate) fn declared(snap: &Snapshot) -> impl Iterator<Item = &InstanceView> {
    snap.instances.iter().filter(|v| v.declared)
}

/// Every name is one the stack declares; exit 4 naming what it does declare otherwise.
pub(crate) fn check_names(snap: &Snapshot, names: &[String]) -> Result<(), Diagnostic> {
    let all: Vec<String> = declared(snap).map(|v| v.name.clone()).collect();
    check_declared(&all, names)
}

/// Every name is one of `all` (what doze.hcl, or the daemon, says the stack declares); exit 4 otherwise.
pub(crate) fn check_declared(all: &[String], names: &[String]) -> Result<(), Diagnostic> {
    match names.iter().find(|n| !all.contains(n)) {
        Some(missing) => Err(not_in(all, missing)),
        None => Ok(()),
    }
}

/// "the stack has no service called …", with the ones it has.
pub(crate) fn not_declared(snap: &Snapshot, name: &str) -> Diagnostic {
    let all: Vec<String> = declared(snap).map(|v| v.name.clone()).collect();
    not_in(&all, name)
}

/// What to do about a stack that declares nothing.
pub(crate) const ADD_ONE: &str = "write one in doze.hcl, such as container \"db\" { image = \"postgres:18\" … }; whole ones, to copy, are at https://doze-dev.com/recipes/";

/// "the stack has no service called …", with the ones it has (`owned`).
pub(crate) fn not_in(owned: &[String], name: &str) -> Diagnostic {
    let all: Vec<&str> = owned.iter().map(String::as_str).collect();
    let d = Diagnostic::new(
        ids::NO_SUCH_SERVICE,
        format!("the stack has no service called {name:?}"),
    );
    // A typo gets the name it is closest to, first (as clap does for commands).
    let d = match crate::suggest::nearest(name, owned) {
        Some(near) => d.note(format!("did you mean {near:?}?")),
        None => d,
    };
    if all.is_empty() {
        d.note("it declares none").fix(ADD_ONE)
    } else {
        d.note(format!("it has {}", all.join(", ")))
            .fix("doze status")
    }
}

/// The named ones, or with no names every one doze.hcl does not turn off, tasks too, in Go's order (Go's
/// `targetsOrAll`).
pub(crate) fn targets(snap: &Snapshot, names: &[String]) -> Result<Vec<String>, Diagnostic> {
    if names.is_empty() {
        let all = crate::cmd::status::go_order(declared(snap).cloned().collect());
        return Ok(all
            .into_iter()
            .filter(|v| !v.paused)
            .map(|v| v.name)
            .collect());
    }
    check_names(snap, names)?;
    Ok(names.to_vec())
}

/// With doze stopped, every name is one doze.hcl declares (read offline), as Go checks names before anything else;
/// exit 4 with the nearest declared name, exit 5 when the config itself has a mistake (with no names too: Go reads
/// doze.hcl before anything). Gives every declared name, in doze.hcl's order.
pub(crate) fn check_offline(stack: &Stack, names: &[String]) -> Result<Vec<String>, Diagnostic> {
    let cfg = stack.loader.shape(&stack.project)?;
    let all = crate::cmd::declared::names(&cfg);
    check_declared(&all, names)?;
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A block's own time is over; a command's `--timeout` is another one.
    #[test]
    fn what_took_too_long_names_the_time_that_was_over() {
        let late = Error::Daemon {
            message: "db not ready within 8 s: port 5432 does not listen".into(),
            code: fault::TIMEOUT.into(),
        };
        for subject in [Some("db"), None] {
            let fix = daemon_error(&late, subject).fix.unwrap();
            assert!(fix.contains("`ready_timeout` in doze.hcl"), "{fix}");
            assert!(!fix.contains("--timeout"), "{fix}");
        }
        let command = Error::Timeout(Duration::from_secs(1));
        let fix = daemon_error(&command, None).fix.unwrap();
        assert!(fix.contains("--timeout"), "{fix}");
    }

    #[test]
    fn each_line_after_the_daemons_first_is_a_note() {
        let e = Error::Daemon {
            message:
                "the recorddb block `recorddb` is not valid\nencoding: it is fixed (leave it out)\n"
                    .into(),
            code: String::new(),
        };
        let d = daemon_error(&e, Some("recorddb"));
        assert_eq!(d.id, ids::DAEMON_REFUSED);
        assert_eq!(
            d.message,
            "recorddb: the recorddb block `recorddb` is not valid"
        );
        assert_eq!(d.notes, ["encoding: it is fixed (leave it out)"]);
        // What to do, from who knows it; a line further down can be a program's own.
        let known = Error::Daemon {
            message: "pulling postgrs: there is no such image\nfix: did you mean postgres?\nfix: not this".into(),
            code: String::new(),
        };
        let d = daemon_error(&known, Some("db"));
        assert_eq!(d.message, "db: pulling postgrs: there is no such image");
        assert_eq!(d.fix.as_deref(), Some("did you mean postgres?"));
        assert_eq!(d.notes, ["fix: not this"]);
        let one = Error::Daemon {
            message: "no such thing".into(),
            code: String::new(),
        };
        let d = daemon_error(&one, None);
        assert_eq!((d.message.as_str(), d.notes.len()), ("no such thing", 0));
        let known = Error::Daemon {
            message:
                "it listens on 1, not on 2\nfix: write port = 1\nfix: a line of its own output"
                    .into(),
            code: String::new(),
        };
        let d = daemon_error(&known, None);
        assert_eq!(d.fix.as_deref(), Some("write port = 1"));
        assert_eq!(d.notes, ["fix: a line of its own output"]);
    }
}
