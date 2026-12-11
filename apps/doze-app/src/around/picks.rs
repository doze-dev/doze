//! A line picked in the menu-bar item's menu (Go `app/tray.go`'s handlers), and a fix pressed from outside the window
//! (Go `FixItem`). Everything goes through acting, as the window's buttons do: a stack's Up looks first, a sleep that
//! would affect others asks; what asks opens the window to ask there (`super::asked`).

use doze_control::Verb;
use doze_desk::StackKey;
use doze_desk::act::StackAction;
use doze_desk::attention::{Fix, Item};
use doze_desk::notify::{Outside, outside};
use doze_desk::tray::{Cmd, StackCmd};
use gpui::App;

use super::{around, notes};
use crate::actions::{OpenBell, OpenPalette};
use crate::shell::Screen;

/// The menu's line `id` was chosen.
pub(super) fn picked(cx: &mut App, id: u32) {
    let Some(cmd) = around(cx)
        .and_then(|a| a.menu.as_ref())
        .and_then(|m| m.cmd(id))
    else {
        #[cfg(feature = "fixtures")]
        crate::driver::note("pick", &format!("{id:x} from no menu kept"));
        return;
    };
    // A scripted run logs what each line asked for, so a check can match a pick to its effect on the daemon.
    #[cfg(feature = "fixtures")]
    crate::driver::note("pick", &format!("{id:x} {cmd:?}"));
    run(cx, cmd);
}

pub(super) fn run(cx: &mut App, cmd: Cmd) {
    match cmd {
        Cmd::OpenDoze => {
            crate::app::open(cx);
        }
        Cmd::Palette => cx.dispatch_action(&OpenPalette),
        // Settings, at its link; Check for Updates is its About, asking GitHub now.
        Cmd::Settings => crate::app::follow_args(cx, &["doze://settings".into()]),
        Cmd::Updates => crate::app::follow_args(cx, &["doze://settings/updates".into()]),
        Cmd::Quit => cx.quit(),
        Cmd::OpenStack(k) => notes::show_instance(cx, &key_str(&k), ""),
        Cmd::OpenUrl(u) => crate::outward::open_url(cx, &u),
        Cmd::Stack(k, c) => stack(cx, &k, c),
        Cmd::Service(k, name, verb) => acts(cx, |a, cx| a.verb(&k, &name, verb, cx)),
        Cmd::Instance(k, name) => notes::show_instance(cx, &key_str(&k), &name),
        Cmd::Logs(k, None) => go(cx, Screen::Logs(k)),
        Cmd::Logs(k, Some(name)) => {
            crate::app::with_window(cx, |h, cx| {
                let _ = h.update(cx, |root, window, cx| {
                    root.go(Screen::Instance(k, name), window, cx);
                    root.open_tab(Some("logs"), window, cx);
                });
            });
        }
        Cmd::Fix(fix) => {
            let (it, f) = *fix;
            if !press(cx, &it, &f) {
                show(cx, &it);
            }
        }
        Cmd::Show(it) => show(cx, &it),
        Cmd::Container(_) | Cmd::Engine => {
            crate::app::with_window(cx, |h, cx| {
                let _ = h.update(cx, |root, window, cx| root.open_containers(window, cx));
            });
        }
        Cmd::Bell => {
            crate::app::with_window(cx, |h, cx| {
                let _ = h.update(cx, |root, window, cx| root.on_bell(&OpenBell, window, cx));
            });
        }
    }
}

fn key_str(k: &StackKey) -> String {
    k.dir().to_string_lossy().into_owned()
}

/// A stack's action from its submenu: Sleep everything sends `sleep` with no target (Go `Do(key, "sleep", "")`);
/// Restart goes straight to the CLI, as Go's menu did; Down asks only where the window would; Up looks first.
fn stack(cx: &mut App, k: &StackKey, c: StackCmd) {
    let k = k.clone();
    match c {
        StackCmd::SleepAll => acts(cx, |a, cx| a.verb(&k, "", Verb::Sleep, cx)),
        StackCmd::Restart => acts(cx, |a, cx| a.run_stack(&k, StackAction::Restart, cx)),
        StackCmd::Down => acts(cx, |a, cx| a.stack(&k, StackAction::Down, cx)),
        StackCmd::UpLast => acts(cx, |a, cx| a.stack(&k, StackAction::UpLast, cx)),
        StackCmd::UpAll => acts(cx, |a, cx| a.stack(&k, StackAction::UpAll, cx)),
    }
}

/// Acting, asked from outside the window: a question it raises in the next minute (the checks before Up run doctor
/// and read the stack's shape first) brings the window forward; a failure it says is a notification while no window
/// is open (`notes::failures`).
fn acts(cx: &mut App, f: impl FnOnce(&mut crate::act::Acts, &mut gpui::Context<crate::act::Acts>)) {
    if let Some(a) = around(cx) {
        a.outside_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(60));
    }
    if let Some(a) = crate::act::acts(cx) {
        a.update(cx, f);
    }
}

fn go(cx: &mut App, screen: Screen) {
    crate::app::with_window(cx, |h, cx| {
        let _ = h.update(cx, |root, window, cx| root.go(screen, window, cx));
    });
}

/// The page that explains an item: its instance, its stack, or Needs you itself.
fn show(cx: &mut App, it: &Item) {
    match &it.show {
        Some(p) if p.page == "instance" || p.page == "home" => {
            notes::show_instance(cx, &p.key, &p.instance);
        }
        _ => run(cx, Cmd::Bell),
    }
}

/// Presses `f` on `it` from outside the window; `false` when it asks first, so its page should open instead.
pub(super) fn press(cx: &mut App, it: &Item, f: &Fix) -> bool {
    match outside(it, f) {
        Outside::Page => return false,
        Outside::Clean => {
            crate::app::with_window(cx, |h, cx| {
                let _ = h.update(cx, |root, window, cx| {
                    root.open_settings(Some(crate::settings::Section::Machine), false, window, cx);
                    if let Some(s) = root.pages.settings.clone() {
                        s.update(cx, |s, cx| s.clear("all", cx));
                    }
                });
            });
        }
        Outside::Verb(k, name, v) => acts(cx, |a, cx| a.run_verbs(&k, v, vec![name], cx)),
        Outside::Holder(k, name, pid) => acts(cx, |a, cx| a.stop_holder_for(&k, &name, pid, cx)),
        Outside::Stack(k, action) => acts(cx, |a, cx| a.stack(&k, action, cx)),
        Outside::Dismiss(k) => {
            // One list in two places: the menu bar's and the window's both let its items go without "fixed".
            let dir = key_str(&k);
            super::quiet_menu(&dir, cx);
            if let Some(h) = cx.try_global::<crate::app::State>().and_then(|s| s.window) {
                let _ = h.update(cx, |root, _, _| root.attn.quiet(&dir));
            }
            acts(cx, |a, cx| a.dismiss_failure(&k, cx));
        }
    }
    true
}
