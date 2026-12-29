//! Doing what ⌘K's row says (Go store's `pick` and `appCommand`): go to a page, open a URL or a folder, a terminal, an
//! app command; a verb or a stack action goes to acting ([`super::wire`]), as the pages' own buttons do.

use doze_desk::StackKey;
use doze_desk::palette::{DoKind, Doing};
use gpui::{Context, Window};

use super::{Root, Screen};
use crate::actions::{OpenBell, ShowHelp, StackVerb, Verb};
use crate::aside::Aside as _;
use crate::theme::{Choice, Density, Mode};

impl Root {
    /// Does what a row of ⌘K (or a fix of Needs you) says.
    pub(crate) fn run_doing(&mut self, d: &Doing, window: &mut Window, cx: &mut Context<Self>) {
        match d.kind {
            DoKind::Page => self.open_page(d, window, cx),
            DoKind::Copy => {
                crate::outward::copy(cx, &d.text);
                self.say(
                    format!("copied the connect line of {} to the clipboard", d.target),
                    cx,
                );
            }
            DoKind::Open => {
                match d.text.strip_prefix("file://") {
                    Some(path) => crate::outward::open_path(cx, std::path::Path::new(path)),
                    None => crate::outward::open_url(cx, &d.text),
                }
                self.say(format!("opened {}", d.text), cx);
            }
            DoKind::Terminal => self.terminal(&d.text, cx),
            DoKind::Verb => {
                let v = Verb {
                    stack: d.stack_key.clone(),
                    verb: d.verb.clone(),
                    target: d.target.clone(),
                    ask: d.ask,
                };
                self.do_verb(&v, cx);
            }
            DoKind::Stack | DoKind::Choose => {
                let verb = if d.kind == DoKind::Choose {
                    "choose".into()
                } else {
                    d.verb.clone()
                };
                let v = StackVerb {
                    stack: d.stack_key.clone(),
                    verb,
                    target: d.target.clone(),
                };
                self.do_stack_verb(&v, cx);
            }
            DoKind::Folder => self.pick_folder(false, cx),
            DoKind::App if self.favourite_doing(d, window, cx) => {}
            DoKind::App => self.app_command(&d.text, window, cx),
            DoKind::Engine => self.engine_ask(&d.verb, &d.target, cx),
        }
    }

    /// A page: a stack's overview, a service's page, logs (filtered), Settings.
    fn open_page(&mut self, d: &Doing, window: &mut Window, cx: &mut Context<Self>) {
        if d.stack_key == doze_desk::containers::KEY {
            self.show_containers(&d.page, &d.target, window, cx);
            return;
        }
        let key = StackKey::new(&d.stack_key);
        match (d.page.as_str(), d.target.is_empty()) {
            ("home", _) => self.go(Screen::Stack(key), window, cx),
            ("instance", false) => self.go(Screen::Instance(key, d.target.clone()), window, cx),
            ("logs", true) => self.go(Screen::Logs(key), window, cx),
            // One service's logs are the merged page with it ticked alone in the sidebar (Go `pick`).
            ("logs", false) => {
                self.go(Screen::Logs(key), window, cx);
                if let Some(super::inside::Inside::Logs(l)) = &self.inside {
                    let only = std::collections::BTreeSet::from([d.target.clone()]);
                    l.update(cx, |l, cx| l.set_show(Some(only), cx));
                }
            }
            ("settings", _) => {
                let at = crate::settings::Section::parse(&d.target);
                self.open_settings(at, false, window, cx);
            }
            (other, _) => {
                self.say(format!("doze has no page called “{other}”"), cx);
                return;
            }
        }
        if !d.text.is_empty() {
            self.search_logs(&d.text, window, cx);
        }
    }

    /// The logs shown filtered to `words`.
    fn search_logs(&mut self, words: &str, window: &mut Window, cx: &mut Context<Self>) {
        use super::inside::Inside;
        let logs = match &self.inside {
            Some(Inside::Logs(l)) => Some(l.clone()),
            Some(Inside::Instance(v)) => v.read(cx).output(),
            None => None,
        };
        if let Some(l) = logs {
            l.update(cx, |l, cx| l.search(words, window, cx));
        }
    }

    /// A terminal in a folder: Terminal on macOS, the desktop's own elsewhere (Go `OpenTerminal`).
    fn terminal(&mut self, dir: &str, cx: &mut Context<Self>) {
        let dir = dir.to_owned();
        let job = cx.background_executor().aside(move || terminal_in(&dir));
        cx.spawn(async move |this, cx| {
            if let Err(why) = job.await {
                let _ = this.update(cx, |r, cx| r.say(why, cx));
            }
        })
        .detach();
    }

    /// One of the app's own commands, by Go's id (`home`, `mode:dark`, …). Go's `theme:NAME` is gone with the palettes.
    fn app_command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (what, arg) = id.split_once(':').unwrap_or((id, ""));
        match what {
            "home" => self.go_home(window, cx),
            "do" => {
                if let Some(s) = crate::actions::all().find(|s| s.label == arg) {
                    window.dispatch_action((s.make)(), cx);
                }
            }
            "bell" => window.dispatch_action(Box::new(OpenBell), cx),
            "help" => window.dispatch_action(Box::new(ShowHelp), cx),
            "new" => self.pick_folder(true, cx),
            "version" => {
                crate::outward::copy(cx, crate::version());
                self.say(doze_desk::copied::copied(doze_desk::copied::VERSION), cx);
            }
            "mode" => {
                if let Some(mode) = Mode::parse(arg) {
                    self.set_theme(Choice { mode }, window, cx);
                }
            }
            "density" => {
                if let Some(d) = Density::parse(arg) {
                    self.set_density(d, cx);
                }
            }
            "settings" => {
                let at = crate::settings::Section::parse(arg);
                self.open_settings(at, false, window, cx);
            }
            // Open at login: on / off, shown where it lives (Settings › General) as it flips.
            "login" => {
                self.open_settings(Some(crate::settings::Section::General), false, window, cx);
                if let Some(s) = self.pages.settings.clone() {
                    let on = arg == "on";
                    s.update(cx, |s, cx| {
                        s.set_login(on, cx);
                    });
                }
            }
            "repair" => window.dispatch_action(Box::new(crate::actions::RepairMachine), cx),
            "updates" => window.dispatch_action(Box::new(crate::actions::CheckUpdates), cx),
            "cleanup" => {
                self.open_settings(Some(crate::settings::Section::Machine), false, window, cx);
            }
            other => self.say(format!("doze does not know “{other}”"), cx),
        }
    }
}

/// Opens a terminal in `dir`; or says why none opened.
#[allow(clippy::disallowed_methods, reason = "the app runs it with `aside`")]
fn terminal_in(dir: &str) -> Result<(), String> {
    if !std::path::Path::new(dir).is_dir() {
        return Err(format!("{dir} is not a folder"));
    }
    #[cfg(target_os = "macos")]
    let opened = std::process::Command::new("open")
        .args(["-a", "Terminal", dir])
        .spawn();
    #[cfg(not(target_os = "macos"))]
    let opened = std::process::Command::new("x-terminal-emulator")
        .current_dir(dir)
        .spawn();
    opened
        .map(drop)
        .map_err(|_| format!("No terminal could be opened in {dir}."))
}
