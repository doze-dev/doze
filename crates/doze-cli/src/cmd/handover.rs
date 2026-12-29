//! `doze update`'s hand-over: each stack whose daemon still runs the old doze moves to the new one. Under the stack's
//! lock, what is awake is read from its daemon, the new doze is asked whether it starts the stack's doze.hcl
//! ([`accepts`]; when it does not, the old daemon runs on), the daemon is stopped as `down` stops it (its exact pid,
//! only while it is still the daemon), a new one is started from the new doze with the doze.hcl its record names (as
//! `up` starts it), and what was awake is woken again.
//!
//! The services stop for that moment: a hand-over that keeps them running needs the daemon to pass its listeners on,
//! which it does not do yet. The new daemon has this command's environment, so `--var`s the stack
//! was started with are not carried over; the result says to `doze up` again for those.

use crate::cmd::first_start_waits::{self, Cut};
use crate::cmd::{accepts, down};
use doze_control::{Client, Connection, Snapshot, Verb};
use doze_daemon::ctl::{self, RunDir, StackLock};
use doze_projects::StackKey;
use doze_projects::moves::Held;
use serde::Serialize;
use std::path::Path;
use std::time::Duration;

const ASK: Duration = Duration::from_secs(30);
/// How long another doze that starts or stops a stack is waited for.
const LOCK_WAIT: Duration = Duration::from_secs(30);

/// Why `exe` is not handed the stacks, or `None` when it runs and is this doze: `doze --json version` answers with
/// the envelope and a version. An older doze cannot (the Go one exits with "unknown flag: --json").
fn refused(exe: &Path) -> Option<String> {
    doze_control::skew::ask(exe).is_none().then(|| {
        format!(
            "{} does not run as this doze (doze --json version did not answer; an older doze cannot); nothing was stopped",
            exe.display()
        )
    })
}

/// One stack's hand-over.
#[derive(Debug, Serialize)]
pub struct Moved {
    /// The stack's name (its folder's when none was recorded).
    pub stack: String,
    /// Whether it runs on the new doze now.
    pub moved: bool,
    /// What was woken again, or why it was not moved.
    pub detail: String,
}

/// What a stack's new daemon woke again.
enum Woke {
    All(Vec<String>),
    /// The new daemon runs; this wake failed.
    Partly(String),
}

/// Moves every running stack under `home` to the doze at `exe`. Nothing is stopped unless `exe` runs and is this
/// doze (`doze --json version` answers with its envelope): a broken install must not take the stacks down, and an
/// older doze (the Go one cannot answer `--json`) is never handed a stack. After a stack whose new daemon did not
/// start, the rest are left on the old doze. The daemon of shared containers is no stack: the next one that starts is the new
/// doze's.
pub(crate) fn all(home: &Path, exe: &Path) -> Vec<Moved> {
    let mut halted = refused(exe);
    let mut out = Vec::new();
    for r in doze_projects::shared::stacks_running(home) {
        let stack = doze_projects::load(r.key.dir())
            .ok()
            .flatten()
            .map(|p| p.name)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| r.key.slug());
        // Checked before `one` runs: once halted, no other stack is touched.
        let result = match &halted {
            Some(why) => Err(Stop::Before(format!("left on the old doze: {why}"))),
            None => one(&r.key, exe, home),
        };
        let (moved, detail) = match result {
            Ok(Woke::All(w)) if w.is_empty() => (true, "nothing was awake".into()),
            Ok(Woke::All(w)) => (true, format!("woken again: {}", w.join(", "))),
            Ok(Woke::Partly(why)) => (true, why),
            Err(Stop::Before(why)) => (false, why),
            Err(Stop::After(why)) => {
                halted = Some(format!("{stack}'s new daemon did not start"));
                (false, why)
            }
        };
        out.push(Moved {
            stack,
            moved,
            detail,
        });
    }
    out
}

/// Why a stack was not moved: before its daemon was stopped (it runs on), or after (it is stopped).
enum Stop {
    Before(String),
    After(String),
}

/// The doze.hcl the stack's record names, or its folder when all of that is read.
fn recorded(key: &StackKey) -> Result<String, Stop> {
    doze_projects::load(key.dir())
        .ok()
        .flatten()
        .filter(|p| !p.config.is_empty())
        .map(|p| p.starts_with().to_string_lossy().into_owned())
        .ok_or_else(|| {
            Stop::Before(
                "its record names no doze.hcl to start it with; doze down, then doze up, moves it"
                    .into(),
            )
        })
}

/// Stops the stack's daemon and starts it again from `exe`, a stack of the doze home `home`; what it woke again. The
/// daemon runs on when `exe` would not start the stack.
fn one(key: &StackKey, exe: &Path, home: &Path) -> Result<Woke, Stop> {
    let config = recorded(key)?;
    let run = RunDir::of(key.dir());
    let mut who = String::new();
    let lock = StackLock::take_saying(&run, Some(LOCK_WAIT), &mut |w| who = w.to_string())
        .map_err(|e| Stop::Before(format!("could not take its lock: {e}")))?
        .ok_or_else(|| Stop::Before(format!("another doze is at work on it: {who}")))?;
    let client = Client::socket(key.socket())
        .named("cli")
        .with_timeout(Some(ASK));
    let silent = |e| Stop::Before(format!("its daemon did not answer: {e}"));
    let conn = client.dial().map_err(silent)?;
    let snap = conn.snapshot().map_err(silent)?;
    not_cut(&conn, &snap)?;
    let awake: Vec<String> = snap
        .instances
        .iter()
        .filter(|v| v.declared && crate::cmd::status::awake(&v.state))
        .map(|v| v.name.clone())
        .collect();
    whose(key, Path::new(&config))?;
    let pid = down::identify(key).ok_or_else(|| {
        Stop::Before("its pid file names no daemon doze started; it was left running".into())
    })?;
    accepts::ask(exe, home, Path::new(&config), accepts::LIMIT)
        .map_err(|why| Stop::Before(format!("{why}; nothing was stopped")))?;
    // The new doze took a moment to answer.
    not_cut(&conn, &conn.snapshot().map_err(silent)?)?;
    if !down::stop(key, pid, &mut |_| {}).map_err(|d| Stop::Before(d.message))? {
        return Err(Stop::Before(
            "its daemon is another user's; it was left running".into(),
        ));
    }
    down::clear(&down::leftovers(key));
    // A stack an older doze ran from a folder named the old way (#186): the new doze looks for it under its new name.
    // Its folder is moved there now, stopped and still under its lock (the new daemon would find that lock held and
    // leave it); the new daemon starts in the new folder.
    let adopted = adopt_for_new_doze(key, Path::new(&config), lock);
    let (key, note, mut held) = adopted.map_err(Stop::After)?;
    // Its daemon lock is the new daemon's to take: let go once the folder is moved (the stack lock stays held).
    held.only_given();
    let run = RunDir::of(key.dir());
    let client = Client::socket(key.socket())
        .named("cli")
        .with_timeout(Some(ASK));
    let start = ctl::Start {
        exe,
        config: Path::new(&config),
        vars: &[],
        asleep: false,
        in_its_place: false,
    };
    // As `doze up` does it: the first that a doze from before this has of it. The start is what matters here.
    let _ = doze_projects::update(key.dir(), |p| {
        p.is_at(Path::new(&config));
    });
    ctl::start(&run, &start).map_err(|e| {
        Stop::After(format!(
            "stopped, and the new doze did not start: {e}; doze up starts it"
        ))
    })?;
    let conn = client
        .dial()
        .map_err(|e| Stop::After(format!("started, and did not answer: {e}")))?;
    for name in &awake {
        if let Err(e) = conn.run_verb(Verb::Up, name) {
            return Ok(Woke::Partly(format!("waking {name} again failed: {e}")));
        }
    }
    match note {
        Some(line) => Ok(Woke::Partly(line)),
        None => Ok(Woke::All(awake)),
    }
}

/// How that is said.
pub(super) const NOT_CUT: &str = "left on the old doze: moving it would cut the first start of";

/// Nobody asked for a stop: a first start that is at work goes on, on the old doze.
fn not_cut(conn: &Connection, snap: &Snapshot) -> Result<(), Stop> {
    match first_start_waits::cut_by_a_stop(conn, snap).first() {
        Some(Cut { name, why }) => Err(Stop::Before(format!(
            "{NOT_CUT} {name} ({why}); doze up moves it once that is over"
        ))),
        None => Ok(()),
    }
}

/// Nobody is there to say whose the state folder is when its record does not, and a new doze would start empty beside it.
fn whose(key: &StackKey, config: &Path) -> Result<(), Stop> {
    if doze_projects::legacy::may_be_anothers(key, config) {
        return Err(Stop::Before(format!(
            "its state folder {} has an old name and may be another folder's; it was left running. doze up --take-data in \
             its folder moves it and starts it",
            key.dir().display()
        )));
    }
    Ok(())
}

/// Where the stopped stack at `key` (config `config`) is started from the new doze: its new state folder, the legacy
/// one moved there when it can be (the daemon lock taken for the move is returned, for the caller to let go). A
/// legacy folder that is another project's is said, and the stack starts in its new folder. One that is this
/// project's but held (a process it recorded still runs, a lock is held, the move failed) is `Err` with what holds
/// it: the stack is left stopped, never started in an empty folder beside its state.
type Adopted = (StackKey, Option<String>, Held);

fn adopt_for_new_doze(key: &StackKey, config: &Path, lock: StackLock) -> Result<Adopted, String> {
    use doze_projects::legacy::{Legacy, Opts};
    let held = Held::given(lock);
    let Some(home) = key.dir().parent().and_then(Path::parent) else {
        return Ok((key.clone(), None, held));
    };
    let new = StackKey::for_config(home, config);
    if new == *key {
        return Ok((key.clone(), None, held));
    }
    let opts = Opts {
        legacy_ctl_held: true,
        ..Opts::default()
    };
    let (note, held) = match doze_projects::legacy::adopt_with(home, config, opts, held) {
        (Some(Legacy::Left { why, key: at }), _) if why.ours() => {
            let line = Legacy::Left { key: at, why }.line();
            return Err(format!(
                "stopped, and not started again: {line}; doze up moves it and starts it once that is clear"
            ));
        }
        (Some(found @ Legacy::Adopted { aside: Some(_), .. }), held) => (Some(found.line()), held),
        (Some(Legacy::Adopted { .. }) | None, held) => (None, held),
        (Some(left), held) => (Some(left.line()), held),
    };
    if held.has_given() {
        return Ok((new, note, held));
    }
    // It was let go of for the move: taken again, in the folder that it is now.
    match StackLock::take(&RunDir::of(new.dir())) {
        Ok(lock) => Ok((new, note, Held::given(lock))),
        Err(e) => Err(format!(
            "stopped, its state moved to {}, and not started again: the lock there could not be taken ({e}); doze up \
             starts it",
            new.dir().display()
        )),
    }
}
