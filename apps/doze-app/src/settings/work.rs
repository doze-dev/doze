//! Settings' slow parts, off the UI thread: the login item, Repair, the look for leftovers and clearing them, the
//! update check. A fixture's source acts on nothing: its machine is made up (`Staged`), and its buttons say so.

use std::path::PathBuf;

use doze_desk::settings::Job;
use doze_desk::settings::SystemHands;
use doze_desk::settings::leftovers::{self, Cleared};
use doze_desk::settings::repair;
use doze_desk::settings::update::{self, Found};
use gpui::Context;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::{SettingsEvent, SettingsView};

/// Where the login item lives: the person's own folder for a live source; for a fixture, a temporary folder of its
/// own, so a shot or a test never registers the real login item.
pub(super) fn login_item(fixture: bool) -> Option<PathBuf> {
    let home = if fixture {
        std::env::temp_dir().join(format!("doze-app-login-{}", std::process::id()))
    } else {
        PathBuf::from(std::env::var_os("HOME")?)
    };
    let config = (!fixture)
        .then(|| std::env::var_os("XDG_CONFIG_HOME"))
        .flatten()
        .map(PathBuf::from);
    doze_os::autostart::path_in(&home, config.as_deref())
}

/// The doze the app's own login item starts: this program, in the menu bar only.
fn this_app() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("doze-app"));
    stable(&exe, std::env::var_os("PATH").as_deref())
}

/// The path to write into the login item (Go `autostart.Stable`): the program itself inside an app bundle, else the
/// same program found on the `PATH` when it is the same file, so an upgrade into a new folder (Homebrew's Cellar) does
/// not leave the item pointing at a version that is gone.
fn stable(exe: &std::path::Path, path: Option<&std::ffi::OsStr>) -> PathBuf {
    if exe.to_string_lossy().contains(".app/Contents/MacOS/") {
        return exe.to_path_buf();
    }
    let Some(name) = exe.file_name() else {
        return exe.to_path_buf();
    };
    let on_path = path
        .map(|p| std::env::split_paths(p).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .map(|d| d.join(name))
        .find(|p| p.is_file());
    match on_path {
        Some(p) if std::fs::canonicalize(&p).ok() == std::fs::canonicalize(exe).ok() => {
            std::path::absolute(&p).unwrap_or(p)
        }
        _ => exe.to_path_buf(),
    }
}

impl SettingsView {
    /// Open at login, on or off.
    pub(crate) fn set_login(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.login_item.clone() else {
            cx.emit(SettingsEvent::Say(
                "opening at login is not supported here".into(),
                true,
            ));
            return;
        };
        let on = !self.login;
        match doze_os::autostart::set(&path, on, &this_app(), &["--menu-bar"]) {
            Ok(()) => {
                self.login = on;
                cx.emit(SettingsEvent::Say(
                    if on {
                        "doze will start at login, in the menu bar"
                    } else {
                        "doze will not start at login"
                    }
                    .into(),
                    false,
                ));
            }
            Err(e) => cx.emit(SettingsEvent::Say(
                format!("could not change the login item: {e}"),
                true,
            )),
        }
        cx.notify();
    }

    /// The machine's hands for a clear that needs no root: stopping a process, deleting a folder (no CLI involved, so
    /// a missing `doze` does not stop it), refusing anything that would ask for the password.
    fn hands(&self) -> NoRoot {
        // With no CLI of its own the hands still stop and delete; a doze command is refused, never looked for.
        let cli = doze_desk::settings::Cli::from_env(crate::own::program());
        let found = cli.is_some();
        let cli = cli.unwrap_or_else(|| doze_desk::settings::Cli::at(PathBuf::new()));
        NoRoot(SystemHands::new(cli, self.hub.home().to_path_buf()), found)
    }

    /// Repair: the steps the failing parts need, shown in the run sheet before anything asks for the password; the
    /// sheet runs them, streams what they print and has doctor look again after.
    pub(crate) fn repair(&mut self, cx: &mut Context<Self>) {
        if self.parts.is_empty() {
            cx.emit(SettingsEvent::Say(
                "doze doctor has not answered yet; Repair waits for its report".into(),
                true,
            ));
            self.refresh(cx);
            return;
        }
        // The app's own doze is linked when doctor says a terminal does not find it.
        let steps = repair::steps(&self.parts, crate::own::program().as_deref());
        cx.emit(SettingsEvent::Run(Job::Repair(steps)));
    }

    /// `doze doctor` itself, its report streamed into the run sheet (no password).
    pub(crate) fn run_doctor(&mut self, cx: &mut Context<Self>) {
        let dir = crate::facts::doctor_dir(&self.hub.stacks());
        cx.emit(SettingsEvent::Run(Job::Doctor(dir)));
    }

    /// Looks again for what stacks left behind: a fixture's made-up machine, or this one through the window's one
    /// look (`Facts::leftovers`, which Needs you counts from; reading only).
    pub(crate) fn look(&mut self, cx: &mut Context<Self>) {
        if self.fixture {
            self.left = Some(
                self.staged
                    .machine
                    .as_ref()
                    .map(leftovers::find)
                    .unwrap_or_default(),
            );
            cx.notify();
            return;
        }
        self.facts.update(cx, |f, _| f.forget_leftovers());
        self.refresh(cx);
    }

    /// What the window's look last found (live only); starts a look when it is old.
    pub(super) fn read_left(&mut self, cx: &mut Context<Self>) {
        if self.fixture {
            return;
        }
        let home = self.hub.home().to_path_buf();
        let stacks = self.hub.has_looked().then(|| self.hub.stacks());
        let (left, looking) = self.facts.update(cx, |f, cx| {
            let l = f.leftovers(&home, stacks.as_deref(), true, cx);
            (l, f.looking_left())
        });
        if left != self.left || looking != self.looking {
            self.left = left;
            self.looking = looking;
            cx.notify();
        }
    }

    /// Clears one leftover by its id, or `all` that the list shows but the data; looking again first, and again after.
    pub(crate) fn clear(&mut self, id: &str, cx: &mut Context<Self>) {
        self.asking.clear();
        if self.fixture {
            cx.emit(SettingsEvent::Say(
                "a fixture clears nothing on this machine".into(),
                true,
            ));
            cx.notify();
            return;
        }
        // Clean up and a route go through the run sheet, which shows what it will do from a fresh look
        // before anything asks for the password, and acts on that alone. A single process or data folder (asked
        // already) is cleared at once, by hands that refuse root.
        if id == "all" || id.starts_with("route:") {
            // Asked for from the menu bar, the list may not have been read yet.
            self.read_left(cx);
            let ids = match id {
                "all" => leftovers::cleaned_up(self.left.as_deref().unwrap_or_default()),
                one => vec![one.to_owned()],
            };
            cx.emit(SettingsEvent::Run(Job::Clear(ids)));
            cx.notify();
            return;
        }
        let mut hands = self.hands();
        self.busy = id.to_owned();
        cx.notify();
        let (id, home, stacks, admin) = (
            id.to_owned(),
            self.hub.home().to_path_buf(),
            self.hub.stacks(),
            self.can_admin(),
        );
        let job = cx.background_executor().spawn(async move {
            let m = leftovers::gather(&home, &stacks, admin);
            leftovers::clear(&id, &m, &mut hands)
        });
        cx.spawn(async move |this, cx| {
            let Cleared { said, bad } = job.await;
            let _ = this.update(cx, |v, cx| {
                v.busy.clear();
                cx.emit(SettingsEvent::Say(said, bad));
                v.look(cx);
            });
        })
        .detach();
    }

    /// Whether a newer doze is out: what doze's one update check last found, read now; the check itself runs again
    /// (`doze __refresh --latest`, the app's own doze) when its answer is a day old and it was not tried this hour, or
    /// on Check now. Its answer lands in `update.json`, which [`SettingsView::reread_update`] reads.
    pub(crate) fn check(&mut self, force: bool, cx: &mut Context<Self>) {
        let now = unix(self.hub.now());
        let due = self.reread_update(cx).is_some_and(|s| force || s.due(now));
        // A development build is never told of a release, so it asks for none (owner, 2026-12-13).
        let dev = !doze_module_proto::version::released(doze_cli::ctx::VERSION);
        let doze = crate::facts::find_doze();
        let Some(doze) = doze.filter(|_| due && !dev && !self.checking) else {
            return;
        };
        self.checking = true;
        cx.notify();
        let job = cx.background_executor().spawn(async move {
            let mut cmd = std::process::Command::new(doze);
            let _ = doze_os::shell_env::give(&mut cmd)
                .args(["__refresh", "--latest"])
                .env_remove("DOZE_APP_CHILD")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        });
        cx.spawn(async move |this, cx| {
            job.await;
            let _ = this.update(cx, |v, cx| {
                v.checking = false;
                v.reread_update(cx);
            });
        })
        .detach();
    }

    /// Reads what the update check last found and says it; the state read, or `None` for a staged or fixture source,
    /// which asks nobody (Go's did the same).
    pub(crate) fn reread_update(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<doze_cli::update::State> {
        let zone = crate::instance::zone();
        let releases = doze_cli::install::RELEASES;
        if let Some(u) = &self.staged.update {
            self.update = Some(u.clone());
            cx.notify();
            return None;
        }
        let state = (!self.fixture).then(|| doze_cli::update::load(self.hub.home()));
        let found = state.as_ref().map(found).unwrap_or_default();
        let u = update::update_of(doze_cli::ctx::VERSION, &found, releases, zone);
        if self.update.as_ref() != Some(&u) {
            self.update = Some(u);
            cx.notify();
        }
        state
    }
}

/// What the check found, as About reads it.
fn found(s: &doze_cli::update::State) -> Found {
    let at = |secs: u64| (secs > 0).then(|| UNIX_EPOCH + Duration::from_secs(secs));
    Found {
        latest: s.latest.as_ref().map(|l| l.version.clone()),
        checked: s.latest.as_ref().and_then(|_| at(s.checked_at)),
        failed: s.failed.clone(),
    }
}

/// Seconds since the epoch, as the update check's state counts them.
fn unix(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[cfg(all(test, unix))]
mod tests {
    #[test]
    fn the_login_item_names_the_path_that_survives_an_upgrade() {
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let cellar = dir.path().join("Cellar/1.0/bin");
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&cellar).unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(&bin).unwrap_or_else(|e| panic!("{e}"));
        let exe = cellar.join("doze-app");
        std::fs::write(&exe, "").unwrap_or_else(|e| panic!("{e}"));
        std::os::unix::fs::symlink(&exe, bin.join("doze-app")).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            super::stable(&exe, Some(bin.as_os_str())),
            bin.join("doze-app")
        );
        assert_eq!(super::stable(&exe, None), exe);
        let bundled = std::path::Path::new("/Applications/Doze.app/Contents/MacOS/doze-app");
        assert_eq!(super::stable(bundled, Some(bin.as_os_str())), bundled);
    }
}

/// Hands that never ask for the administrator's password: a clear done at once, outside the run sheet, must not raise
/// the system's prompt for something nobody was shown. The flag: whether the app named its own doze for the hands to
/// run (without it, a doze command is refused, not run from the `PATH`).
struct NoRoot(SystemHands, bool);

impl doze_desk::settings::Hands for NoRoot {
    fn doze(
        &mut self,
        dir: Option<&std::path::Path>,
        args: &[String],
    ) -> Result<(), doze_desk::settings::Fail> {
        if !self.1 {
            return Err(doze_desk::settings::Fail::Failed(
                "the app cannot find its own doze program to run this".into(),
            ));
        }
        self.0.doze(dir, args)
    }
    fn admin(&mut self, _: &str, _: &str) -> Result<(), doze_desk::settings::Fail> {
        Err(doze_desk::settings::Fail::Failed(
            "this needs the administrator's password: use Clean up, which shows what it runs first"
                .into(),
        ))
    }
    fn terminate(&mut self, pid: u32) -> Result<(), doze_desk::settings::Fail> {
        self.0.terminate(pid)
    }
    fn kill(&mut self, pid: u32) -> Result<(), doze_desk::settings::Fail> {
        self.0.kill(pid)
    }
    fn mark(&mut self, pid: u32) -> Option<String> {
        self.0.mark(pid)
    }
    fn pause(&mut self) {
        self.0.pause();
    }
    fn remove_dir(&mut self, dir: &std::path::Path) -> Result<(), doze_desk::settings::Fail> {
        self.0.remove_dir(dir)
    }
}
