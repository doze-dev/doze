//! What the pages need that no daemon says: a stopped stack's shape (its doze.hcl, read by `doze --json status` and by
//! the app itself) and the machine's setup (`doze --json doctor`). Both come from the CLI's machine contract
//! (docs/port/app/PLAN.md §4.1), run off the UI thread; a page shows what is known at once (the file read in place,
//! "checking…" for the machine) and redraws when the CLI has answered.
//!
//! A fixture source answers from its fixture instead (`status.json` beside a stopped stack's doze.hcl, and a machine
//! set up as the docs describe), so a screenshot is the same on every machine.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use doze_desk::StackView;
use doze_desk::library::{Check, Doctor, parse_doctor};
use doze_desk::overview::Shape;
use gpui::{AsyncApp, Context, WeakEntity};

mod left;
mod names;
mod skew;
mod strays;

/// Whether the window shows a page (the hub hears so from its visibility); without the app's state (a shot), it does.
fn shown(cx: &gpui::App) -> bool {
    cx.try_global::<crate::app::State>()
        .is_none_or(|s| s.hub.visible())
}

/// Where the answers come from.
#[derive(Debug, Clone)]
pub(crate) enum Mode {
    /// The `doze` on this machine, if one is found.
    Live(Option<PathBuf>),
    /// A fixture's own answers.
    #[cfg_attr(not(feature = "fixtures"), allow(dead_code))]
    // WHY: only a build with fixtures makes a fixture source
    Fixture,
}

/// A stopped stack's shape, and the doze.hcl it was read from.
#[derive(Debug, Clone)]
struct Known {
    stamp: Option<Stamp>,
    shape: Shape,
}

/// The facts, shared by the pages.
pub(crate) struct Facts {
    mode: Mode,
    /// What doctor last said. It holds until something it rests on changes: the machine's files (the hub's watch,
    /// [`Facts::machine_changed`]), a repair ([`Facts::forget_doctor`]), or the window coming back into use (what
    /// lives only in a process, such as the network daemon, has no file to watch). No clock asks again.
    doctor: Option<Doctor>,
    doctor_old: bool,
    /// The window showed a page at the last look, so its coming back is seen.
    was_shown: bool,
    doctor_asked: bool,
    /// How many answers doctor has given: a repair waits for the next.
    doctor_seen: u64,
    /// Doctor runs started so far, and how many had started when its answer was last forgotten: an answer from a run
    /// started before that is kept old, so the next look asks again (a repair's verdict waits for a fresh one).
    doctor_runs: u64,
    fresh_after: u64,
    /// The two-second look at the configs is running.
    looking_configs: bool,
    shapes: HashMap<PathBuf, Known>,
    asking: HashSet<PathBuf>,
    /// What stacks left behind, as last found (`left`), whether a look is under way, and whether one was asked for.
    left: Option<left::Look>,
    left_asked: bool,
    left_wanted: bool,
    /// Raised when what was found is to be looked for again (after a clear).
    left_stale: u64,
    /// Whether the stand-in `doze` is being asked what it is.
    skew_asked: bool,
    /// Whether the `doze` the app runs is older than the app, once asked.
    cli_skew: Option<Option<doze_desk::skew::Skew>>,
}

/// The `doze` the app runs, from the command source (`doze_desk::settings::cli`): the app itself, which carries the
/// CLI (`crate::own`), or a check script's stand-in (`DOZE_APP_CLI`, test-only). `None` when the app cannot name
/// itself: a `doze` found on the `PATH` is never run in its place.
pub(crate) fn find_doze() -> Option<PathBuf> {
    doze_desk::settings::Cli::from_env(crate::own::program()).map(|c| c.program)
}

/// The folder doctor runs in: it reads the names setting from a stack's config, so the first stack running, else the
/// first with a doze.hcl.
pub(crate) fn doctor_dir(stacks: &[StackView]) -> Option<PathBuf> {
    stacks
        .iter()
        .find(|s| s.running && Path::new(&s.dir).is_absolute())
        .or_else(|| {
            stacks
                .iter()
                .find(|s| Path::new(&s.dir).join("doze.hcl").is_file())
        })
        .map(|s| PathBuf::from(&s.dir))
}

/// A stack's config as last seen: the newest change among its files, and their sizes together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stamp {
    pub(crate) saved: SystemTime,
    size: u64,
    /// What was saved last, for the words: `.env`, or `doze.hcl` for it and the files beside it.
    pub(crate) what: &'static str,
}

/// The stamp of the stack's config in `dir` (Go `configStamp`): `doze.hcl`, every `*.doze.hcl` and every
/// `*.auto.doze.vars` beside it, and `.env` when one of them reads it (`env()`). The newest change and the sizes
/// summed, so an edit to any of them is seen.
pub(crate) fn stamp(dir: &Path) -> Option<Stamp> {
    let main = dir.join("doze.hcl");
    let m = std::fs::metadata(&main).ok()?;
    let mut out = Stamp {
        saved: m.modified().ok()?,
        size: m.len(),
        what: "doze.hcl",
    };
    let mut files = beside(dir)?;
    for file in &files {
        if let Ok(m) = std::fs::symlink_metadata(file)
            && let Ok(t) = m.modified()
        {
            out.saved = out.saved.max(t);
            out.size += m.len();
        }
    }
    // A link to it, as a git worktree has, is as old as the file it names.
    if let Ok(m) = std::fs::metadata(dir.join(doze_desk::setup::DOTENV))
        && m.is_file()
        && let Ok(t) = m.modified()
    {
        files.push(main);
        if reads_dotenv(dir, out, &files) {
            out.size += m.len();
            if t > out.saved {
                (out.saved, out.what) = (t, doze_desk::setup::DOTENV);
            }
        }
    }
    Some(out)
}

/// Whether the config of the stack in `dir` reads `.env`, by folder, with the config's own stamp when it was read.
static READS_DOTENV: Mutex<BTreeMap<PathBuf, (Stamp, bool)>> = Mutex::new(BTreeMap::new());

/// Whether one of `files`, the config in `dir`, reads `.env`. They are read again only when `config`, their stamp, has
/// changed.
fn reads_dotenv(dir: &Path, config: Stamp, files: &[PathBuf]) -> bool {
    let mut kept = READS_DOTENV.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((at, reads)) = kept.get(dir)
        && *at == config
    {
        return *reads;
    }
    let reads = doze_desk::setup::reads_dotenv(files);
    kept.insert(dir.to_path_buf(), (config, reads));
    reads
}

/// The config files beside `doze.hcl`, by folder, each with the folder's own change time when it was listed.
static BESIDE: Mutex<BTreeMap<PathBuf, (SystemTime, Vec<PathBuf>)>> = Mutex::new(BTreeMap::new());

/// How old a folder's change must be before its listing is kept: a file system with coarse times could otherwise
/// add a second file under the same time.
const SETTLED: std::time::Duration = std::time::Duration::from_secs(1);

/// The `*.doze.hcl` and `*.auto.doze.vars` in `dir`. Listing a project's folder costs as much as it is large and
/// the stamp is looked at every couple of seconds, so it is listed again only once the folder itself has changed (a
/// file added, removed or renamed).
fn beside(dir: &Path) -> Option<Vec<PathBuf>> {
    let changed = std::fs::metadata(dir).ok()?.modified().ok()?;
    let mut kept = BESIDE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((at, files)) = kept.get(dir)
        && *at == changed
    {
        return Some(files.clone());
    }
    let files: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name != "doze.hcl" && (name.ends_with(".doze.hcl") || name.ends_with(".auto.doze.vars"))
        })
        .map(|e| e.path())
        .collect();
    if changed.elapsed().is_ok_and(|age| age > SETTLED) {
        kept.insert(dir.to_path_buf(), (changed, files.clone()));
    } else {
        kept.remove(dir);
    }
    Some(files)
}

/// How often the configs the pages have read are looked at again (Go `configLook`).
const CONFIG_LOOK: std::time::Duration = std::time::Duration::from_secs(2);

/// Runs `doze --json <args>` in `dir`, for its envelope. The app's own marker is not passed on.
pub(crate) fn run(doze: &Path, dir: &Path, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(doze);
    let out = doze_os::shell_env::give(&mut cmd)
        .arg("--json")
        .args(args)
        .current_dir(dir)
        .env_remove("DOZE_APP_CHILD")
        .output()
        .ok()?;
    String::from_utf8(out.stdout).ok()
}

impl Facts {
    pub(crate) fn new(mode: Mode) -> Facts {
        Facts {
            mode,
            doctor: None,
            doctor_old: false,
            was_shown: false,
            doctor_asked: false,
            doctor_seen: 0,
            doctor_runs: 0,
            fresh_after: 0,
            looking_configs: false,
            shapes: HashMap::new(),
            asking: HashSet::new(),
            left: None,
            left_asked: false,
            left_wanted: false,
            left_stale: 0,
            skew_asked: false,
            cli_skew: None,
        }
    }

    /// The shape of the stack in `dir` (stopped: its rows; running: the Grid's quotes), as far as it is known; asks the CLI when it is not, or when the file
    /// changed since.
    pub(crate) fn shape(&mut self, dir: &str, cx: &mut Context<Self>) -> Option<Shape> {
        let dir = PathBuf::from(dir);
        if !dir.is_absolute() {
            return None;
        }
        self.look_configs(cx);
        let now = stamp(&dir);
        if let Some(k) = self.shapes.get(&dir).filter(|k| k.stamp == now) {
            return Some(k.shape.clone());
        }
        match self.mode.clone() {
            Mode::Fixture => {
                let status = std::fs::read_to_string(dir.join("status.json")).ok();
                let shape = Shape::read(status.as_deref());
                self.shapes.insert(
                    dir,
                    Known {
                        stamp: now,
                        shape: shape.clone(),
                    },
                );
                Some(shape)
            }
            Mode::Live(doze) => {
                // Nothing until the CLI has said: the loader is the one reader of doze.hcl.
                let shape = Shape::default();
                self.shapes.entry(dir.clone()).or_insert(Known {
                    stamp: None,
                    shape: shape.clone(),
                });
                if let Some(doze) = doze
                    && self.asking.insert(dir.clone())
                {
                    self.ask_status(doze, dir, now, cx);
                }
                Some(shape)
            }
        }
    }

    /// Every two seconds while shapes are known, their configs are stamped again; a change wakes the pages (which
    /// then read the file again), and nothing else happens: an unchanged look redraws nothing.
    fn look_configs(&mut self, cx: &mut Context<Self>) {
        if self.looking_configs || self.shapes.is_empty() {
            return;
        }
        self.looking_configs = true;
        cx.spawn(async move |this: WeakEntity<Facts>, cx: &mut AsyncApp| {
            loop {
                cx.background_executor().timer(CONFIG_LOOK).await;
                let go_on = this.update(cx, |f, cx| {
                    let changed = f
                        .shapes
                        .iter()
                        .any(|(dir, k)| k.stamp.is_some() && stamp(dir) != k.stamp);
                    if changed {
                        cx.notify();
                    }
                    if f.shapes.is_empty() {
                        f.looking_configs = false;
                    }
                    f.looking_configs
                });
                if !matches!(go_on, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn ask_status(
        &mut self,
        doze: PathBuf,
        dir: PathBuf,
        at: Option<Stamp>,
        cx: &mut Context<Self>,
    ) {
        let job = cx.background_executor().spawn({
            let dir = dir.clone();
            async move {
                let json = run(&doze, &dir, &["status"]);
                Shape::read(json.as_deref())
            }
        });
        cx.spawn(async move |this: WeakEntity<Facts>, cx: &mut AsyncApp| {
            let shape = job.await;
            let _ = this.update(cx, |f, cx| {
                f.asking.remove(&dir);
                f.shapes.insert(dir, Known { stamp: at, shape });
                cx.notify();
            });
        })
        .detach();
    }

    /// Makes the machine's last answer old, so the next look asks doctor again (after a repair); what it said stays
    /// on screen until the new answer comes.
    pub(crate) fn forget_doctor(&mut self, cx: &mut Context<Self>) {
        self.fresh_after = self.doctor_runs;
        self.doctor_old = true;
        cx.notify();
    }

    /// The machine's files changed (the hub's watch): what doctor said may have moved, so the next look asks again.
    pub(crate) fn machine_changed(&mut self, cx: &mut Context<Self>) {
        self.doctor_old = true;
        cx.notify();
    }

    /// Whether this is the machine (not a fixture's made-up one).
    pub(crate) fn live(&self) -> bool {
        matches!(self.mode, Mode::Live(_))
    }

    /// How many answers doctor has given so far.
    /// The last doctor run whose answer has come.
    pub(crate) fn doctor_seen(&self) -> u64 {
        self.doctor_seen
    }

    /// The runs started when the answer was last forgotten: an answer from a later run is fresh.
    pub(crate) fn fresh_after(&self) -> u64 {
        self.fresh_after
    }

    /// The machine's checks; asks again when the last answer is old. `None` while the first answer is coming.
    pub(crate) fn doctor(
        &mut self,
        stacks: &[StackView],
        cx: &mut Context<Self>,
    ) -> Option<Doctor> {
        let doze = match &self.mode {
            Mode::Fixture => {
                return Some(set_up_machine(stacks));
            }
            Mode::Live(doze) => doze.clone(),
        };
        // Back in use after a while away: what no file says (a daemon that stopped) is asked about again.
        let shown = shown(cx);
        let back = shown && !self.was_shown;
        self.was_shown = shown;
        let fresh = self.doctor.is_some() && !self.doctor_old && !back;
        // Doctor reports on every stack's domains wherever it runs: with no stack to run it in, the temporary folder (no
        // doze.hcl there), so a machine with no stack up still gets its verdict.
        let dir = doctor_dir(stacks).unwrap_or_else(std::env::temp_dir);
        if let (false, false, Some(doze)) = (fresh, self.doctor_asked, doze) {
            self.ask_doctor(doze, dir, cx);
        }
        self.doctor.clone()
    }

    fn ask_doctor(&mut self, doze: PathBuf, dir: PathBuf, cx: &mut Context<Self>) {
        self.doctor_asked = true;
        self.doctor_old = false;
        self.doctor_runs += 1;
        let started = self.doctor_runs;
        let job = cx
            .background_executor()
            // --look: a read in the background never repairs; a person running doctor does (owner decision 2026-11-28).
            .spawn(async move { run(&doze, &dir, &["doctor", "--look"]) });
        cx.spawn(async move |this: WeakEntity<Facts>, cx: &mut AsyncApp| {
            let json = job.await;
            let _ = this.update(cx, |f, cx| {
                f.doctor_asked = false;
                let mut d = json.as_deref().and_then(parse_doctor).unwrap_or_default();
                if doze_desk::library::zone_off() {
                    doze_desk::library::names_off(&mut d);
                }
                // Started before the last forget: shown, but old, so the next look runs doctor again.
                if started <= f.fresh_after {
                    f.doctor_old = true;
                }
                // The same report again (a change that moved nothing doctor says) wakes no page, unless someone waits
                // for a fresh answer (a repair forgot the last one).
                let changed = f.doctor.as_ref() != Some(&d) || f.doctor_seen <= f.fresh_after;
                f.doctor = Some(d);
                f.doctor_seen = started;
                if changed {
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

/// A machine set up as the docs describe (Go devserve's `setUpMachine`), for fixtures: names on, each declared domain
/// routed, the authority trusted.
pub(crate) fn set_up_machine(stacks: &[StackView]) -> Doctor {
    let check = |section: &'static str, name: &str, text: &str, stacks: Vec<String>| Check {
        name: name.to_owned(),
        ok: true,
        text: text.to_owned(),
        section,
        stacks,
        ..Check::default()
    };
    let mut checks = vec![
        check(
            "names",
            "network",
            "198.19.0.0/17 served by the doze network daemon",
            Vec::new(),
        ),
        check(
            "names",
            "resolver route",
            "/etc/resolver/doze → 127.0.0.1:5323",
            Vec::new(),
        ),
    ];
    checks.push(check(
        "app",
        "doze on PATH",
        "/usr/local/bin/doze, this doze",
        Vec::new(),
    ));
    let mut serving: Vec<String> = Vec::new();
    for s in stacks {
        for d in s.instances.iter().flat_map(|v| v.domains.iter()) {
            checks.push(check(
                "domains",
                &format!("route {d}"),
                &format!("/etc/resolver/{d} → 127.0.0.1:5323"),
                vec![s.dir.clone()],
            ));
            if !serving.contains(&s.dir) {
                serving.push(s.dir.clone());
            }
        }
    }
    if !serving.is_empty() {
        checks.push(check(
            "domains",
            "certificate authority",
            "trusted in the System keychain · doze local CA · expires 2036-11-01",
            serving,
        ));
    }
    Doctor { checks }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::stamp;
    use std::time::{Duration, SystemTime};

    /// `.env` is one of the config's files when the config reads it, and then an edit to it is said by its name.
    #[test]
    fn dotenv_counts_when_the_config_reads_it() {
        let d = std::env::temp_dir().join(format!("doze-app-stamp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let at = |secs| SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
        let save = |name: &str, text: &str, secs| {
            std::fs::write(d.join(name), text).unwrap();
            let f = std::fs::File::options().write(true).open(d.join(name));
            f.unwrap().set_modified(at(secs)).unwrap();
        };
        let seen = || stamp(&d).map(|s| (s.what, s.saved)).unwrap();
        save("doze.hcl", "app \"a\" {}\n", 100);
        save(".env", "KEY=1\n", 200);
        assert_eq!(seen(), ("doze.hcl", at(100)));
        save("doze.hcl", "x = env(\"KEY\")\n", 101);
        assert_eq!(seen(), (".env", at(200)));
        let before = stamp(&d);
        save(".env", "KEY=2\n", 300);
        assert_eq!(seen(), (".env", at(300)));
        assert_ne!(stamp(&d), before);
        save("doze.hcl", "x = env(\"KEY\")\n", 400);
        assert_eq!(seen(), ("doze.hcl", at(400)));
        let _ = std::fs::remove_dir_all(&d);
    }
}
