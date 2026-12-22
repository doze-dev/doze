//! The engine's settings on the Engine page: Limits (the memory ceiling and the CPUs, each on a slider; a size that
//! waits for the VM to sleep, with the page's own Sleep now) and Network (the proxy, Docker Hub's mirrors, the insecure
//! registries and the address range, each changed in a sheet over the page). Every word is the engine view's
//! (`doze_desk::containers::settings`); this draws them, reads them when the page opens or the engine itself
//! changed, and asks for a change off the UI thread. Nothing here runs on a timer.

use doze_containers_view::settings::{Change, Note};
use doze_containers_view::settings_scale::Scale;
use doze_desk::containers::settings::{Cards, Known, Size, Typed};
use doze_desk::containers::{EnginePage, Pane};
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px};

use super::{ContainersEvent, ContainersView};
use crate::instance::ui::{button, card, heading};
use crate::kit::{mono, s};
use crate::slider::{Slid, Slider, slider};
use crate::theme::{Tokens, alpha, ty};
use crate::widgets::{OnClick, seg};

/// The width of a row's name, in both cards: their values start on one line.
const NAME: f32 = 92.;
/// The most a size's slider widens to: wider, a stop is further than a small move of the hand.
const SLIDER: f32 = 340.;
/// The width of the word at either end of a slider (`16 GB`).
const END: f32 = 40.;
/// The room for memory's Auto, kept empty beside the CPUs so that both rails end on one line.
const AUTO: f32 = 58.;

/// A size's slider away from where the engine keeps it: held by the pointer, or let go at a stop the engine has
/// been asked for and has not answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Sliding {
    /// The size's row.
    label: &'static str,
    /// The stop its knob is at.
    stop: u32,
    /// The pointer still holds it.
    held: bool,
}

impl ContainersView {
    /// Reads the engine's settings off the UI thread, when the Engine page is the one shown; the page draws them
    /// once the hub has kept them. One read at a time; asked again meanwhile, it reads once more after.
    pub(super) fn read_settings(&mut self, cx: &mut Context<Self>) {
        if self.pane != Pane::Engine {
            return;
        }
        if self.reading_settings.is_some() {
            // Asked while a read is in flight (the VM changed phase meanwhile): one more once it is back.
            self.reading_settings = Some(true);
            return;
        }
        self.reading_settings = Some(false);
        let hub = self.hub.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .spawn(async move { hub.engine_settings() })
                .await;
            let _ = this.update(cx, |v, cx| {
                let again = v.reading_settings.take() == Some(true);
                v.refresh(cx);
                if again {
                    v.read_settings(cx);
                }
            });
        })
        .detach();
    }

    /// A size's slider moved. Dragging only moves the knob and the words beside it; letting go asks the engine
    /// for the stop, unless it is the one the size already stands at.
    fn slid(&mut self, label: &'static str, scale: Scale, slid: Slid, cx: &mut Context<Self>) {
        let next = match slid {
            Slid::To(stop) => Some(Sliding {
                label,
                stop,
                held: true,
            }),
            Slid::Let(stop) if stop == scale.stop() => None,
            Slid::Let(stop) => {
                self.change_setting(scale.change(stop), cx);
                Some(Sliding {
                    label,
                    stop,
                    held: false,
                })
            }
        };
        if next != self.sliding {
            self.sliding = next;
            cx.notify();
        }
    }

    /// A change of a setting: asked of the engine off the UI thread. Its answer is the settings after it, which
    /// the hub keeps and the page then shows; a refusal is said at the foot. Either way a slider let go for it
    /// goes back to where the engine keeps its size.
    pub(crate) fn change_setting(&mut self, change: Change, cx: &mut Context<Self>) {
        let hub = self.hub.clone();
        cx.spawn(async move |this, cx| {
            let asked = cx
                .background_executor()
                .spawn(async move { hub.engine_change(change) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.sliding.is_some_and(|s| !s.held) {
                    v.sliding = None;
                    cx.notify();
                }
                match asked {
                    Err(why) => v.refused("", why, cx),
                    Ok(()) => v.refresh(cx),
                }
            });
        })
        .detach();
    }
}

/// A row's name and, beside it, what it holds.
fn named(t: &Tokens, name: &str, body: impl IntoElement) -> gpui::Div {
    div()
        .flex()
        .gap(px(12.))
        .child(
            div()
                .w(px(NAME))
                .flex_none()
                .min_h(px(24.))
                .text_color(t.dim)
                .child(s(name)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .flex_1()
                .min_w_0()
                .child(body),
        )
}

fn notes(t: &Tokens, notes: &[Note]) -> impl IntoIterator<Item = gpui::Div> {
    notes
        .iter()
        .map(|n| {
            div()
                .text_size(px(ty::SM))
                .line_height(px(ty::LH_18))
                .text_color(if n.warns { t.warn } else { t.dim })
                .child(s(&n.text))
        })
        .collect::<Vec<_>>()
}

/// One size: what is in force, and the slider that moves it between its scale's ends, which stop short of the whole
/// machine. Memory has `Auto` beside it (lit while the engine decides), which hands the size back; the engine's
/// own CPUs are every core, more than the slider offers, so the CPUs have no such button.
fn size(
    t: &Tokens,
    ids: (&'static str, &'static str),
    size: &Size,
    sliding: Option<Sliding>,
    cx: &mut Context<ContainersView>,
) -> gpui::Div {
    let said = |words: String| div().min_h(px(24.)).text_color(t.bright).child(s(&words));
    let Some(scale) = size.scale else {
        return named(t, size.label, said(size.value.clone()));
    };
    let label = size.label;
    let (rail, back) = ids;
    let sliding = sliding.filter(|s| s.label == label);
    // While the knob is away from the kept size, the words say the stop it is at.
    let words = sliding.map_or_else(|| size.value.clone(), |s| scale.said(s.stop));
    let me = cx.weak_entity();
    let drawn = Slider {
        id: rail,
        steps: scale.steps(),
        at: sliding.map_or_else(|| scale.stop(), |s| s.stop),
        held: sliding.is_some_and(|s| s.held),
    };
    // Both rows' ends are as wide as each other, so the two rails start and end on one line.
    let end = |stop: u32| {
        div()
            .w(px(END))
            .flex_none()
            .text_size(px(ty::SM))
            .text_color(t.dim)
            .child(scale.word(stop))
    };
    let row = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(end(0).flex().justify_end())
        .child(
            slider(t, drawn, move |slid, cx| {
                let _ = me.update(cx, |v, cx| v.slid(label, scale, slid, cx));
            })
            .flex_1()
            .min_w(px(120.))
            .max_w(px(SLIDER)),
        )
        .child(end(scale.steps()))
        .child(div().w(px(AUTO)).flex_none().when(scale.memory, |d| {
            let own = scale.own && sliding.is_none();
            let click: OnClick = Box::new(cx.listener(move |v: &mut ContainersView, _, _, cx| {
                v.change_setting(scale.handed_back(), cx);
            }));
            // Already the engine's: pressing it again asks nothing.
            let auto = (
                div().child("Auto").into_any_element(),
                own,
                (!own).then_some(click),
            );
            d.debug_selector(move || back.to_owned())
                .child(seg(t, back, 11., vec![auto]))
        }));
    named(
        t,
        label,
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(6.))
            .child(said(words))
            .child(row),
    )
}

/// The Limits card: memory and CPUs, and under them a size that waits for the VM to sleep.
fn limits(
    t: &Tokens,
    k: &Known,
    p: &EnginePage,
    sliding: Option<Sliding>,
    cx: &mut Context<ContainersView>,
) -> gpui::Div {
    let mut c = card(t).child(heading(t, "Limits", None));
    let ids = [
        ("ct-limit-memory", "ct-limit-memory-auto"),
        ("ct-limit-cpus", ""),
    ];
    for (i, (id, row)) in ids.into_iter().zip(&k.sizes).enumerate() {
        c = c.child(
            size(t, id, row, sliding, cx)
                .when(i > 0, |d| d.pt(px(8.)).border_t_1().border_color(t.line)),
        );
    }
    if k.waits.is_empty() {
        return c;
    }
    let mut note = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .mt(px(4.))
        .px(px(12.))
        .py(px(10.))
        .rounded(px(8.))
        .bg(alpha(t.warn, 0.08))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .children(notes(t, &k.waits).into_iter().map(|n| n.text_color(t.text))),
        );
    // The page's own Sleep now, which asks first while containers run.
    if let Some(word) = p.verb.filter(|w| w.starts_with("Sleep")) {
        note = note.child(
            button(t, "ct-limit-sleep", word, "", false)
                .debug_selector(|| "ct-limit-sleep".to_owned())
                .on_click(cx.listener(move |v, _, _, cx| v.engine_verb(word, cx))),
        );
    }
    c.child(note)
}

/// One typed setting: what is in force, what to know about it, and the button that opens its sheet.
fn typed(t: &Tokens, id: &'static str, row: &Typed, cx: &mut Context<ContainersView>) -> gpui::Div {
    let label = row.label;
    let value = div()
        .flex()
        .flex_wrap()
        .gap_x(px(8.))
        .min_h(px(24.))
        .child(div().min_w_0().text_color(t.bright).child(s(&row.value)))
        .when(!row.aside.is_empty(), |d| {
            d.child(div().text_color(t.dim).child(s(&row.aside)))
        });
    let said = div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(value)
        .children(notes(t, &row.notes));
    named(t, label, said).items_start().child(
        button(t, id, "Change…", "", false)
            .h(px(26.))
            .debug_selector(move || id.to_owned())
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(ContainersEvent::Setting(label)))),
    )
}

/// The Network card.
fn network(t: &Tokens, k: &Known, cx: &mut Context<ContainersView>) -> gpui::Div {
    let ids = [
        "ct-net-proxy",
        "ct-net-mirrors",
        "ct-net-insecure",
        "ct-net-addresses",
    ];
    let mut c = card(t).child(heading(t, "Network", None));
    for (i, (id, row)) in ids.into_iter().zip(&k.network).enumerate() {
        c = c.child(
            typed(t, id, row, cx).when(i > 0, |d| d.pt(px(8.)).border_t_1().border_color(t.line)),
        );
    }
    c
}

/// The settings' cards: Limits beside Network (laid out by the page's `row`), one card that says the engine has
/// no settings, or nothing while they are not read.
pub(super) enum Drawn {
    Nothing,
    One(gpui::Div),
    Pair(gpui::Div, gpui::Div),
}

pub(super) fn cards(
    t: &Tokens,
    p: &EnginePage,
    sliding: Option<Sliding>,
    cx: &mut Context<ContainersView>,
) -> Drawn {
    match &p.settings {
        Cards::Unread => Drawn::Nothing,
        Cards::TooOld { what, fix } => Drawn::One(
            card(t)
                .child(heading(t, "Settings", None))
                .child(div().child(s(what)))
                .child(mono(fix.clone(), ty::SM, t.dim)),
        ),
        Cards::Known(k) => Drawn::Pair(limits(t, k, p, sliding, cx), network(t, k, cx)),
    }
}

/// The cards as the page's children.
pub(super) fn laid(
    drawn: Drawn,
    row: impl Fn(gpui::Div, gpui::Div) -> gpui::Div,
) -> Option<AnyElement> {
    match drawn {
        Drawn::Nothing => None,
        Drawn::One(card) => Some(card.into_any_element()),
        Drawn::Pair(a, b) => Some(row(a, b).into_any_element()),
    }
}
