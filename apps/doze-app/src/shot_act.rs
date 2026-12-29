//! `doze-app shot --act …`: something done before the shot, through the same calls a key or a click makes, so
//! the shot shows the real dialog, sheet, toast, banner or page: a verb that asks, a stack action in flight or failed
//! (the fixture's stand-in doze takes two seconds, then fails as Go's fixture server does), a folder with no doze.hcl.
#![allow(clippy::disallowed_methods, reason = "a capture's set-up")]

use std::path::PathBuf;
use std::time::Duration;

use doze_control::Verb;
use doze_desk::StackKey;
use doze_desk::act::StackAction;
use doze_desk::favourites::{Favourite, page_of};
use doze_desk::page::console::Action;
use gpui::{AsyncApp, Context, Window, WindowHandle};

use crate::shell::Root;

/// A stack's key, by its name.
fn key(root: &Root, name: &str) -> Option<StackKey> {
    root.hub()
        .stacks()
        .into_iter()
        .find(|s| s.name == name)
        .map(|s| s.key)
}

/// A page, the other stacks and some that are gone as favourites, five in all, without the stack shown: the list a sixth has to wait on.
fn star_five(root: &Root, cx: &mut Context<Root>) {
    let mut five: Vec<Favourite> = Vec::new();
    for st in root.hub().stacks() {
        let page = st.instances.iter().find(|v| page_of(v).is_some());
        five.extend(page.map(|v| Favourite::of(&st, &v.name)));
        if root.key() != Some(&st.key) {
            five.push(Favourite::of(&st, ""));
        }
    }
    for name in ["billing", "notes", "blog", "old-site", "wiki"] {
        five.push(Favourite {
            key: format!("/gone/{name}"),
            stack: name.to_owned(),
            service: String::new(),
        });
    }
    for f in five.iter().take(doze_desk::favourites::MOST) {
        crate::favourites::add(f, cx);
    }
}

/// The acts [`start`] does not name: the Images page's clean-up, asked of the engine or caught at work, and a
/// stack's Sleep all and Wake all in flight; how long to wait for it.
fn others(root: &Root, act: &str, window: &mut Window, cx: &mut Context<Root>) -> u64 {
    match act {
        "toast-not-done" | "toast-goes-on" => say_not_done(root, act == "toast-not-done", cx),
        "still-runs" | "still-runs-aside" => still_runs(root, act == "still-runs", cx),
        "stops-long" | "stop-now" => stop_long(root, act == "stop-now", cx),
        "clean" => {
            root.containers.update(cx, |c, cx| c.clean(cx));
            1500
        }
        // The stack page's Sleep all and Wake all buttons, caught at work (the fixture daemon answers after 700 ms).
        "sleep-all" => {
            root.overview.update(cx, |o, cx| o.sleep_all(cx));
            150
        }
        "wake-all" => {
            root.overview.update(cx, |o, cx| o.wake_all(cx));
            150
        }
        // The star of the page shown; five stacks starred before it.
        "star" => {
            window.dispatch_action(Box::new(crate::actions::ToggleFavourite), cx);
            300
        }
        "star-five" => {
            star_five(root, cx);
            0
        }
        "clean-busy" => {
            root.containers.update(cx, |c, cx| {
                c.cleaning = true;
                c.refresh(cx);
            });
            0
        }
        _ => {
            eprintln!("doze-app shot: no act {act}");
            300
        }
    }
}

/// The running stack shown.
fn shown(root: &Root) -> Option<StackKey> {
    root.key().cloned()
}

/// A folder for the empty page, under the system's temp folder; with a package.json and a compose file when `found`.
fn folder(found: bool) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("doze-app-shot-{}", std::process::id()))
        .join(if found { "shopfront" } else { "notes" });
    let _ = std::fs::create_dir_all(&dir);
    if found {
        let _ = std::fs::write(
            dir.join("package.json"),
            r#"{"name":"shopfront","scripts":{"dev":"vite"}}"#,
        );
        let _ = std::fs::write(
            dir.join("docker-compose.yml"),
            "services:\n  db:\n    image: postgres:17\n",
        );
    }
    dir
}

/// Has another program hold `port` for a few seconds, as a stray dev server would (`nc`); the checks before Up name it.
/// Stopped by its own pid, never by name.
fn hold_port(port: u16) {
    // The shell stops its own `nc` (by the pid it started) after a few seconds, even when the shot has exited first.
    let script = format!("nc -l 127.0.0.1 {port} & p=$!; sleep 6; kill $p");
    if std::process::Command::new("sh")
        .args(["-c", &script])
        .spawn()
        .is_ok()
    {
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn produce() -> Action {
    Action {
        id: "produce".into(),
        label: "Produce a message".into(),
        key: 'P',
        destructive: false,
        hint: "message value".into(),
        resource: "orders".into(),
        row: String::new(),
        fields: Vec::new(),
    }
}

/// A stack action from its Library row, as its switch, its menu or ⌫ asks (the row is selected).
fn lib_act(root: &mut Root, name: &str, action: StackAction, cx: &mut Context<Root>) {
    let row = root
        .library
        .read(cx)
        .lib
        .stacks
        .iter()
        .find(|s| s.name == name)
        .map(|s| s.key.clone());
    if let Some(k) = row {
        root.library.update(cx, |l, cx| l.act(&k, action, cx));
    }
}

/// A stop of the stack shown that has taken long, or the question before one is ended (`ask`).
fn stop_long(root: &Root, ask: bool, cx: &mut Context<Root>) -> u64 {
    if let Some(k) = shown(root) {
        root.acts.update(cx, |a, cx| {
            if ask {
                return a.stack(&k, StackAction::DownNow, cx);
            }
            a.run_stack(&k, StackAction::Down, cx);
            a.age(&k, crate::act::LONG_STOP, cx);
        });
    }
    300
}

/// A stop that left something running, `told` or put aside: `DOZE_SHOT_SAY` is what doze said of it, `DOZE_SHOT_STATUS` its status after it.
fn still_runs(root: &Root, told: bool, cx: &mut Context<Root>) -> u64 {
    if let Some(k) = key(root, "acme") {
        let f = doze_desk::act::Failure {
            what: StackAction::Down.failed("acme"),
            problem: std::env::var("DOZE_SHOT_SAY").unwrap_or_default(),
            ..doze_desk::act::Failure::default()
        }
        .not_all_stopped("acme");
        let status = std::env::var("DOZE_SHOT_STATUS").ok();
        let known = doze_desk::still_runs::StillRuns::read(status.as_deref());
        root.acts.update(cx, |a, cx| {
            a.hub.set_still_runs(&k, known);
            if told {
                a.failed.insert(k, f);
            }
            cx.notify();
        });
    }
    500
}

/// A stack's sleep the engine did not follow, from a daemon from before doze followed the engine: the toast the app
/// says, whole. `DOZE_SHOT_SAY` says other words in its place, not as a failure for
/// `toast-goes-on`.
fn say_not_done(root: &Root, bad: bool, cx: &mut Context<Root>) -> u64 {
    let said = std::env::var("DOZE_SHOT_SAY").ok().or_else(|| {
        let c = doze_desk::containers::fixtures::stack::post_mail(false)?;
        let r =
            doze_containers_view::stack::route(&c, doze_containers_view::stack::StackVerb::Sleep)?;
        r.not_done_said(&c, true)
    });
    if let Some(said) = said {
        root.acts.update(cx, |a, cx| match bad {
            true => a.say(said, true, cx),
            false => {
                a.say_going(said, cx);
            }
        });
    }
    300
}

/// The acts that have a file of their own.
fn elsewhere(
    root: &mut Root,
    act: &str,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> Option<u64> {
    crate::shot_m3::start(root, act, window, cx)
        .or_else(|| crate::shot_blocks::start(root, act, window, cx))
        .or_else(|| crate::shot_shared::start(root, act, window, cx))
}

/// Does `act`; says how long to wait before the shot.
fn start(root: &mut Root, act: &str, window: &mut Window, cx: &mut Context<Root>) -> u64 {
    if let Some(wait) = elsewhere(root, act, window, cx) {
        return wait;
    }
    let acts = root.acts.clone();
    let (here, acme) = (shown(root), key(root, "acme"));
    let verb = |cx: &mut Context<Root>, name: &str, v: Verb| {
        if let Some(k) = &here {
            acts.update(cx, |a, cx| a.verb(k, name, v, cx));
        }
    };
    let stack = |cx: &mut Context<Root>, k: &Option<StackKey>, a: StackAction| {
        if let Some(k) = k {
            acts.update(cx, |x, cx| x.stack(k, a, cx));
        }
    };
    match act {
        "sleep" => verb(cx, "db", Verb::Sleep),
        "restart" => verb(cx, "db", Verb::Restart),
        "reset" | "reset-typed" => verb(cx, "db", Verb::Reset),
        "verb-busy" => {
            verb(cx, "cache", Verb::Sleep);
            return 150;
        }
        "stop" => lib_act(root, "shop", StackAction::Down, cx),
        "remove" => lib_act(root, "acme", StackAction::Remove, cx),
        "library-busy" => {
            lib_act(root, "acme", StackAction::UpLast, cx);
            return 500;
        }
        "action" | "action-typed" => {
            if let Some(k) = &here {
                acts.update(cx, |a, cx| a.action(k, "events", &produce(), cx));
            }
        }
        "copy" => window.dispatch_action(Box::new(crate::actions::CopyAddress), cx),
        "toast-fail" | "recent" | "failed" => {
            stack(cx, &acme, StackAction::UpLast);
            return 3200;
        }
        "preflight" => {
            hold_port(3000);
            stack(cx, &acme, StackAction::UpLast);
            return 1200;
        }
        // Refused by the question before `down`: the stack shown runs on under the banner.
        "restart-refused" => {
            stack(cx, &here, StackAction::Restart);
            return 1500;
        }
        "busy" => {
            stack(cx, &acme, StackAction::UpLast);
            return 500;
        }
        "start" => {
            if let Some(k) = &acme {
                acts.update(cx, |a, cx| a.choose_start(k, cx));
            }
        }
        // Tab from the page: the keys go to the first name, which selects its service (Go `Name` onFocus).
        "tab" | "tab-enter" => {
            window.focus_next(cx);
            window.focus_next(cx);
        }
        "empty" => root.open_dir(&folder(false), None, window, cx),
        "empty-found" => root.open_dir(&folder(true), None, window, cx),
        _ => return others(root, act, window, cx),
    }
    300
}

/// What follows once it has settled: the name typed, the Recent popover, tile 2.
fn then(root: &mut Root, act: &str, window: &mut Window, cx: &mut Context<Root>) {
    let typed = match act {
        "reset-typed" => Some("db"),
        "action-typed" => Some(r#"{"id": 42}"#),
        _ => None,
    };
    if let (Some(text), Some(d)) = (typed, root.dialog()) {
        d.update(cx, |d, cx| d.type_in(text, window, cx));
    }
    match act {
        "recent" => root.acts.update(cx, |a, cx| a.toggle_recent(cx)),
        // ⏎ on the name or the card Tab reached: a card is selected by it.
        "tab-enter" => window.dispatch_action(Box::new(crate::actions::Confirm), cx),
        _ => {}
    }
}

/// Runs `--act`, if one was asked for, and waits for it to settle; acts joined by `|` run in turn.
pub(crate) async fn run(cx: &mut AsyncApp, h: WindowHandle<Root>, act: Option<&str>) {
    let Some(acts) = act else { return };
    for act in acts.split('|') {
        let wait = h
            .update(cx, |root, window, cx| start(root, act, window, cx))
            .unwrap_or(0);
        cx.background_executor()
            .timer(Duration::from_millis(wait))
            .await;
        let _ = h.update(cx, |root, window, cx| then(root, act, window, cx));
        cx.background_executor()
            .timer(Duration::from_millis(250))
            .await;
    }
}
