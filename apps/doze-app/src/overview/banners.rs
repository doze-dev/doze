//! The banners over the strip (Go `overview.tsx`, `app.tsx`): the daemon gone quiet at the top of the page; then a
//! running stack's doze.hcl that does not load (red, with the mistake shown where it is and Edit), doze.hcl changed
//! after the stack read it (with Restart the stack), and the stack's own domains not set up here (with Copy doze trust).
//! Each settles in as Go's `.banner` does (240 ms, from 6 px above).

use doze_desk::act::StackAction;
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px};

use super::OverviewView;
use crate::actions::EditConfig;
use crate::kit::{Btn, btn, flip_copied, s, says_copied};
use crate::outward::Probe as _;
use crate::theme::{Tokens, mix, ty};
use crate::widgets::{Mono as _, dot, tip};

/// `.banner`: a dot, a bold line and a dim one, tinted by its tone; buttons at the right. A note (the cool tone:
/// a domain to set up, doze.hcl changed) is drawn at note weight, a plain card with its dot and no coloured frame, so
/// it is not the strongest box on the page; a warning or a failure keeps its tinted frame.
fn banner(
    t: &Tokens,
    id: &'static str,
    tone: gpui::Hsla,
    (line, sub): (&str, &str),
    buttons: Vec<AnyElement>,
) -> AnyElement {
    let el = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(12.))
        .mx(px(28.))
        .mb(px(12.))
        .px(px(14.))
        .py(px(10.))
        .rounded(px(10.))
        .border_1()
        .map(|d| {
            if tone == t.cool {
                d.border_color(t.line).bg(t.panel)
            } else {
                d.border_color(mix(tone, t.panel, 50.))
                    .bg(mix(tone, t.panel, 10.))
            }
        })
        .child(dot(tone))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(1.))
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .font_weight(ty::SEMIBOLD)
                        .text_color(t.bright)
                        .child(s(line)),
                )
                .when(!sub.is_empty(), |d| {
                    d.child(div().text_size(px(ty::SM)).text_color(t.dim).child(s(sub)))
                }),
        )
        .children(buttons)
        .probe(id, line.to_owned());
    crate::motion::settle(id, el, 240)
}

/// The daemon is not answering, or has gone quiet (Go: `app.tsx`'s warn banner over every stack page, a dot and
/// the words alone). Connecting is no banner: it is every start's first moment (and a drop's, until it lasts), and an
/// insert at the top pushed the whole page down and back; the head's status line says "connecting…" in place.
pub(super) fn stale(t: &Tokens, v: &OverviewView) -> Option<AnyElement> {
    let b = &v.home.banner;
    let connecting = v
        .stack
        .as_ref()
        .is_some_and(|s| s.running && s.conn_shown(v.hub.now()) == doze_desk::Conn::Connecting);
    (!b.ok && !b.text.is_empty() && !connecting).then(|| {
        let key = v.key.clone().filter(|_| b.ends);
        let words = stale_words(b, &v.home.stack);
        stale_banner(t, &v.home.stack, &words, (b.since.is_some(), key))
    })
}

/// The banner's words for the stack `name`: since when, once its daemon does not answer.
pub(crate) fn stale_words(b: &doze_desk::overview::Banner, name: &str) -> String {
    match b.since {
        Some(t) => format!(
            "doze has not answered for {name} since {}",
            crate::instance::zone().hm(t)
        ),
        None => b.text.clone(),
    }
}

/// The banner of the stack `name`, whose daemon does not answer, with its words (the stack page's and an instance
/// page's), and for one that `hangs`, what to do; `ends` is the stack that it is time to offer that for.
pub(crate) fn stale_banner(
    t: &Tokens,
    name: &str,
    text: &str,
    (hangs, ends): (bool, Option<doze_desk::StackKey>),
) -> AnyElement {
    let sub = if hangs {
        format!(
            "What you see is from then. doze keeps asking.{}",
            match ends {
                Some(_) =>
                    format!(" If it stays like this, stop it now, then switch {name} on again."),
                None => String::new(),
            }
        )
    } else {
        String::new()
    };
    let stop = ends.map(|key| {
        let press = move |_: &gpui::ClickEvent, _: &mut gpui::Window, cx: &mut gpui::App| {
            if let Some(acts) = crate::act::acts(cx) {
                acts.update(cx, |a, cx| {
                    a.stack(&key, doze_desk::act::StackAction::DownNow, cx);
                });
            }
        };
        btn(
            t,
            "stop-now",
            "Stop it now…",
            "",
            Btn::Plain,
            Some(Box::new(press)),
        )
        .probe("stop-now", "Stop it now…")
        .into_any_element()
    });
    let said = banner(
        t,
        "banner-stale",
        if hangs { t.bad } else { t.warn },
        (text, &sub),
        stop.into_iter().collect(),
    );
    // Clear of the tabs: it is the first thing on the page.
    div().flex_none().pt(px(14.)).child(said).into_any_element()
}

/// The Containers screen's banner: its engine has not answered since `since`.
pub(crate) fn engine_banner(
    t: &Tokens,
    since: std::time::SystemTime,
    cx: &mut Context<crate::containers::ContainersView>,
) -> AnyElement {
    let command = doze_containers_view::Invocation::DOZE.cmd("doctor");
    let line = format!(
        "The containers engine has not answered since {}",
        crate::instance::zone().hm(since)
    );
    let sub = format!(
        "What you see is from then. doze keeps asking. If it stays like this, {command} says why and what ends it."
    );
    let label = match says_copied("engine-doctor", cx) {
        true => "Copied",
        false => "Copy the command",
    };
    let copy = cx.listener(move |_, _: &gpui::ClickEvent, _, cx| {
        crate::outward::copy(cx, &command);
        flip_copied("engine-doctor", cx);
    });
    let copy = btn(
        t,
        "engine-doctor",
        label,
        "",
        Btn::Plain,
        Some(Box::new(copy)),
    );
    let said = banner(
        t,
        "banner-engine",
        t.bad,
        (&line, &sub),
        vec![copy.into_any_element()],
    );
    // The screen has its own margins.
    div()
        .flex_none()
        .mx(px(-28.))
        .child(said)
        .into_any_element()
}

/// An instance page's word that its stack's doze.hcl does not load (Go `instance.tsx`, `inst.broken`): a warn banner
/// with See why, which goes to the stack's page, where the mistake is shown.
pub(crate) fn broken_banner(
    t: &Tokens,
    (broken, stack): (&str, &str),
    see_why: crate::kit::Click,
) -> AnyElement {
    let why =
        btn(t, "see-why", "See why", "", Btn::Plain, Some(see_why)).probe("see-why", "See why");
    banner(
        t,
        "banner-broken",
        t.warn,
        (
            &format!("{broken}: {stack} keeps running the file it started with."),
            "Nothing in it is applied until the file loads.",
        ),
        vec![why.into_any_element()],
    )
}

/// The banners of a stack's doze.hcl and domains, in Go's order.
pub(super) fn banners(
    t: &Tokens,
    v: &OverviewView,
    cx: &mut Context<OverviewView>,
) -> Vec<AnyElement> {
    let mut out = Vec::new();
    // The Setup tab shows the mistake over the file itself.
    if let Some(c) = v
        .home
        .config
        .as_ref()
        .filter(|_| v.view != super::View::Setup)
    {
        let name = std::path::Path::new(&c.file).file_name().map_or_else(
            || "doze.hcl".to_owned(),
            |n| n.to_string_lossy().into_owned(),
        );
        let edit = btn(
            t,
            "edit-hcl-running",
            &format!("Edit {name}"),
            "⌘E",
            Btn::Plain,
            Some(Box::new(|_, window, cx| {
                window.dispatch_action(Box::new(EditConfig), cx);
            })),
        )
        .probe("edit-hcl-running", format!("Edit {name}"));
        out.push(banner(
            t,
            "banner-config",
            t.bad,
            (
                &format!("{}: the stack keeps running as it was.", c.text),
                "Fix it in your editor; this page checks the file again each time it is saved. Once it loads, Restart the stack applies it: a running stack keeps the file it started with.",
            ),
            vec![edit.into_any_element()],
        ));
        out.push(crate::motion::settle(
            "srccard-running",
            super::strip::source_card(t, c),
            240,
        ));
    }
    if let Some(c) = &v.home.changed {
        let restart = btn(
            t,
            "restart-stack",
            "Restart the stack",
            "",
            Btn::Primary,
            Some(Box::new(cx.listener(|this, _, _, cx| {
                this.stack_act(StackAction::Restart, cx);
            }))),
        )
        .probe("restart-stack", "Restart the stack");
        out.push(banner(
            t,
            "banner-changed",
            t.cool,
            (
                &format!("{}.", c.text),
                "The stack runs the file as it was when it came up. Restarting it brings it down and up as last time, on the new file; data stays.",
            ),
            vec![restart.into_any_element()],
        ));
    }
    if let Some(su) = &v.home.setup {
        out.push(setup(t, su, cx));
    }
    if let Some(sk) = &v.home.skew {
        out.push(skew(t, sk, cx));
    }
    out
}

/// An older doze than the app's own (doze-desk `skew`): a daemon's is fixed by restarting the stack, which brings it
/// up on the app's doze; the CLI's by what the detail says.
fn skew(t: &Tokens, sk: &doze_desk::skew::Skew, cx: &mut Context<OverviewView>) -> AnyElement {
    let mut buttons = Vec::new();
    if sk.whose == doze_desk::skew::Whose::Daemon {
        buttons.push(
            btn(
                t,
                "restart-on-own",
                "Restart the stack",
                "",
                Btn::Primary,
                Some(Box::new(cx.listener(|this, _, _, cx| {
                    this.stack_act(StackAction::Restart, cx);
                }))),
            )
            .probe("restart-on-own", "Restart the stack")
            .into_any_element(),
        );
    }
    banner(t, "banner-skew", t.warn, (&sk.text, &sk.detail), buttons)
}

/// The domains' setup (Go `home.setup`): what is not reachable yet and what is missing; Set up the machine (one
/// password) where the app can ask (the run sheet, Repair), and the command to copy, for a terminal.
fn setup(
    t: &Tokens,
    su: &doze_desk::machine_names::Setup,
    cx: &mut Context<OverviewView>,
) -> AnyElement {
    let command = su.command.clone();
    let copy = div()
        .id("copy-trust")
        .flex()
        .flex_none()
        .items_center()
        .gap(px(5.))
        .h(px(30.))
        .px(px(12.))
        .rounded(px(7.))
        .text_size(px(ty::SM))
        .font_weight(ty::MEDIUM)
        .text_color(t.dim)
        .cursor_pointer()
        .hover(|d| d.text_color(t.bright))
        .child("Copy")
        .child(div().mono_face().child(s(&su.command)))
        .probe("copy-trust", format!("Copy {}", su.command))
        .tooltip(tip(doze_desk::titles::COPY_COMMAND))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.copy_text(&command, "the command", cx);
        }));
    let mut buttons = Vec::new();
    if su.prompt {
        buttons.push(
            btn(
                t,
                "set-up-machine",
                "Set up the machine",
                "",
                Btn::Primary,
                Some(Box::new(|_, window, cx| {
                    window.dispatch_action(Box::new(crate::actions::RepairMachine), cx);
                })),
            )
            .tooltip(tip(doze_desk::titles::SET_UP_MACHINE))
            .child(
                div()
                    .font_weight(ty::REGULAR)
                    .opacity(0.75)
                    .child("(one password)"),
            )
            .into_any_element(),
        );
    }
    buttons.push(copy.into_any_element());
    banner(t, "banner-setup", t.cool, (&su.text, &su.detail), buttons)
}

/// doze.hcl saved after the running stack read it (Go `ConfigChangedOf`).
pub(super) fn changed(
    st: &doze_desk::StackView,
    now: std::time::SystemTime,
) -> Option<doze_desk::overview::ConfigChanged> {
    // The newest of the config's files, not doze.hcl alone.
    let last = st.folder.stamp?;
    doze_desk::overview::config_changed(last.what, last.saved, st.read_at(), now)
}

#[cfg(all(test, feature = "capture"))]
#[path = "skew_tests.rs"]
mod skew_tests;
