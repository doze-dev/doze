//! Home in a gpui test window over the market fixture and the storyboard's engine: where its Containers section sits
//! (under the stacks, or pinned above the Machine line when the stacks would push it off), and the arrow keys
//! walking the stacks and then its containers.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use gpui::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px, size};

use super::tests::window_with;
use super::{Root, Screen};

/// The stacks' scroll, the Containers section and the Machine line, as last drawn at `w` by `h`.
fn laid_out(
    vcx: &mut VisualTestContext,
    (w, h): (f32, f32),
) -> (Bounds<Pixels>, Bounds<Pixels>, Bounds<Pixels>) {
    vcx.simulate_resize(size(px(w), px(h)));
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
    (
        vcx.debug_bounds("home-stacks").unwrap(),
        vcx.debug_bounds("home-containers").unwrap(),
        vcx.debug_bounds("home-machine").unwrap(),
    )
}

/// Where the section sits, as a table of window sizes: it follows the stacks (12 px under them) while they fit, and
/// pins above the Machine line (12 px over it) once they would push it off, the stacks scrolling above it.
#[gpui::test]
fn the_containers_section_follows_the_stacks_and_pins_only_when_they_would_push_it_off(
    cx: &mut TestAppContext,
) {
    let (_src, root, vcx) = window_with(cx, "market", Some("day"));
    vcx.update(|window, cx| root.update(cx, |r, cx| r.go(Screen::Library, window, cx)));
    // (size, pinned)
    let table = [
        ((1280., 800.), false),
        ((900., 720.), false),
        ((1280., 1000.), false),
        ((1280., 520.), true),
        ((900., 480.), true),
    ];
    for ((w, h), pinned) in table {
        let (stacks, section, machine) = laid_out(vcx, (w, h));
        let under = f32::from(section.top() - stacks.bottom());
        let over = f32::from(machine.top() - section.bottom());
        assert!(
            (under - 12.).abs() < 1.,
            "{w}x{h}: the section is {under} px under the stacks"
        );
        if pinned {
            assert!(
                (over - 12.).abs() < 1.,
                "{w}x{h}: pinned, yet {over} px over the Machine line"
            );
        } else {
            assert!(
                over > 13.,
                "{w}x{h}: the stacks fit, yet the section is pushed to the Machine line"
            );
        }
        assert!(section.bottom() <= machine.top(), "{w}x{h}: overlaps");
    }
}

fn selected(root: &Entity<Root>, vcx: &mut VisualTestContext) -> Option<String> {
    vcx.update(|_, cx| root.read(cx).library.read(cx).selected.clone())
}

/// The arrow keys go down the stacks and on into Home's containers; Enter on one opens its page in the tab.
#[gpui::test]
fn the_arrow_keys_reach_homes_containers_and_enter_opens_one(cx: &mut TestAppContext) {
    use doze_desk::containers::glance::container;
    let (_src, root, vcx) = window_with(cx, "market", Some("day"));
    vcx.update(|window, cx| root.update(cx, |r, cx| r.go(Screen::Library, window, cx)));
    vcx.run_until_parked();
    let first = selected(&root, vcx).unwrap();
    assert_eq!(container(&first), None, "a stack first");
    // Two stacks, then the containers, awake first: down twice is the first container.
    vcx.simulate_keystrokes("down down");
    vcx.run_until_parked();
    let at = selected(&root, vcx).unwrap();
    assert_eq!(container(&at), Some("blog-api-1"));
    vcx.simulate_keystrokes("up");
    vcx.run_until_parked();
    assert_eq!(
        container(&selected(&root, vcx).unwrap()),
        None,
        "back on a stack"
    );
    vcx.simulate_keystrokes("down enter");
    vcx.run_until_parked();
    let (screen, open) = vcx.update(|_, cx| {
        let r = root.read(cx);
        (r.screen.clone(), r.containers.read(cx).open.clone())
    });
    assert_eq!(screen, Screen::Containers);
    assert_eq!(open.as_deref(), Some("blog-api-1"));
}
