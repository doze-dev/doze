//! The Containers tab in a gpui test window over a fixture daemon and the made-up machine's engine state (a fixed
//! state: nothing is asked of a real engine): the tab is always there, its pages read the fold, a container's page
//! reads its kept log, and the Engine page reads Docker's side.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::tests::window_with;
use super::{Root, Screen};
use crate::containers::{ContainersView, PageTab, Shown};
use doze_desk::containers::Pane;

fn tab(root: &Entity<Root>, vcx: &mut VisualTestContext) -> Entity<ContainersView> {
    vcx.update(|_, cx| root.read(cx).containers.clone())
}

#[gpui::test]
fn the_tab_lists_the_containers_by_group_and_opens_one(cx: &mut TestAppContext) {
    let (_src, root, vcx) = window_with(cx, "market", Some("day"));
    vcx.update(|window, cx| root.update(cx, |r, cx| r.go(Screen::Containers, window, cx)));
    vcx.run_until_parked();
    let c = tab(&root, vcx);
    let (groups, side) = vcx.update(|_, cx| {
        let v = c.read(cx);
        let groups: Vec<String> = match &v.shown {
            Shown::List(p) => p.groups.iter().map(|g| g.title.clone()).collect(),
            other => panic!("not the list: {other:?}"),
        };
        (groups, v.side.iter().map(|s| s.count).collect::<Vec<_>>())
    });
    assert_eq!(groups, ["blog", "market", "On their own"]);
    assert_eq!(side, [Some(5), Some(7), Some(4), None]);
    vcx.update(|_, cx| c.update(cx, |v, cx| v.open("blog-db-1", PageTab::Overview, cx)));
    vcx.run_until_parked();
    let (page, log) = vcx.update(|_, cx| {
        let v = c.read(cx);
        (
            matches!(&v.shown, Shown::Page(p) if p.page.name == "blog-db-1"),
            v.log.clone(),
        )
    });
    assert!(page, "blog-db-1's page");
    let (who, lines) = log.unwrap();
    assert_eq!(who, "blog-db-1");
    assert_eq!(
        (lines.lines.len(), lines.unread),
        (3, None),
        "its kept log, read without waking it"
    );
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(
        vcx.update(|_, cx| c.read(cx).open.is_none()),
        "esc goes back to the list"
    );
}

#[gpui::test]
fn the_engine_page_reads_dockers_side_and_offers_the_default_only_when_it_would_be_taken(
    cx: &mut TestAppContext,
) {
    let (_src, root, vcx) = window_with(cx, "market", Some("day"));
    vcx.update(|window, cx| root.update(cx, |r, cx| r.go(Screen::Containers, window, cx)));
    let c = tab(&root, vcx);
    vcx.update(|_, cx| c.update(cx, |v, cx| v.show(Pane::Engine, cx)));
    vcx.run_until_parked();
    let (engine, docker) = vcx.update(|_, cx| {
        let v = c.read(cx);
        (
            matches!(&v.shown, Shown::Engine(Some(p)) if p.verb == Some(doze_desk::containers::EngineVerb::Sleep { asks: true })),
            v.docker.clone(),
        )
    });
    assert!(
        engine,
        "the engine's page, asking before it stops what runs"
    );
    let d = docker.unwrap();
    assert!(d.offer_default);
    assert_eq!(d.rows[1].v, "/var/run/docker.sock is free");
}

#[gpui::test]
fn without_an_engine_the_tab_is_there_and_says_so(cx: &mut TestAppContext) {
    let (_src, root, vcx) = window_with(cx, "market", None);
    vcx.update(|window, cx| root.update(cx, |r, cx| r.go(Screen::Containers, window, cx)));
    vcx.run_until_parked();
    let c = tab(&root, vcx);
    let empty =
        vcx.update(|_, cx| matches!(&c.read(cx).shown, Shown::List(p) if p.groups.is_empty()));
    assert!(empty);
}

fn said(root: &Entity<Root>, vcx: &mut VisualTestContext) -> Vec<String> {
    vcx.update(|_, cx| {
        root.read(cx)
            .acts
            .read(cx)
            .notices
            .recent()
            .map(|n| n.text.clone())
            .collect()
    })
}

/// "Use Doze" runs `doze containers default` through the commands' library (a fixed
/// state runs nothing and says so), says what it said at the foot, and the Engine page shows it whole.
#[gpui::test]
fn use_doze_on_the_default_docker_sheet_runs_the_default_command(cx: &mut TestAppContext) {
    use doze_desk::containers::tools::Tool;
    let (_src, root, vcx) = window_with(cx, "market", Some("day"));
    vcx.update(|window, cx| {
        root.update(cx, |r, cx| {
            r.containers_dialog(
                doze_desk::containers::sheets::default_docker(None),
                window,
                cx,
            );
        })
    });
    vcx.run_until_parked();
    assert_eq!(super::tests::over(&root, vcx), "dialog");
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    assert_eq!(super::tests::over(&root, vcx), "");
    let ran = "(a fixture: `doze containers default` was not run)";
    assert!(
        said(&root, vcx).iter().any(|s| s == ran),
        "{:?}",
        said(&root, vcx)
    );
    let c = tab(&root, vcx);
    let tool = vcx.update(|_, cx| c.read(cx).said.as_ref().map(|s| s.tool));
    assert_eq!(tool, Some(Tool::MakeDefault));
}

/// A test (no preferences) never shows the adoption notice, whatever the engine holds.
#[gpui::test]
fn the_adoption_notice_never_shows_without_preferences(cx: &mut TestAppContext) {
    let (_src, root, vcx) = window_with(cx, "market", Some("day"));
    vcx.update(|_, cx| root.update(cx, |r, cx| r.status_tick(cx)));
    vcx.run_until_parked();
    assert_eq!(super::tests::over(&root, vcx), "");
}

/// Removing goes behind Undo: the container leaves the list at once, and Undo brings it back with nothing sent.
#[gpui::test]
fn undo_keeps_a_container_that_was_about_to_be_removed(cx: &mut TestAppContext) {
    let (_src, root, vcx) = window_with(cx, "market", Some("day"));
    vcx.update(|window, cx| root.update(cx, |r, cx| r.go(Screen::Containers, window, cx)));
    let c = tab(&root, vcx);
    let rows = |vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| match &c.read(cx).shown {
            Shown::List(p) => p.groups.iter().map(|g| g.rows.len()).sum::<usize>(),
            _ => 0,
        })
    };
    vcx.update(|_, cx| c.update(cx, |v, cx| v.remove_later(vec!["happy_kare".into()], cx)));
    vcx.run_until_parked();
    assert_eq!(rows(vcx), 4, "it leaves the list while Undo shows");
    vcx.update(|_, cx| c.update(cx, |v, cx| v.undo(cx)));
    vcx.update(|_, cx| c.update(cx, |v, cx| v.refresh(cx)));
    vcx.run_until_parked();
    assert_eq!(rows(vcx), 5);
    assert!(
        !said(&root, vcx)
            .iter()
            .any(|s| s.contains("no containers engine")),
        "nothing was asked of the engine"
    );
}

/// Home's two doors: each key opens its door, the Containers tab is the Containers screen drawn under Home, and
/// with it open the stacks' keys do not reach a stack.
#[gpui::test]
fn the_door_keys_open_each_door_and_the_containers_door_keeps_its_own_keys(
    cx: &mut TestAppContext,
) {
    use doze_desk::containers::doors::Door;
    let (_src, root, vcx) = window_with(cx, "market", Some("day"));
    let at = |root: &Entity<Root>, vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| {
            let r = root.read(cx);
            (r.screen.clone(), r.library.read(cx).door)
        })
    };
    vcx.simulate_keystrokes("cmd-shift-c");
    vcx.run_until_parked();
    assert_eq!(at(&root, vcx), (Screen::Containers, Door::Containers));
    let c = tab(&root, vcx);
    assert!(
        vcx.update(|window, cx| c.read(cx).focus.is_focused(window)),
        "the list has the keys"
    );
    // `s` sleeps every stack on the Home tab; behind the Containers tab it is not a stack's key.
    vcx.simulate_keystrokes("s");
    vcx.run_until_parked();
    let sleeping = vcx.update(|_, cx| {
        let key = root.read(cx).library.read(cx).selected.clone().unwrap();
        crate::act::acts(cx)
            .unwrap()
            .read(cx)
            .sleeping_all(&doze_desk::StackKey::new(&key))
    });
    assert!(!sleeping, "s reached a stack from the Containers tab");
    vcx.simulate_keystrokes("cmd-shift-s");
    vcx.run_until_parked();
    assert_eq!(at(&root, vcx), (Screen::Library, Door::Stacks));
    // ⌘0 is Home at the door it was left on: a test keeps no preferences, so the first door (stacks here).
    vcx.simulate_keystrokes("cmd-shift-c cmd-0");
    vcx.run_until_parked();
    assert_eq!(at(&root, vcx).1, Door::Stacks);
}

/// A container's Shell tab.
#[path = "ct_shell_tests.rs"]
mod shell_tab;

/// A Compose project's head: Stop all presses its members at once (rows and buttons say `stopping…` before the
/// engine answers), a second press asks nothing more, and the refusal of a missing engine clears them; the group
/// folds to its head and opens again; Remove project takes every member behind one Undo bar.
#[gpui::test]
fn a_projects_head_acts_on_the_project_and_folds(cx: &mut TestAppContext) {
    use doze_desk::act::Busy;
    use doze_desk::containers::project::ProjectAct;
    let (_src, root, vcx) = window_with(cx, "market", Some("day"));
    vcx.update(|window, cx| root.update(cx, |r, cx| r.go(Screen::Containers, window, cx)));
    let c = tab(&root, vcx);
    let blog = |vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| match &c.read(cx).shown {
            Shown::List(p) => p.groups.iter().find(|g| g.key == "compose/blog").cloned(),
            _ => None,
        })
    };
    let g = blog(vcx).unwrap();
    let p = g.project.clone().unwrap();
    assert_eq!(p.awake, "2 of 3 awake");
    assert_eq!(p.doing(), None);
    vcx.update(|_, cx| c.update(cx, |v, cx| v.project_act("blog", ProjectAct::StopAll, cx)));
    let g = blog(vcx).unwrap();
    assert_eq!(g.project.unwrap().doing(), Some("Stopping…"));
    assert!(g.rows.iter().all(|r| r.doing == "stopping…"));
    let before = vcx.update(|_, cx| c.read(cx).acts.clone());
    vcx.update(|_, cx| c.update(cx, |v, cx| v.project_act("blog", ProjectAct::StopAll, cx)));
    vcx.update(|_, cx| {
        c.update(cx, |v, cx| {
            v.ask(doze_desk::containers::Ask::Stop, "blog-web-1", false, cx)
        })
    });
    assert_eq!(
        vcx.update(|_, cx| c.read(cx).acts.clone()),
        before,
        "pressed again: nothing more"
    );
    vcx.run_until_parked();
    let acts = vcx.update(|_, cx| c.read(cx).acts.clone());
    assert_eq!(
        acts.busy("blog-web-1"),
        None::<Busy>,
        "the refusal clears it"
    );
    assert_eq!(acts.group("compose/blog"), None);
    vcx.update(|_, cx| c.update(cx, |v, cx| v.flip_fold("compose/blog", cx)));
    assert!(vcx.update(|_, cx| c.read(cx).folded.contains("compose/blog")));
    vcx.update(|_, cx| c.update(cx, |v, cx| v.flip_fold("compose/blog", cx)));
    assert!(vcx.update(|_, cx| c.read(cx).folded.is_empty() && c.read(cx).fold_floor.is_none()));
    vcx.update(|_, cx| c.update(cx, |v, cx| v.remove_project(&p, cx)));
    vcx.run_until_parked();
    assert!(blog(vcx).is_none(), "every member leaves while Undo shows");
    let pending = vcx.update(|_, cx| c.read(cx).pending.clone()).unwrap();
    assert_eq!(pending.names.len(), 3);
    assert_eq!(pending.project.as_deref(), Some("blog"));
    vcx.update(|_, cx| c.update(cx, |v, cx| v.undo(cx)));
}

/// An engine that hangs: its containers are shown as they were, and what is pressed is refused at once, not sent.
#[gpui::test]
fn an_engine_that_hangs_is_shown_as_it_was_and_asked_nothing(cx: &mut TestAppContext) {
    let (_src, root, vcx) = window_with(cx, "market", Some("hangs"));
    vcx.update(|window, cx| root.update(cx, |r, cx| r.go(Screen::Containers, window, cx)));
    vcx.run_until_parked();
    let c = tab(&root, vcx);
    let words: Vec<&str> = vcx.update(|_, cx| match &c.read(cx).shown {
        Shown::List(p) => (p.groups.iter())
            .flat_map(|g| g.rows.iter().map(|r| r.look.word))
            .collect(),
        other => panic!("not the list: {other:?}"),
    });
    assert!(
        words.contains(&"was awake") && !words.contains(&"awake"),
        "{words:?}"
    );
    vcx.update(|_, cx| {
        c.update(cx, |v, cx| {
            v.ask(doze_desk::containers::Ask::Stop, "blog-web-1", false, cx)
        })
    });
    assert_eq!(
        said(&root, vcx),
        [doze_desk::containers::last_word::NOT_SENT]
    );
    let busy = vcx.update(|_, cx| c.read(cx).acts.busy("blog-web-1"));
    assert_eq!(busy, None);
    // The page says it in its banner: no alert over it.
    let alerts = vcx.update(|_, cx| root.read(cx).attn.alerts.len());
    assert_eq!(alerts, 0);
}
