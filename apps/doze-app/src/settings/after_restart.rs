//! Whether projects come back by themselves after a restart: a setting of doze's, the command's as much as the app's, so
//! `doze settings after-restart` changes it, run by the app's own doze off the UI thread.

use doze_desk::act::{Cli, Ran};
use gpui::Context;
use std::path::{Path, PathBuf};

use super::{SettingsEvent, SettingsView};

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
    pub(crate) fn set_after_restart(&mut self, cx: &mut Context<Self>) {
        let on = !self.after_restart;
        // It shows at once, and goes back when it could not be done.
        self.after_restart = on;
        cx.notify();
        let Some(program) = crate::own::program().filter(|_| !self.fixture) else {
            return;
        };
        let home = self.hub.home().to_path_buf();
        let job = cx
            .background_executor()
            .spawn(async move { turn(program, &home, on) });
        cx.spawn(async move |this, cx| {
            let ran = job.await;
            let _ = this.update(cx, |v, cx| {
                v.after_restart = doze_projects::settings::after_restart(v.hub.home());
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
    let _ = std::thread::Builder::new()
        .name("after-restart".into())
        .spawn(move || {
            let there = doze_os::after_restart::there(&person, config.as_deref());
            let gone = |i: &doze_os::after_restart::Item| i.program().is_none_or(|p| !p.is_file());
            if there.iter().any(gone) && doze_projects::settings::after_restart(&home) {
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
