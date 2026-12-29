//! The page's head (name, folder, the view switch, the stack's switch), its banners, the strip of figures (or, for a
//! stopped stack, the strip that says what Up starts) and the keys bar.

use gpui::{Context, IntoElement, div, prelude::*, px, relative};

use super::{OverviewView, View};
use crate::kit::{Btn, btn, density, s};
use crate::outward::Probe as _;
use crate::theme::{Tokens, ty};
use crate::widgets::{switch, tip};
use doze_desk::overview::titles;

/// `.head`: the name, the folder and how long up (or stopped and when); the views; doze.hcl; All logs; Up.
pub(super) fn head(
    t: &Tokens,
    v: &OverviewView,
    cx: &mut Context<OverviewView>,
) -> impl IntoElement {
    let h = &v.home;
    let (shown, _, sleeping) = v.busy_shown(cx);
    let connecting = h.running
        && v.stack
            .as_ref()
            .is_some_and(|s| s.conn_shown(v.hub.now()) == doze_desk::Conn::Connecting);
    // Sleep all says it itself, where it is pressed: said here too, one page says one thing twice.
    let sleeping = sleeping && !super::toolbar::has_sleep_all(v.view);
    let mark = status(t, (shown, sleeping, connecting));
    let rest = if shown.is_some() {
        String::new()
    } else {
        line_rest(h)
    };
    let star = v.stack.as_ref().map(|st| {
        let f = doze_desk::favourites::Favourite::of(st, "");
        crate::favourites::star(t, &f, cx).into_any_element()
    });
    let out = way_out(t, v, cx);
    let line = title_line(t, (&h.stack, star), (&h.dir, &rest), mark, out);
    let busy = v.busy(cx).0;
    let switch = up(
        &if v.lost() { t.muted() } else { *t },
        (h.running, v.still_runs(), busy),
        (&h.key, v.menu),
        h.stopped.as_ref().is_some_and(|s| !s.problem.is_empty()),
        cx,
    )
    .into_any_element();
    let head = div()
        .relative()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(12.))
        .px(px(28.))
        .pt(px(22.))
        .pb(px(18.))
        .min_h(px(58.));
    let ways = ways(t, v, cx);
    let row = if v.width < ONE_LINE {
        // The ways to see the stack take a line of their own, in every view: the switch and the ⋯ are always there.
        head.child(line.child(switch)).child(
            line_of()
                .children(ways.0)
                .child(div().flex_1())
                .children(ways.1),
        )
    } else {
        head.child(line.children(ways.0).children(ways.1).child(switch))
    };
    // Go: the same `StackMenu` as the Library row's, for this stack.
    let st = doze_desk::library::LibStack {
        key: h.key.clone(),
        name: h.stack.clone(),
        dir: h.dir.clone(),
        running: h.running,
        live: true,
        declared: h.total,
        ..Default::default()
    };
    row.when(v.menu, |d| {
        d.child(crate::library::menu::menu(
            t,
            &st,
            (MENU_AT, busy.is_some()),
            cx,
        ))
    })
}

/// The button that ends the action under way, once there is one.
fn way_out(
    t: &Tokens,
    v: &OverviewView,
    cx: &mut Context<OverviewView>,
) -> Option<gpui::AnyElement> {
    let (label, title, action) = v.way_out(cx)?;
    let press = cx.listener(
        move |this: &mut OverviewView, _: &gpui::ClickEvent, _, cx| {
            this.stack_act(action.clone(), cx);
        },
    );
    let b = btn(t, "way-out", label, "", Btn::Plain, Some(Box::new(press)));
    Some(b.tooltip(tip(title)).into_any_element())
}

/// The window the whole head fits on one line in, with a stack's name of ordinary length, a status and the List's
/// density switch.
const ONE_LINE: f32 = 1040.;

/// The ways to see the stack: the views (and the List's density before them), then the links to its file and its logs.
fn ways(
    t: &Tokens,
    v: &OverviewView,
    cx: &mut Context<OverviewView>,
) -> (Vec<gpui::AnyElement>, Vec<gpui::AnyElement>) {
    let mut seen = Vec::new();
    if v.view == View::List {
        let e = cx.entity();
        let pick = density(t, v.density, move |d| {
            let e = e.clone();
            Box::new(move |_, _, cx| e.update(cx, |this, cx| this.set_density(d, cx)))
        });
        seen.push(pick.into_any_element());
    }
    seen.push(views(t, v, cx).into_any_element());
    // Setup is the stack's file, not a way to see its services: a quiet link like All logs, on
    // the same key (5).
    let file = go(
        t,
        "doze.hcl",
        "5",
        titles::SETUP,
        &crate::actions::ViewSetup,
    );
    // Go's key on it is L (shift-l: `e.key` "L"); ⌘L also opens All logs.
    let logs = go(
        t,
        "All logs",
        "L",
        titles::ALL_LOGS,
        &crate::actions::AllLogs,
    );
    (seen, vec![file.into_any_element(), logs.into_any_element()])
}

/// Where the head's menu hangs: 8 px into the foot of a head of one line, as Go's `top: calc(100% - 8px)`.
const MENU_AT: f32 = 70.;

/// The segmented switch: Tiles · List · Map · Grid. Setup is
/// not among them: it is the doze.hcl link beside All logs.
fn views(t: &Tokens, v: &OverviewView, cx: &mut Context<OverviewView>) -> impl IntoElement {
    div()
        .flex()
        .flex_none()
        .rounded(px(7.))
        .border_1()
        .border_color(t.line2)
        .bg(t.panel)
        .overflow_hidden()
        .children(View::BOARDS.into_iter().enumerate().map(|(i, view)| {
            let on = v.view == view;
            let label = match view {
                View::Tiles => "Tiles",
                View::List => "List",
                View::Map => "Map",
                View::Grid => "Grid",
                View::Setup => "Setup",
            };
            div()
                .id(("view", i))
                .h(px(28.))
                .px(px(11.))
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(ty::SM))
                .font_weight(ty::MEDIUM)
                .cursor_pointer()
                .when(on, |d| d.bg(t.sel).text_color(t.bright))
                .when(!on, |d| d.text_color(t.dim).hover(|d| d.text_color(t.text)))
                .when(i + 1 < View::BOARDS.len(), |d| {
                    d.border_r_1().border_color(t.line)
                })
                .child(label)
                .probe(format!("view-{}", view.word()), label)
                .on_click(cx.listener(move |this, _, _, cx| this.set_view(view, cx)))
        }))
}

/// The width of the box the stack's switch's label is in: room for "Stopping" at the label's size and weight. The
/// label is at its right end, by the switch, so "Up" and "Stopped" change nothing beside them.
const UP_LABEL_W: f32 = 60.;

/// What the label beside the switch says.
fn up_label(on: bool, still_runs: bool, busy: bool) -> &'static str {
    match (on, busy, still_runs) {
        (true, ..) => "Up",
        // What the page lists may be awake still.
        (false, true, _) => "Stopping",
        // Not known to be stopped.
        (false, false, true) => "Not up",
        (false, false, false) => "Stopped",
    }
}

/// `.swl`: the stack's switch with its state said before it, and ⋯. It is the page's only switch for the stack (Sleep
/// all is a button over the services' own switches: `toolbar::sleep_all`). The label follows the switch: "Up" in the
/// good colour while doze runs the stack, "Stopped" in the dim one while it does not.
/// While the stack stops the switch, faded, shows where it is going at once, and the label says "Stopping". While it
/// starts the switch is not faded, as a press on it ends the start, and its label is in the dim colour, as the stack is
/// not up yet; once the action has lasted a moment the head's status line says what it is doing ("Starting…").
fn up(
    t: &Tokens,
    (running, still_runs, busy): (bool, bool, Option<doze_desk::act::Busy>),
    (key, menu): (&str, bool),
    broken: bool,
    cx: &mut Context<OverviewView>,
) -> impl IntoElement {
    // The status line says what an action is doing ("Starting…", with its spinner); here the label only names the
    // switch's side, in a box of one width, so nothing beside it moves when it changes.
    let starts = busy.is_some_and(doze_desk::act::Busy::heading_up);
    let on = busy.map_or(running, doze_desk::act::Busy::heading_up);
    let label = up_label(on, still_runs, busy.is_some());
    let tone = match label {
        "Up" if !starts => t.good,
        "Not up" => t.warn,
        _ => t.dim,
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .w(px(UP_LABEL_W))
                .flex()
                .flex_none()
                .justify_end()
                .text_size(px(ty::SM))
                .font_weight(ty::SEMIBOLD)
                .text_color(tone)
                .child(label)
                .probe("stack-up", label),
        )
        .child(
            div()
                .id("stack-switch")
                .cursor_pointer()
                .debug_selector(|| "stack-switch".to_owned())
                .child(switch(
                    t,
                    &format!("stack/{key}"),
                    on,
                    true,
                    broken || (busy.is_some() && !starts),
                ))
                .tooltip(tip(if broken {
                    titles::BROKEN_UP
                } else if starts {
                    titles::STOP_STARTING
                } else {
                    titles::UP
                }))
                .when((busy.is_none() || starts) && !broken, |d| {
                    d.on_click(cx.listener(|this, _, _, cx| this.flip_stack(cx)))
                }),
        )
        .child(
            crate::library::menu::more(
                t,
                "stack-more",
                menu,
                |this: &mut OverviewView, _| this.menu = !this.menu,
                cx,
            )
            .debug_selector(|| "stack-more".to_owned()),
        )
}

/// The rest of the head's line, after the folder and the status: asleep, how long up, or stopped and when.
fn line_rest(h: &doze_desk::overview::Home) -> String {
    let mut parts: Vec<String> = Vec::new();
    if h.asleep {
        parts.push(doze_desk::ALL_ASLEEP.to_owned());
    }
    if !h.up.is_empty() {
        parts.push(format!("up {}", h.up));
    }
    if let Some(st) = &h.stopped {
        parts.extend([
            doze_desk::overview::Look::STOPPED.word.to_owned(),
            st.when.clone(),
        ]);
    }
    parts.retain(|p| !p.is_empty());
    parts.join(" · ")
}

/// The head's status line, after the folder: an action under way (its spinner, "Starting…"), every service going to
/// sleep, or the daemon being connected to (a still ring). In place, on the head's one line: nothing below moves.
fn status(
    t: &Tokens,
    (shown, sleeping, connecting): (Option<doze_desk::act::Busy>, bool, bool),
) -> Option<gpui::AnyElement> {
    let (words, spin) = if let Some(b) = shown {
        let mut w = format!("{}…", b.word());
        if let Some(first) = w.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        (w, true)
    } else if sleeping {
        ("Putting everything to sleep…".to_owned(), true)
    } else if connecting {
        ("connecting…".to_owned(), false)
    } else {
        return None;
    };
    let mark = if spin {
        crate::widgets::spinner("head-spin", 12., t.cool)
    } else {
        div()
            .size(px(8.))
            .flex_none()
            .rounded_full()
            .border_2()
            .border_color(t.cool)
            .into_any_element()
    };
    Some(
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .text_color(t.cool)
            .child(mark)
            .child(s(&words))
            .probe("stack-status", words)
            .into_any_element(),
    )
}

/// One line of the head.
fn line_of() -> gpui::Div {
    div().flex().items_center().gap(px(12.)).min_w_0()
}

/// The head's left: the stack's name and its star, its folder, its status (an action under way, connecting) with the
/// button that ends it, and the rest of the
/// line (asleep, how long it is up, or stopped and when).
fn title_line(
    t: &Tokens,
    (stack, star): (&str, Option<gpui::AnyElement>),
    (dir, rest): (&str, &str),
    status: Option<gpui::AnyElement>,
    way_out: Option<gpui::AnyElement>,
) -> gpui::Div {
    let path = if rest.is_empty() {
        dir.to_owned()
    } else {
        format!("{dir} · {rest}")
    };
    let path = path.as_str();
    let name = div()
        .min_w_0()
        .text_size(px(ty::XL))
        .font_weight(ty::HEADING)
        .text_color(t.bright)
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .child(s(stack));
    let folder = div()
        // It gives way first, all of it, before the name does.
        .flex_shrink(1000.)
        .min_w_0()
        .overflow_hidden()
        .text_ellipsis()
        .whitespace_nowrap();
    line_of()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .min_w(px(100.))
                .max_w(relative(0.4))
                .flex_shrink(1.)
                .child(name)
                .children(star),
        )
        .child(folder.text_color(t.dim).child(s(path)))
        .children(status)
        .children(way_out)
        .child(div().flex_1())
}

/// A quiet button that does what the action table's row does (All logs L), with Go's chip and title.
fn go(
    t: &Tokens,
    label: &'static str,
    chip: &str,
    title: &'static str,
    a: &dyn gpui::Action,
) -> impl IntoElement {
    let a = a.boxed_clone();
    btn(
        t,
        label,
        label,
        chip,
        Btn::Quiet,
        Some(Box::new(move |_, window, cx| {
            window.dispatch_action(a.boxed_clone(), cx)
        })),
    )
    .tooltip(tip(title))
}

#[cfg(test)]
mod tests {
    use super::up_label;

    #[test]
    fn a_stack_that_stops_is_not_said_to_be_stopped() {
        let said = |on, still_runs, busy| up_label(on, still_runs, busy);
        assert_eq!(said(false, false, true), "Stopping");
        assert_eq!(said(false, false, false), "Stopped");
        assert_eq!(said(false, true, false), "Not up");
    }
}
