//! A container's Shell tab in a gpui test window over the made-up machine's fixed engine (its shell is the scripted one,
//! `doze_desk::containers::shell::fixture`): a running container's shell opens with the tab and takes the keys a
//! terminal takes (Escape and bare letters included), ⌘K clears, ctrl-d ends it with its code and Start again opens
//! another; a sleeping container is not woken by looking; the session ends when the page closes.

use gpui::{Entity, TestAppContext, VisualTestContext};

use crate::containers::{ContainersView, PageTab};
use crate::shell::tests::window_with;
use crate::shell::{Root, Screen};
use doze_desk::containers::shell::{Press, Session};

fn tab(root: &Entity<Root>, vcx: &mut VisualTestContext) -> Entity<ContainersView> {
    vcx.update(|_, cx| root.read(cx).containers.clone())
}

fn screen_text(c: &Entity<ContainersView>, vcx: &mut VisualTestContext) -> Vec<String> {
    vcx.update(|_, cx| {
        c.read(cx)
            .shell
            .screen
            .as_ref()
            .map(|s| s.frame().text())
            .unwrap_or_default()
    })
}

/// The scripted shell echoes on a thread of its own: waits for what it says to arrive.
fn settle(vcx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    for _ in 0..400 {
        vcx.run_until_parked();
        if done(vcx) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn session(c: &Entity<ContainersView>, vcx: &mut VisualTestContext) -> Session {
    vcx.update(|_, cx| c.read(cx).shell.session.clone())
}

fn opened<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
) -> (
    crate::source::Source,
    Entity<ContainersView>,
    &'a mut VisualTestContext,
) {
    let (src, root, vcx) = window_with(cx, "market", Some("day"));
    vcx.update(|window, cx| root.update(cx, |r, cx| r.go(Screen::Containers, window, cx)));
    let c = tab(&root, vcx);
    let n = name.to_owned();
    vcx.update(|_, cx| c.update(cx, |v, cx| v.open(&n, PageTab::Shell, cx)));
    vcx.run_until_parked();
    (src, c, vcx)
}

#[gpui::test]
fn a_running_container_s_shell_opens_with_the_tab_and_takes_the_keys(cx: &mut TestAppContext) {
    let (_src, c, vcx) = opened(cx, "blog-api-1");
    assert_eq!(session(&c, vcx), Session::Live);
    let shown = screen_text(&c, vcx);
    assert!(shown.iter().any(|l| l.ends_with("# ls -l")), "{shown:?}");
    // Bare letters (z is Sleep now on the page) and Escape go to the shell, not the app.
    vcx.simulate_keystrokes("z s");
    vcx.simulate_keystrokes("escape");
    settle(vcx, |vcx| {
        screen_text(&c, vcx).iter().any(|l| l.ends_with("/app# zs"))
    });
    let shown = screen_text(&c, vcx);
    assert!(shown.iter().any(|l| l.ends_with("/app# zs")), "{shown:?}");
    assert!(
        vcx.update(|_, cx| c.read(cx).open.is_some()),
        "escape stays on the page"
    );
    vcx.simulate_keystrokes("cmd-k");
    vcx.run_until_parked();
    let shown = screen_text(&c, vcx);
    assert!(
        shown[0].ends_with("/app# zs") && shown[1].is_empty(),
        "{shown:?}"
    );
    vcx.simulate_keystrokes("ctrl-d");
    settle(vcx, |vcx| session(&c, vcx) != Session::Live);
    assert_eq!(session(&c, vcx), Session::Ended(Some(0)));
    let shown = screen_text(&c, vcx);
    assert!(
        shown.iter().any(|l| l.ends_with("exit")),
        "the screen stays: {shown:?}"
    );
    vcx.update(|_, cx| c.update(cx, |v, cx| v.shell_press(Press::Shell, cx)));
    vcx.run_until_parked();
    assert_eq!(session(&c, vcx), Session::Live, "Start again");
}

#[gpui::test]
fn the_session_is_kept_across_tabs_and_ends_with_the_page(cx: &mut TestAppContext) {
    let (_src, c, vcx) = opened(cx, "blog-api-1");
    vcx.simulate_keystrokes("a b");
    settle(vcx, |vcx| {
        screen_text(&c, vcx).iter().any(|l| l.ends_with("/app# ab"))
    });
    vcx.update(|_, cx| c.update(cx, |v, cx| v.set_tab(PageTab::Logs, cx)));
    vcx.update(|_, cx| c.update(cx, |v, cx| v.set_tab(PageTab::Shell, cx)));
    vcx.run_until_parked();
    assert_eq!(session(&c, vcx), Session::Live);
    assert!(screen_text(&c, vcx).iter().any(|l| l.ends_with("/app# ab")));
    vcx.update(|_, cx| c.update(cx, |v, cx| v.open("blog-web-1", PageTab::Overview, cx)));
    vcx.run_until_parked();
    let (who, s, screen) = vcx.update(|_, cx| {
        let p = &c.read(cx).shell;
        (p.who.clone(), p.session.clone(), p.screen.is_some())
    });
    assert_eq!((who.as_str(), s, screen), ("", Session::Idle, false));
}

#[gpui::test]
fn a_sleeping_container_is_not_woken_by_looking(cx: &mut TestAppContext) {
    let (_src, c, vcx) = opened(cx, "blog-db-1");
    assert_eq!(session(&c, vcx), Session::Idle);
    assert!(vcx.update(|_, cx| c.read(cx).shell.screen.is_none()));
    vcx.update(|_, cx| c.update(cx, |v, cx| v.shell_press(Press::Shell, cx)));
    vcx.run_until_parked();
    assert_eq!(session(&c, vcx), Session::Live, "Start shell opens it");
}
