//! The daemon's lifecycle from the outside (Go's `internal/daemonctl`): start it detached (`doze __daemon`, a session
//! of its own, its output to `doze.log`), wait for its control socket, find it by its pid file, stop it, and the stack
//! lock that `up` and `down` take so two of them never start or stop one stack at once. Callers print; these return
//! values and errors.
//!
//! The layout is Go's, under a stack's run folder (`<home>/projects/<slug>/run`): `doze.admin.sock`, `doze.pid` (the
//! pid on line one), `doze.log` and `blocks.json` (the blocks the daemon started with, for `doze sync`). The lock is the Rust doze's own (`doze.ctl.lock`, an advisory lock the OS drops
//! when its holder dies); Go had none.

use doze_order::{Keyed, TryKeyed};
use doze_os::fs::Opened;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The hidden argument the daemon runs under (Go's `doze __daemon --config <path>`).
pub const ARG: &str = "__daemon";

/// How long a start waits for the socket while the daemon says nothing (Go's 100 × 100 ms, from the start): a daemon
/// that writes a line to its log has that long again from the line.
const START_WAIT: Duration = Duration::from_secs(10);

// A daemon that is stopping what an earlier one left writes a line this often, and must not be taken for one that
// hangs.
const _: () = assert!(doze_engine::leftovers::SAY_EVERY.as_secs() * 2 < START_WAIT.as_secs());

/// How long a start waits while the daemon's `__fetch` child says a download is under way (a fresh doze home fetches
/// each module before the daemon serves) and nothing more: as long as the daemon itself gives the child, after which it
/// fails the download and exits, which the start sees.
const DOWNLOAD_WAIT: Duration = doze_fetch::child::CHILD_SILENT;

/// The longest a start waits in all, however busy the daemon says it is, but for its downloads: those take as long as the
/// line needs.
const START_CEILING: Duration = Duration::from_secs(30 * 60);

/// A stack's run folder and the files in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunDir(PathBuf);

impl RunDir {
    /// The run folder of the stack whose data folder is `data_dir` (`<data_dir>/run`).
    pub fn of(data_dir: &Path) -> RunDir {
        RunDir(data_dir.join("run"))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The control socket (Go's `ControlSocketPath`).
    pub fn socket(&self) -> PathBuf {
        self.0.join("doze.admin.sock")
    }

    /// Why no daemon can serve from this folder: its control socket's path is longer than the system takes.
    pub fn too_long(&self) -> Option<String> {
        let socket = self.socket();
        let len = doze_os::local::too_long(&socket)?;
        let most = doze_os::local::MAX_PATH;
        Some(format!(
            "the path of this stack's control socket is {} bytes too long: {} is {len} bytes, and this system takes {most} at most",
            len - most,
            socket.display()
        ))
    }

    /// The pid file (Go's `PidFilePath`): the pid, then a newline.
    pub fn pid_file(&self) -> PathBuf {
        self.0.join("doze.pid")
    }

    /// The daemon's log (Go's `LogFilePath`).
    pub fn log_file(&self) -> PathBuf {
        self.0.join("doze.log")
    }

    pub fn lock_file(&self) -> PathBuf {
        self.0.join("doze.ctl.lock")
    }

    /// The blocks the daemon started with (Go's `daemon.BlocksFile`).
    pub fn blocks_file(&self) -> PathBuf {
        self.0.join("blocks.json")
    }

    /// The stack-wide settings the daemon started with: a line `defaults <print>` each.
    fn settings_file(&self) -> PathBuf {
        self.0.join("settings.prints")
    }

    /// What doze.hcl was read from: a line `<print> env NAME` each.
    fn inputs_file(&self) -> PathBuf {
        self.0.join("inputs.prints")
    }
}

/// Records what `cfg` has the daemon run, as it starts with it: the stack-wide settings' prints, and (Go's
/// `recordBlocks`) each block's kind, type and fingerprint, in Go's shape (`{"<name>": {"kind", "type", "fp"}}`), with
/// the print of its `url` when it writes one. The daemon reads doze.hcl when it starts, and after that only its `url`s
/// and outputs again (`reread`, which writes this anew), so `doze up` and `doze sync` compare the file as it is now
/// with this and say what differs and what applying it restarts. Written from doze.hcl's shape (read without modules), the way the CLI reads it, so the two prints are
/// made the same way.
pub fn write_record(run: &RunDir, cfg: &doze_config::Config) -> io::Result<()> {
    let settings: String = cfg
        .setting_prints()
        .into_iter()
        .map(|(name, print)| format!("{name} {print}\n"))
        .collect();
    // Prints of values, passwords among them, that a guess can be tried against.
    let private = doze_os::fs::write_private;
    private(&run.settings_file(), settings.as_bytes())?;
    let inputs = cfg.inputs.iter();
    let inputs: String = inputs
        .map(|(of, print)| format!("{print} {of}\n"))
        .collect();
    private(&run.inputs_file(), inputs.as_bytes())?;
    let mut map = serde_json::Map::new();
    map.extend(cfg.block_fingerprints().into_iter().map(|(name, p)| {
        let mut entry =
            serde_json::json!({ "kind": p.kind.as_str(), "type": p.ty, "fp": p.fingerprint });
        if let Some(e) = entry.as_object_mut().filter(|_| !p.url.is_empty()) {
            e.insert("url".into(), p.url.into());
        }
        if let Some(e) = entry.as_object_mut().filter(|_| !p.makes.is_empty()) {
            e.insert("makes".into(), p.makes.into());
        }
        (name, entry)
    }));
    let text =
        serde_json::to_string_pretty(&serde_json::Value::Object(map)).map_err(io::Error::other)?;
    private(&run.blocks_file(), text.as_bytes())
}

/// The print of each stack-wide setting the running daemon started with, by its name; `None` when there is no record (a
/// daemon from before it), which is not compared, as nothing says what that one runs with.
pub fn settings(run: &RunDir) -> Option<std::collections::BTreeMap<String, String>> {
    let text = std::fs::read_to_string(run.settings_file()).ok()?;
    text.lines()
        .map(|l| l.split_once(' ').ok_or(()))
        .map(|l| l.map(|(name, print)| (name.to_owned(), print.to_owned())))
        .try_keyed()
        .ok()
}

/// What the running daemon read its doze.hcl from; `None` when there is no record (a daemon from before it).
pub fn inputs(run: &RunDir) -> Option<doze_config::inputs::Inputs> {
    let text = std::fs::read_to_string(run.inputs_file()).ok()?;
    let lines = text.lines().filter_map(|l| l.split_once(' '));
    Some(
        lines
            .map(|(print, of)| (of.to_owned(), print.to_owned()))
            .keyed(),
    )
}

/// The blocks the running daemon started with, by name; `None` when there is no record, or it is not one (a Go
/// daemon's prints are made another way, so a caller that knows the daemon is Go's does not compare them).
pub fn blocks(run: &RunDir) -> Option<std::collections::BTreeMap<String, doze_config::BlockPrint>> {
    let text = std::fs::read_to_string(run.blocks_file()).ok()?;
    let serde_json::Value::Object(map) = serde_json::from_slice(text.as_bytes()).ok()? else {
        return None;
    };
    map.into_iter()
        .map(|(name, v)| {
            let field = |k: &str| v.get(k).and_then(serde_json::Value::as_str);
            let print = doze_config::BlockPrint {
                kind: doze_config::Kind::parse(field("kind")?)?,
                ty: field("type").unwrap_or_default().to_owned(),
                fingerprint: field("fp")?.to_owned(),
                url: field("url").unwrap_or_default().to_owned(),
                makes: v
                    .get("makes")
                    .and_then(serde_json::Value::as_array)
                    .map(|all| all.iter().filter_map(|m| m.as_str()))
                    .into_iter()
                    .flatten()
                    .map(str::to_owned)
                    .collect(),
            };
            Some((name, print))
        })
        .map(|entry| entry.ok_or(()))
        .try_keyed()
        .ok()
}

/// Whether a daemon accepts control connections here (Go's `Running`).
pub fn running(run: &RunDir) -> bool {
    doze_os::local::LocalStream::connect(&run.socket()).is_ok()
}

/// The running daemon's pid, or `None` (Go's `Pid`: line one of the pid file, and alive).
pub fn pid(run: &RunDir) -> Option<u32> {
    let raw = std::fs::read_to_string(run.pid_file()).ok()?;
    let pid: u32 = raw.lines().next()?.trim().parse().ok()?;
    (pid > 0 && doze_os::process::alive(pid)).then_some(pid)
}

/// Writes this process's pid file (the daemon does, just before its socket answers), whole or not at all: it is written
/// beside and renamed into place, so a reader never sees it created but still empty.
pub fn write_pid(run: &RunDir) -> io::Result<()> {
    let file = run.pid_file();
    let tmp = file.with_extension("pid.tmp");
    std::fs::write(&tmp, format!("{}\n", std::process::id()))?;
    std::fs::rename(&tmp, &file)
}

/// What a start needs.
#[derive(Debug, Clone)]
pub struct Start<'a> {
    /// The doze executable (it runs itself as `doze __daemon`).
    pub exe: &'a Path,
    /// The stack's doze.hcl, absolute.
    pub config: &'a Path,
    /// `--var` overrides: the daemon gets them as `DOZE_VAR_<name>` (never on its command line, where `ps` shows
    /// them), as Go's `daemonEnv` did.
    pub vars: &'a [(String, String)],
    /// Nobody is there who would use it soon ([`crate::asleep`]).
    pub asleep: bool,
    /// It takes the place of one that brought the project back after a restart ([`crate::came_back`]).
    pub in_its_place: bool,
}

/// Starts the daemon detached and waits for its socket (Go's `Start`); its pid. On a failed start the error quotes the
/// end of its log.
pub fn start(run: &RunDir, s: &Start<'_>) -> Result<u32, String> {
    start_relaying(run, s, &mut |_| {})
}

/// [`start`], handing `say` each line the daemon writes to its log while it is waited for: a first start on a fresh
/// doze home fetches the stack's modules before the daemon serves, and the person waiting should see why.
///
/// The wait is for progress, not for a fixed time (Go gave up after 10 s, which a module download on a slow network
/// outlasts): a daemon that has written nothing for `START_WAIT` has failed to start, unless its `__fetch` child said
/// a download is under way ([`doze_fetch::child::busy`]), which it is given `DOWNLOAD_WAIT` for; and one
/// that downloads nothing is not waited for past `START_CEILING`. A daemon that exits is reported at once, with how it ended.
pub fn start_relaying(
    run: &RunDir,
    s: &Start<'_>,
    say: &mut dyn FnMut(&str),
) -> Result<u32, String> {
    spawn(run, s, say, |_| {}).map_err(NotUp::said)
}

/// Why a daemon that was started does not serve.
#[derive(Debug)]
pub(crate) enum NotUp {
    /// It was told to stop, and did, before it was seen to serve: another start may well do.
    Stopped(String),
    Failed(String),
}

impl NotUp {
    pub(crate) fn said(self) -> String {
        match self {
            NotUp::Stopped(why) | NotUp::Failed(why) => why,
        }
    }
}

impl From<String> for NotUp {
    fn from(why: String) -> NotUp {
        NotUp::Failed(why)
    }
}

/// [`start_relaying`] for a daemon that outlives the stack whose daemon this process is, and has nothing to do with it:
/// it gets none of that stack's environment but what any program needs ([`crate::share::passed`]), and is not in its folder.
/// `home` is the doze home it is of.
pub(crate) fn start_apart(
    run: &RunDir,
    s: &Start<'_>,
    home: &Path,
    say: &mut dyn FnMut(&str),
) -> Result<u32, NotUp> {
    spawn(run, s, say, |cmd| {
        cmd.env_clear();
        cmd.envs(crate::share::passed(std::env::vars_os()));
        // Told by variables of cargo's, which are not passed on.
        if doze_os::guard::under_test() {
            cmd.env(doze_os::guard::UNDER_TEST, "1");
        }
        cmd.env(doze_os::home::HOME_ENV, home);
        cmd.current_dir(run.path());
    })
}

fn spawn(
    run: &RunDir,
    s: &Start<'_>,
    say: &mut dyn FnMut(&str),
    apart: impl FnOnce(&mut std::process::Command),
) -> Result<u32, NotUp> {
    if let Some(why) = run.too_long() {
        return Err(why.into());
    }
    doze_os::fs::private_dir(run.path())
        .map_err(|e| format!("creating {}: {e}", run.path().display()))?;
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(run.log_file())
        .map_err(|e| format!("opening {}: {e}", run.log_file().display()))?;
    // This start's lines are the ones after what earlier daemons wrote.
    let mut lines = LogLines::from_end(run.log_file());
    let err = log.try_clone().map_err(|e| e.to_string())?;
    let mut cmd = std::process::Command::new(s.exe);
    cmd.arg(ARG)
        .arg("--config")
        .arg(s.config)
        .args(s.asleep.then_some(crate::asleep::ARG))
        .args(s.in_its_place.then_some(crate::came_back::ARG))
        .stdin(std::process::Stdio::null())
        .stdout(log)
        .stderr(err);
    apart(&mut cmd);
    for (k, v) in s.vars {
        cmd.env(format!("DOZE_VAR_{k}"), v);
    }
    let mut child =
        doze_os::detach::spawn_detached_child(cmd).map_err(|e| format!("starting daemon: {e}"))?;
    let up = wait_up(run, &mut child, &mut lines, say);
    // Reaped by a thread of this process if it ends while this process still runs (the desktop app runs long), as
    // `spawn_detached` does; one that ended already was reaped by the wait.
    let reaper = std::thread::Builder::new()
        .name("doze-reap".into())
        .spawn(move || child.wait().map(drop));
    drop(reaper);
    up
}

/// Whether the daemon this start spawned still runs: its own exit status, asked of the child (`waitpid`), not
/// whether its pid answers a signal, which another process may have taken once it was reaped. `Err` how it ended.
fn still_running(child: &mut std::process::Child) -> Result<(), String> {
    match child.try_wait() {
        Ok(None) => Ok(()),
        Ok(Some(status)) => Err(doze_os::process::exit_error(&status)),
        // It cannot be waited for (a host program that ignores SIGCHLD reaps its children itself): its pid is all
        // there is.
        Err(_) if doze_os::process::alive(child.id()) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

/// Waits for the daemon `child` (this start's) to serve, relaying its log (see [`start_relaying`]); its pid.
fn wait_up(
    run: &RunDir,
    child: &mut std::process::Child,
    lines: &mut LogLines,
    say: &mut dyn FnMut(&str),
) -> Result<u32, NotUp> {
    let pid = child.id();
    let t = Instant::now();
    let mut said = Instant::now();
    let mut downloads = 0usize;
    loop {
        // Up means answering and named in the pid file: what runs next (`down`, the app) finds the
        // daemon by it.
        if running(run) && self::pid(run).is_some() {
            return Ok(pid);
        }
        for line in lines.read() {
            said = Instant::now();
            match doze_fetch::child::busy(&line) {
                Some(true) => downloads += 1,
                Some(false) => downloads = downloads.saturating_sub(1),
                None => {}
            }
            say(&line);
        }
        if let Err(how) = still_running(child) {
            // What it wrote as it went.
            for line in lines.read() {
                say(&line);
            }
            let why = format!(
                "daemon (pid {pid}) exited during startup ({how}): {}",
                this_start(lines)
            );
            // A daemon ends well only when it was told to.
            return Err(match child.try_wait() {
                Ok(Some(status)) if status.success() => NotUp::Stopped(why),
                _ => NotUp::Failed(why),
            });
        }
        let quiet = if downloads > 0 {
            DOWNLOAD_WAIT
        } else {
            START_WAIT
        };
        if said.elapsed() >= quiet || (downloads == 0 && t.elapsed() >= START_CEILING) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let why = if downloads == 0 && t.elapsed() >= START_CEILING {
        format!("did not come up within {}", secs(START_CEILING))
    } else if downloads > 0 {
        format!(
            "did not come up: a download it started said nothing for {}",
            secs(DOWNLOAD_WAIT)
        )
    } else if lines.seen == 0 {
        format!("did not come up: it wrote nothing for {}", secs(START_WAIT))
    } else {
        format!(
            "did not come up: it wrote nothing more for {}",
            secs(START_WAIT)
        )
    };
    Err(format!(
        "daemon (pid {pid}, still running) {why}; {}\n(full log: {})",
        this_start(lines),
        run.log_file().display()
    )
    .into())
}

/// A wait in words: `10s`, `11m`.
fn secs(d: Duration) -> String {
    match d.as_secs() {
        s if s >= 120 && s % 60 == 0 => format!("{}m", s / 60),
        s => format!("{s}s"),
    }
}

/// What this start's daemon wrote, for an error: its last lines, or that it wrote none (an empty "recent log" under
/// the error said nothing).
fn this_start(lines: &LogLines) -> String {
    if lines.seen == 0 {
        return "its log has nothing from this start".into();
    }
    let last: Vec<&str> = lines.last.iter().map(String::as_str).collect();
    format!("recent log:\n{}", last.join("\n"))
}

/// The complete lines a log gains, read from where it ended (a partial last line waits for its end).
#[derive(Debug)]
struct LogLines {
    path: PathBuf,
    offset: u64,
    pending: Vec<u8>,
    /// How many lines were read.
    seen: usize,
    /// The last [`LogLines::KEEP`] of them.
    last: std::collections::VecDeque<String>,
}

impl LogLines {
    const KEEP: usize = 15;

    fn from_end(path: PathBuf) -> LogLines {
        let offset = std::fs::metadata(&path).map_or(0, |m| m.len());
        LogLines {
            path,
            offset,
            pending: Vec::new(),
            seen: 0,
            last: std::collections::VecDeque::new(),
        }
    }

    fn read(&mut self) -> Vec<String> {
        use std::io::{Read as _, Seek as _};
        let Ok(mut f) = std::fs::File::open(&self.path) else {
            return Vec::new();
        };
        let mut buf = Vec::new();
        if f.seek(io::SeekFrom::Start(self.offset)).is_err() || f.read_to_end(&mut buf).is_err() {
            return Vec::new();
        }
        self.offset += buf.len() as u64;
        self.pending.extend_from_slice(&buf);
        let Some(last) = self.pending.iter().rposition(|b| *b == b'\n') else {
            return Vec::new();
        };
        let rest = self.pending.split_off(last + 1);
        let done = std::mem::replace(&mut self.pending, rest);
        let lines: Vec<String> = String::from_utf8_lossy(&done)
            .split('\n')
            .map(|l| l.trim_end_matches('\r'))
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect();
        self.seen += lines.len();
        for l in &lines {
            if self.last.len() == LogLines::KEEP {
                self.last.pop_front();
            }
            self.last.push_back(l.clone());
        }
        lines
    }
}

/// The last `n` lines of the daemon's log (Go's `TailLog`).
pub fn tail_log(run: &RunDir, n: usize) -> String {
    let Ok(text) = std::fs::read_to_string(run.log_file()) else {
        return "(no log available)".into();
    };
    let lines: Vec<&str> = text.trim_end_matches('\n').split('\n').collect();
    lines
        .get(lines.len().saturating_sub(n)..)
        .unwrap_or_default()
        .join("\n")
}

/// How often a wait for the stack lock looks, and how often it says that it waits.
const LOCK_LOOK: Duration = Duration::from_millis(50);
const SAY_EVERY: Duration = Duration::from_secs(5);

/// Who has the stack lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holder {
    pub pid: u32,
    /// `doze up`.
    pub command: String,
}

/// A wait for the stack lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waited {
    /// `None`: an older doze has it, which does not say.
    pub holder: Option<Holder>,
    pub so_far: Duration,
}

/// Who is waited for, for how long already, and, of one that was suspended in its terminal, that it does not go on by
/// itself.
impl std::fmt::Display for Waited {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Some(Holder { pid, command }) = &self.holder else {
            f.write_str("waiting for another doze up, run or down on this stack")?;
            return self.how_long(f);
        };
        write!(f, "waiting for {command} (pid {pid}) on this stack")?;
        self.how_long(f)?;
        if doze_os::identity::stopped(*pid) {
            write!(
                f,
                "; it is suspended (Ctrl-Z): fg in its terminal continues it, kill -9 {pid} ends it"
            )?;
        }
        Ok(())
    }
}

impl Waited {
    /// That begins now, for whoever has the lock in `run`.
    #[must_use]
    pub fn now(run: &RunDir) -> Waited {
        Waited {
            holder: StackLock::holder(run),
            so_far: Duration::ZERO,
        }
    }

    fn how_long(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.so_far.as_secs() {
            0 => Ok(()),
            s => write!(f, ", {s}s so far"),
        }
    }
}

/// A wait for the lock that is under way.
struct Wait {
    from: Instant,
    said: Option<Instant>,
}

impl Wait {
    fn begins() -> Wait {
        Wait {
            from: Instant::now(),
            said: None,
        }
    }

    /// Waits until `file`, the lock of `run` as it was opened, is had; `false`: somebody has it still after `most`. It is
    /// this one open file that is looked at again, and nothing by its name: who has the lock may be moving the folder, or
    /// another into its place, and a folder made anew meanwhile would be in the way of that.
    fn until_locked(
        &mut self,
        file: &std::fs::File,
        run: &RunDir,
        most: Option<Duration>,
        say: &mut dyn FnMut(&Waited),
    ) -> io::Result<bool> {
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(true),
                Err(std::fs::TryLockError::WouldBlock) => {}
                Err(std::fs::TryLockError::Error(e)) => return Err(e),
            }
            if most.is_some_and(|most| self.from.elapsed() >= most) {
                return Ok(false);
            }
            self.goes_on(run, say);
        }
    }

    /// Until the next look; who has the lock is said at the first, and every few seconds.
    fn goes_on(&mut self, run: &RunDir, say: &mut dyn FnMut(&Waited)) {
        if self.said.is_none_or(|at| at.elapsed() >= SAY_EVERY) {
            self.said = Some(Instant::now());
            say(&Waited {
                holder: StackLock::holder(run),
                so_far: self.from.elapsed(),
            });
        }
        std::thread::sleep(LOCK_LOOK);
    }
}

/// What this program was asked for, by the command alone: nothing else that was typed is written down.
fn this_command() -> String {
    const TAKE_IT: [&str; 7] = ["up", "down", "run", "sync", "restart", "upgrade", "remove"];
    let mut typed = std::env::args().skip(1);
    let known = typed.find(|a| TAKE_IT.contains(&a.as_str()));
    known.map_or_else(|| "doze".to_owned(), |a| format!("doze {a}"))
}

/// The stack lock `up` and `down` hold while they start or stop its daemon. Dropped, it is released; a holder that
/// dies releases it too.
#[derive(Debug)]
pub struct StackLock {
    file: std::fs::File,
    _open: Opened,
}

/// In so many words: a program that starts at this moment has a copy of the open file until it runs.
impl Drop for StackLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

impl StackLock {
    /// Takes the lock, waiting for whoever holds it.
    pub fn take(run: &RunDir) -> io::Result<StackLock> {
        loop {
            doze_os::fs::private_dir(run.path())?;
            match StackLock::wait(run) {
                Ok(Some(lock)) => return Ok(lock),
                Ok(None) => {}
                // Who made the folder for nothing took it away again.
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// As [`StackLock::take`], of a stack whose state folder is there; `None`: it is not, or went away while this waited,
    /// and it is not made anew.
    pub fn take_there(run: &RunDir, say: &mut dyn FnMut(&Waited)) -> io::Result<Option<StackLock>> {
        let mut wait = Wait::begins();
        loop {
            match std::fs::create_dir(run.path()) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
                _ => {}
            }
            let file = match StackLock::open(run) {
                // Gone since: the next look says whether all of it is.
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                file => file?,
            };
            wait.until_locked(&file, run, None, say)?;
            if doze_os::fs::still_at(&file, &run.lock_file()) {
                return Ok(Some(StackLock::of(file, run)));
            }
        }
    }

    /// As [`StackLock::take`], waiting no longer than `most` when there is one (`Ok(None)`: somebody has it still), and
    /// telling `say` who has it: at once, and then every few seconds.
    ///
    /// # Errors
    /// The lock file cannot be made or locked.
    pub fn take_saying(
        run: &RunDir,
        most: Option<Duration>,
        say: &mut dyn FnMut(&Waited),
    ) -> io::Result<Option<StackLock>> {
        let mut wait = Wait::begins();
        loop {
            doze_os::fs::private_dir(run.path())?;
            let file = match StackLock::open(run) {
                // Who made the folder for nothing took it away again.
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                file => file?,
            };
            if !wait.until_locked(&file, run, most, say)? {
                return Ok(None);
            }
            if doze_os::fs::still_at(&file, &run.lock_file()) {
                return Ok(Some(StackLock::of(file, run)));
            }
        }
    }

    /// Who has the lock, when they said so and are there still.
    #[must_use]
    pub fn holder(run: &RunDir) -> Option<Holder> {
        let file = doze_os::fs::open_lock_to_look(&run.lock_file()).ok()?;
        let said = io::read_to_string(file).ok()?;
        let mut words = said.splitn(3, ' ');
        let pid = words.next()?.parse().ok()?;
        let mark = words.next()?;
        // Of an older doze, which says nothing, the file may name whoever had it before.
        if doze_os::identity::mark(pid).as_deref() != Some(mark) {
            return None;
        }
        Some(Holder {
            pid,
            command: words.next()?.trim_end().to_owned(),
        })
    }

    /// Writes who has it, for who waits. It is for people only, so a full disk is no reason not to go on.
    fn say(&self) {
        use std::io::{Seek as _, SeekFrom};
        let pid = std::process::id();
        let mark = doze_os::identity::mark(pid).unwrap_or_default();
        let mut f = &self.file;
        let _ = f
            .set_len(0)
            .and_then(|()| f.seek(SeekFrom::Start(0)))
            .and_then(|_| writeln!(f, "{pid} {mark} {}", this_command()));
    }

    /// The lock in the folder `run`, once nobody holds it. `None`: the folder was deleted or renamed while this waited, so
    /// it is the lock of another one now.
    fn wait(run: &RunDir) -> io::Result<Option<StackLock>> {
        let file = StackLock::open(run)?;
        file.lock()?;
        Ok(doze_os::fs::still_at(&file, &run.lock_file()).then(|| StackLock::of(file, run)))
    }

    /// Whether it is the lock of the folder `run` still, and not of one that was moved away since.
    #[must_use]
    pub fn is_of(&self, run: &RunDir) -> bool {
        doze_os::fs::still_at(&self.file, &run.lock_file())
    }

    /// Takes the lock if no one holds it; `None` if someone does.
    pub fn try_take(run: &RunDir) -> io::Result<Option<StackLock>> {
        loop {
            doze_os::fs::private_dir(run.path())?;
            let file = match StackLock::open(run) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                file => file?,
            };
            match file.try_lock() {
                Ok(()) if doze_os::fs::still_at(&file, &run.lock_file()) => {
                    return Ok(Some(StackLock::of(file, run)));
                }
                Ok(()) => {}
                Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
                Err(std::fs::TryLockError::Error(e)) => return Err(e),
            }
        }
    }

    fn of(file: std::fs::File, run: &RunDir) -> StackLock {
        let _open = Opened::at(&run.lock_file());
        let lock = StackLock { file, _open };
        lock.say();
        lock
    }

    fn open(run: &RunDir) -> io::Result<std::fs::File> {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(run.lock_file())?;
        f.flush()?;
        Ok(f)
    }
}

#[cfg(test)]
#[path = "ctl_tests.rs"]
mod tests;
