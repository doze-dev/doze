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

fn click(vcx: &mut VisualTestContext, selector: &'static str) {
    let at = vcx.debug_bounds(selector).unwrap().center();
    vcx.simulate_click(at, gpui::Modifiers::default());
    vcx.run_until_parked();
}

/// With no container, the section's one row is the invitation: Copy puts the command on the clipboard and says so
/// at the foot, and Open (where All N would be) opens the Containers tab. Its card is a header and a row high, as
/// with one container.
#[gpui::test]
fn the_invitations_copy_takes_the_command_and_open_opens_the_tab(cx: &mut TestAppContext) {
    use doze_containers_view::home::{COPIED_COMMAND, INVITE_IMAGE, invite_command};
    let (_src, root, vcx) = window_with(cx, "market", Some("day-one"));
    vcx.update(|window, cx| root.update(cx, |r, cx| r.go(Screen::Library, window, cx)));
    let (_, card, _) = laid_out(vcx, (1280., 800.));
    let row = vcx.debug_bounds("home-invite").unwrap();
    assert!(
        (f32::from(card.size.height) - f32::from(row.size.height) * 2.).abs() < 12.,
        "the card is {:?} high, the row {:?}",
        card.size.height,
        row.size.height
    );
    click(vcx, "glance-copy");
    let command = invite_command(&doze_containers_view::Invocation::DOZE);
    assert!(command.ends_with(INVITE_IMAGE));
    let copied = vcx.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text()));
    assert_eq!(copied.as_deref(), Some(command.as_str()));
    assert!(said(&root, vcx).iter().any(|s| s == COPIED_COMMAND));
    click(vcx, "glance-all");
    let screen = vcx.update(|_, cx| root.read(cx).screen.clone());
    assert_eq!(screen, Screen::Containers);
}

/// No engine set up: the header offers Set up (on a Mac) in place of All N, and the invitation still shows.
#[gpui::test]
fn no_engine_offers_set_up_and_still_invites(cx: &mut TestAppContext) {
    // Nothing set up, and uninstalled on purpose: both offer Set up (which clears the note) and invite.
    for engine in ["no-engine", "engine-uninstalled"] {
        let (_src, root, vcx) = window_with(cx, "market", Some(engine));
        vcx.update(|window, cx| root.update(cx, |r, cx| r.go(Screen::Library, window, cx)));
        laid_out(vcx, (1280., 800.));
        assert!(vcx.debug_bounds("home-invite").is_some(), "{engine}");
        assert!(vcx.debug_bounds("glance-set-up").is_some(), "{engine}");
        assert!(vcx.debug_bounds("glance-all").is_none(), "{engine}");
        click(vcx, "glance-set-up");
        assert!(
            said(&root, vcx)
                .iter()
                .any(|s| s == doze_containers_view::home::SETTING_UP),
            "{engine}"
        );
    }
}
