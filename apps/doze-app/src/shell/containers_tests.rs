//! The Containers tab in a gpui test window over a fixture daemon and the storyboard's engine state (a fixed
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
        lines.unwrap().len(),
        3,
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
            matches!(&v.shown, Shown::Engine(Some(p)) if p.verb == Some("Sleep now…")),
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
