//! Whether projects come back by themselves after a restart: a setting of doze's, the command's as much as the app's, so
//! `doze settings after-restart` changes it, run by the app's own doze off the UI thread.

use doze_desk::act::{Cli, Ran};
use gpui::Context;
use std::path::{Path, PathBuf};

use super::{SettingsEvent, SettingsView};
use crate::aside::Aside as _;

/// The reads of the setting, which are off the thread that draws: doze's home may be on a disk that does not answer.
#[derive(Debug, Default)]
pub(crate) struct Looks {
    /// One is on its way, and no other is begun.
    reads: bool,
    /// How often it was switched here: what was read before a switch counts for nothing after it.
    switched: u32,
}

#[allow(
    clippy::disallowed_methods,
    reason = "each caller is on another thread than the one that draws"
)]
fn is_on(home: &Path) -> bool {
    doze_desk::drawing::not_here("a setting is read");
    doze_projects::settings::after_restart(home)
}

fn turn(program: PathBuf, home: &Path, on: bool) -> Ran {
    let word = if on { "on" } else { "off" };
    let args = ["--json", "settings", "after-restart", word].map(str::to_owned);
    let cli = Cli {
        program,
        home: home.to_path_buf(),
    };
    cli.run(home, &args)
}

/// What is said once it is switched `on`, or off.
fn said(ran: &Ran, on: bool) -> String {
    match (ran.ok, on) {
        (true, true) if !ran.not_here.is_empty() => {
            format!(
                "projects do not come back by themselves here: {}",
                ran.not_here
            )
        }
        (true, true) => "projects that ran will come back after a restart, asleep".into(),
        (true, false) => "after a restart, nothing will run until you start it".into(),
        (false, _) => ran.printed.trim().to_owned(),
    }
}

impl SettingsView {
    /// Reads the setting. A fixture's stays as it is.
    pub(crate) fn read_after_restart(&mut self, cx: &mut Context<Self>) {
        if self.fixture || std::mem::replace(&mut self.after_restart_looks.reads, true) {
            return;
        }
        let (home, before) = (
            self.hub.home().to_path_buf(),
            self.after_restart_looks.switched,
        );
        let job = cx.background_executor().aside(move || is_on(&home));
        cx.spawn(async move |this, cx| {
            let on = job.await;
            let _ = this.update(cx, |v, cx| {
                v.after_restart_looks.reads = false;
                if v.after_restart_looks.switched == before && v.after_restart != on {
                    v.after_restart = on;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn set_after_restart(&mut self, cx: &mut Context<Self>) {
        let on = !self.after_restart;
        // It shows at once, and goes back when it could not be done.
        self.after_restart = on;
        self.after_restart_looks.switched += 1;
        cx.notify();
        let Some(program) = crate::own::program().filter(|_| !self.fixture) else {
            return;
        };
        let home = self.hub.home().to_path_buf();
        let job = cx.background_executor().aside(move || {
            let ran = turn(program, &home, on);
            (ran, is_on(&home))
        });
        cx.spawn(async move |this, cx| {
            let (ran, now) = job.await;
            let _ = this.update(cx, |v, cx| {
                v.after_restart = now;
                v.after_restart_looks.switched += 1;
                cx.emit(SettingsEvent::Say(said(&ran, on), !ran.ok));
                cx.notify();
            });
        })
        .detach();
    }
}

/// At the app's start: a login item whose program is gone (the app was moved, a package removed) gets this one. Where
/// there is no item none is made: the first `doze up` does that, and says so.
pub(crate) fn renew_at_start(home: PathBuf) {
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let person = std::env::var_os("HOME").map(PathBuf::from);
    let (Some(program), Some(person)) = (crate::own::program(), person) else {
        return;
    };
    let apart = std::thread::Builder::new().name("after-restart".into());
    let _ = apart.spawn(move || {
        let there = doze_os::after_restart::there(&person, config.as_deref());
        #[allow(clippy::disallowed_methods, reason = "on a thread of its own")]
        let gone = |i: &doze_os::after_restart::Item| i.program().is_none_or(|p| !p.is_file());
        if there.iter().any(gone) && is_on(&home) {
            let ran = turn(program, &home, true);
            if !ran.ok {
                eprintln!("doze-app: the login item: {}", ran.printed.trim());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::said;

    #[test]
    fn nothing_is_promised_where_nothing_starts_it() {
        let ran = |stdout: &str| doze_desk::act::read_ran(true, stdout, "");
        let here = ran(r#"{"ok": true, "data": {"after_restart": true, "login_item": "/x"}}"#);
        assert!(said(&here, true).contains("will come back"));
        let not = r#"{"ok": true, "data": {"after_restart": true, "not_here": "not in CI"}}"#;
        let not = said(&ran(not), true);
        assert_eq!(
            not,
            "projects do not come back by themselves here: not in CI"
        );
    }
}
