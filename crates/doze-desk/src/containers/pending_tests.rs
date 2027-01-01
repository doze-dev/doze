#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::*;
use crate::containers::fixtures::{NOW, day};
use crate::containers::{containers, project};

fn web(phase: ContainerPhase) -> Container {
    let mut c = day()
        .containers
        .iter()
        .find(|c| c.name == "blog-web-1")
        .cloned()
        .unwrap();
    c.phase = phase;
    c
}

fn moved(c: &Container, phase: ContainerPhase, started: Option<u64>) -> Container {
    let mut c = c.clone();
    c.phase = phase;
    if started.is_some() {
        c.started_ms = started;
    }
    c
}

/// Press, then the engine's event, then cleared: each ask from where it was pressed, the words while it waits, the
/// phase the event brings, and whether that event clears it. An event that does not show the ask done leaves it.
#[test]
fn press_then_event_then_cleared() {
    use ContainerPhase::{Asleep, Created, Exited, Running, Waking};
    let later = Some(NOW + 5_000);
    let table = [
        // (pressed, from, event's phase, a new start, cleared)
        (Busy::Starting, Exited, Running, later, true),
        (Busy::Starting, Created, Running, later, true),
        (Busy::Starting, Asleep, Waking, None, true),
        (Busy::Starting, Exited, Exited, None, false),
        // It started and stopped again before the list looked: the new start shows the ask done.
        (Busy::Starting, Exited, Exited, later, true),
        (Busy::Stopping, Running, Exited, None, true),
        (Busy::Stopping, Asleep, Exited, None, true),
        (Busy::Stopping, Running, Running, None, false),
        // A restart is not done when it stops, only once it has started again.
        (Busy::Restarting, Running, Exited, None, false),
        (Busy::Restarting, Running, Running, later, true),
    ];
    for (busy, from, to, started, cleared) in table {
        let c = web(from);
        let mut p = Pending::default();
        assert!(p.press(&c, busy, NOW), "{busy:?} from {from:?}");
        assert_eq!(p.busy("blog-web-1"), Some(busy));
        let word = p.busy("blog-web-1").map(Busy::doing);
        assert_eq!(word, Some(busy.doing()));
        let settled = p.settle(&[moved(&c, to, started)], NOW + 1_000);
        let want = if cleared {
            vec![Settled::Done("blog-web-1".into())]
        } else {
            Vec::new()
        };
        assert_eq!(settled, want, "{busy:?} from {from:?} to {to:?}");
        assert_eq!(p.busy("blog-web-1").is_none(), cleared);
        assert!(
            settled.iter().all(|s| s.said().is_none()),
            "done says nothing"
        );
    }
}

/// Press, then the time limit, then the failure: nothing moves, and at the limit (not before) it leaves as late,
/// with the words the failure path says.
#[test]
fn press_then_time_limit_then_failure() {
    let c = web(ContainerPhase::Running);
    let mut p = Pending::default();
    p.press(&c, Busy::Stopping, NOW);
    assert_eq!(p.next_due(), Some(NOW + LIMIT_MS));
    assert!(
        p.settle(std::slice::from_ref(&c), NOW + LIMIT_MS - 1)
            .is_empty()
    );
    assert_eq!(p.busy("blog-web-1"), Some(Busy::Stopping));
    let late = p.settle(std::slice::from_ref(&c), NOW + LIMIT_MS);
    assert_eq!(
        late,
        [Settled::Late {
            name: "blog-web-1".into(),
            busy: Busy::Stopping
        }]
    );
    assert_eq!(
        late[0].said().as_deref(),
        Some(
            "blog-web-1 is still stopping after 30 s. It goes on, and this page shows when it is done."
        )
    );
    assert!(p.is_empty() && p.next_due().is_none());
    let mut p = Pending::default();
    p.press(&c, Busy::Restarting, NOW);
    let late = p.settle(&[c], NOW + LIMIT_MS);
    assert_eq!(
        late[0].said().as_deref(),
        Some(
            "blog-web-1 is still restarting after 30 s. It goes on, and this page shows when it is done."
        )
    );
}

/// Repeated presses are one: the second asks nothing and keeps the first's clock; a refusal clears it; a container
/// that went clears it.
#[test]
fn repeated_presses_are_one() {
    let c = web(ContainerPhase::Running);
    let mut p = Pending::default();
    assert!(p.press(&c, Busy::Stopping, NOW));
    assert!(!p.press(&c, Busy::Stopping, NOW + 10_000), "a second press");
    assert!(
        !p.press(&c, Busy::Starting, NOW + 10_000),
        "another while under way"
    );
    let before = p.clone();
    p.press(&c, Busy::Stopping, NOW + 20_000);
    assert_eq!(p, before, "nothing changed");
    assert_eq!(
        p.settle(std::slice::from_ref(&c), NOW + LIMIT_MS).len(),
        1,
        "late on the first press's clock"
    );
    p.press(&c, Busy::Starting, NOW);
    p.refused("blog-web-1");
    assert!(p.is_empty(), "refused: the refusal speaks");
    p.press(&c, Busy::Starting, NOW);
    assert_eq!(
        p.settle(&[], NOW),
        [Settled::Done("blog-web-1".into())],
        "gone"
    );
}

/// A project's button presses each member and the group; the group says it until its last member is done, a
/// second press of it asks nothing, a member waiting for its turn is never late, and its turn starts its clock.
#[test]
fn a_projects_button_is_pressed_until_its_last_member_is_done() {
    let mut e = day();
    for c in &mut e.containers {
        if c.name.starts_with("blog-") {
            c.phase = ContainerPhase::Exited;
        }
    }
    let run = project::run(&e, "blog", project::ProjectAct::StartAll);
    assert_eq!(run.start, ["blog-api-1", "blog-db-1", "blog-web-1"]);
    let mut p = Pending::default();
    assert_eq!(
        p.press_group("compose/blog", run.busy, &run.pressed),
        run.start
    );
    assert!(
        p.press_group("compose/blog", run.busy, &run.pressed)
            .is_empty()
    );
    assert_eq!(p.group("compose/blog"), Some(Busy::Starting));
    assert_eq!(p.next_due(), None, "no clock before a member's turn");
    p.sent("blog-api-1", NOW);
    p.sent("blog-db-1", NOW);
    let mut now = e.containers.clone();
    for c in &mut now {
        if c.name == "blog-api-1" || c.name == "blog-db-1" {
            c.phase = ContainerPhase::Running;
        }
    }
    assert_eq!(p.settle(&now, NOW + 1_000).len(), 2);
    assert_eq!(
        p.group("compose/blog"),
        Some(Busy::Starting),
        "web still under way"
    );
    assert!(
        p.settle(&now, NOW + 10 * LIMIT_MS).is_empty(),
        "web waits for its turn: not late"
    );
    p.sent("blog-web-1", NOW + 20_000);
    assert!(p.settle(&now, NOW + 19_999 + LIMIT_MS).is_empty());
    assert_eq!(p.settle(&now, NOW + 20_000 + LIMIT_MS).len(), 1);
    assert_eq!(p.group("compose/blog"), None, "gone with its last member");
}

/// A member already under way on its own is left to its own press: the group does not press it again, nor restart
/// its clock.
#[test]
fn a_group_press_leaves_a_member_already_under_way() {
    let e = day();
    let web = e
        .containers
        .iter()
        .find(|c| c.name == "blog-web-1")
        .unwrap();
    let mut p = Pending::default();
    p.press(web, Busy::Stopping, NOW);
    let run = project::run(&e, "blog", project::ProjectAct::StopAll);
    let pressed = p.press_group("compose/blog", run.busy, &run.pressed);
    assert!(!pressed.contains(&"blog-web-1".to_owned()), "{pressed:?}");
    assert!(!pressed.is_empty());
    assert_eq!(
        p.next_due(),
        Some(NOW + LIMIT_MS),
        "web keeps its first clock"
    );
}

/// The list and the page as they show the asks: the row's word, the project's head, the page's button.
#[test]
fn the_list_and_the_page_say_what_is_under_way() {
    let e = day();
    let mut p = Pending::default();
    let run = project::run(&e, "blog", project::ProjectAct::StopAll);
    p.press_group("compose/blog", run.busy, &run.pressed);
    let mut page = containers(&e, true, NOW);
    p.mark(&mut page);
    let blog = page
        .groups
        .iter()
        .find(|g| g.key == "compose/blog")
        .unwrap();
    assert_eq!(blog.project.as_ref().unwrap().doing(), Some("Stopping…"));
    let words: Vec<&str> = blog.rows.iter().map(|r| r.doing).collect();
    assert_eq!(words, ["stopping…", "stopping…", "stopping…"]);
    let own = page.groups.iter().find(|g| g.key == "own").unwrap();
    assert!(own.rows.iter().all(|r| r.doing.is_empty()));
    let mut cp = crate::containers::container_page(&e, "blog-web-1", NOW).unwrap();
    p.mark_page(&mut cp);
    assert_eq!(cp.busy.map(Busy::label), Some("Stopping…"));
    assert_eq!((cp.pill.as_str(), cp.dot), ("stopping…", "b"));
}
