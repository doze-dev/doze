//! The toolbar over the Tiles, the List and the Grid: the filter box and its key, and the Sleep all button at the head
//! of the services' switches; and the stack head's ⋯ menu as the overview answers it (the Library answers it for its rows).

use doze_desk::act::StackAction;
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px};
use gpui_component::input::Input;

use super::{OverviewView, View};
use crate::kit::{Btn, btn_led, chip_of, s};
use crate::theme::{Tokens, ty};
use crate::widgets::{Mono as _, tip};

/// `.toolbar .filter`: the filter box and its key. With the keys in it, its frame takes the accent's tint, easing
/// over 120 ms (Go `.filter:focus-within`, `transition: border-color 120ms`).
pub(super) fn filter(
    t: &Tokens,
    v: &OverviewView,
    cx: &mut Context<OverviewView>,
) -> impl IntoElement {
    let (frame, moving) = crate::widgets::input_frame(t, "overview/filter", v.filter_on);
    let all = has_sleep_all(v.view).then(|| sleep_all(t, v, cx)).flatten();
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(12.))
        .px(px(28.))
        .pb(px(14.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(28.))
                .w(px(260.))
                .min_w(px(140.))
                .flex_shrink(1.)
                .pl(px(2.))
                .pr(px(8.))
                .rounded(px(7.))
                .border_1()
                .border_color(frame)
                .bg(t.well)
                .child(crate::motion::tick(moving))
                .child(
                    div().flex_1().child(
                        Input::new(&v.filter)
                            .appearance(false)
                            .text_size(px(ty::SM)),
                    ),
                )
                // `.filter kbd`: a quiet chip, dim on the selection colour.
                .child(
                    div()
                        .px(px(5.))
                        .rounded(px(4.))
                        .bg(t.sel)
                        .mono_face()
                        .text_size(px(ty::XS))
                        .line_height(px(ty::LH_15))
                        .font_weight(ty::SEMIBOLD)
                        .text_color(t.dim)
                        .child(s(&chip_of("Filter"))),
                ),
        )
        .child(div().flex_1())
        .children(all)
}

/// What Wake all's hover title says.
const WAKE_TITLE: &str = "Wake everything: every service, with what it needs";

/// Whether Sleep all stands over this view: over the Tiles and the List, whose services have switches. There it says
/// itself that everything is going to sleep; on the other views the head's status line does ([`super::head`]).
pub(super) fn has_sleep_all(view: View) -> bool {
    matches!(view, View::Tiles | View::List)
}

/// Sleep all, over the services' switches (the owner's place for it: "right above all the other toggles"), at the
/// page's right edge as the head's controls are. It is a button, not a switch: it is something done once, not a state the stack is left in,
/// and a third switch looked the same as Up and as a service's own (the owner, 2026-12-23). The moon and "Sleep all"
/// while anything is awake: a press puts every service to sleep and the daemon stays up (`doze sleep`). While that is
/// under way it is its spinner and words, and takes no press. Once all are asleep it is Wake all, with a sun, and a
/// press wakes every service with what it needs (`doze wake`). A connection wakes only what it reaches, and nothing
/// connects to a consumer told never to sleep, so without Wake all, Sleep all was a one-way street (the owner,
/// 2026-12-06). All asleep with nothing to press (the stack busy, or its daemon not answering) is the all-asleep
/// sentence alone; awake with nothing to press is Sleep all, faded.
fn sleep_all(t: &Tokens, v: &OverviewView, cx: &mut Context<OverviewView>) -> Option<AnyElement> {
    use crate::library::menu::{MOON_TITLE, Moon};
    let state = v.moon(cx);
    if state == Moon::Hidden {
        return None;
    }
    let (waking, can_wake) = (v.waking_all(cx), v.can_wake_all(cx));
    let (working, ready) = (state == Moon::Working || waking, state == Moon::Ready);
    let words = match state {
        Moon::Working => "putting all to sleep…",
        _ if waking => "waking all…",
        _ if can_wake => "Wake all",
        _ if v.home.asleep => doze_desk::ALL_ASLEEP,
        _ => "Sleep all",
    };
    let asleep = v.home.asleep && !waking;
    let mark = if working {
        crate::widgets::spinner("sleep-all-spin", 13., t.cool)
    } else if can_wake {
        crate::widgets::icon("icons/sun.svg", 14., t.dim).into_any_element()
    } else {
        let tone = if asleep { t.cool } else { t.dim };
        crate::widgets::icon("icons/moon.svg", 14., tone).into_any_element()
    };
    // Words alone, in the cool colour, where there is nothing to press and they say what is so (asleep, or on its way).
    let said = working || (asleep && !can_wake);
    let kind = if said { Btn::Quiet } else { Btn::Plain };
    let el = btn_led(t, "sleep-all", (Some(mark), words), "", kind, None)
        .debug_selector(|| "sleep-all".to_owned())
        .h(px(28.))
        .when(said, |d| d.text_color(t.cool))
        .when(!(ready || can_wake), |d| d.cursor_default())
        .when(!(ready || can_wake || said), |d| d.opacity(0.4))
        .tooltip(tip(if can_wake || waking {
            WAKE_TITLE
        } else {
            MOON_TITLE
        }))
        .when(ready, |d| {
            d.on_click(cx.listener(|this, _, _, cx| this.sleep_all(cx)))
        })
        .when(can_wake, |d| {
            d.on_click(cx.listener(|this, _, _, cx| this.wake_all(cx)))
        });
    Some(el.into_any_element())
}

impl crate::library::menu::MenuHost for OverviewView {
    fn menu_act(&mut self, _: &str, action: StackAction, cx: &mut Context<Self>) {
        self.menu = false;
        self.stack_act(action, cx);
    }

    fn menu_sleep(&mut self, _: &str, cx: &mut Context<Self>) {
        self.menu = false;
        self.sleep_all(cx);
        cx.notify();
    }

    fn menu_choose(&mut self, _: &str, cx: &mut Context<Self>) {
        self.menu = false;
        self.choose_start(cx);
    }

    fn menu_reveal(&mut self, dir: &str, file: bool, cx: &mut Context<Self>) {
        self.menu = false;
        let dir = std::path::Path::new(dir);
        if file {
            crate::outward::open_path(cx, &dir.join("doze.hcl"));
        } else {
            crate::outward::reveal(cx, dir);
        }
        cx.notify();
    }

    fn menu_close(&mut self, cx: &mut Context<Self>) {
        self.menu = false;
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{View, has_sleep_all};

    /// While everything goes to sleep the page says so once: on the button over the Tiles and the List, in the head's
    /// status line on a view that has no button.
    #[test]
    fn going_to_sleep_is_said_in_one_place() {
        for view in [View::Tiles, View::List] {
            assert!(has_sleep_all(view), "{}", view.word());
        }
        for view in [View::Map, View::Grid, View::Setup] {
            assert!(!has_sleep_all(view), "{}", view.word());
        }
    }
}
