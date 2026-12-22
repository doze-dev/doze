//! The engine's settings on the Engine page: Limits (the memory ceiling and the CPUs, pressed; a size that waits
//! for the VM to sleep, with the page's own Sleep now) and Network (the proxy, Docker Hub's mirrors, the insecure
//! registries and the address range, each changed in a sheet over the page). Every word is the engine view's
//! (`doze_desk::containers::settings`); this draws them, reads them when the page opens or the engine itself
//! changed, and asks for a change off the UI thread. Nothing here runs on a timer.

use doze_containers_view::settings::{Change, Note};
use doze_desk::containers::settings::{Cards, Known, Size, Typed};
use doze_desk::containers::{EnginePage, Pane};
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px};

use super::{ContainersEvent, ContainersView};
use crate::instance::ui::{button, card, heading};
use crate::kit::{mono, s};
use crate::theme::{Tokens, alpha, ty};
use crate::widgets::{OnClick, seg};

/// The width of a row's name, in both cards: their values start on one line.
const NAME: f32 = 92.;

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

    /// A pressed choice: asked of the engine off the UI thread. Its answer is the settings after it, which the hub
    /// keeps and the page then shows; a refusal is said at the foot.
    pub(crate) fn change_setting(&mut self, change: Change, cx: &mut Context<Self>) {
        let hub = self.hub.clone();
        cx.spawn(async move |this, cx| {
            let asked = cx
                .background_executor()
                .spawn(async move { hub.engine_change(change) })
                .await;
            let _ = this.update(cx, |v, cx| match asked {
                Err(why) => v.refused("", why, cx),
                Ok(()) => v.refresh(cx),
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

/// One size: what is in force, and its choices to press.
fn size(t: &Tokens, id: &'static str, size: &Size, cx: &mut Context<ContainersView>) -> gpui::Div {
    let value = div()
        .min_h(px(24.))
        .text_color(t.bright)
        .child(s(&size.value));
    if size.choices.is_empty() {
        return named(t, size.label, value);
    }
    let items = size
        .choices
        .iter()
        .map(|c| {
            let change = c.change.clone();
            let click: OnClick = Box::new(cx.listener(move |v: &mut ContainersView, _, _, cx| {
                v.change_setting(change.clone(), cx);
            }));
            // The one kept asks nothing when pressed again.
            let click = (!c.on).then_some(click);
            (div().child(s(&c.word)).into_any_element(), c.on, click)
        })
        .collect();
    named(
        t,
        size.label,
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(value)
            .child(div().flex().child(seg(t, id, 11., items))),
    )
}

/// The Limits card: memory and CPUs, and under them a size that waits for the VM to sleep.
fn limits(t: &Tokens, k: &Known, p: &EnginePage, cx: &mut Context<ContainersView>) -> gpui::Div {
    let mut c = card(t).child(heading(t, "Limits", None));
    let ids = ["ct-limit-memory", "ct-limit-cpus"];
    for (i, (id, row)) in ids.into_iter().zip(&k.sizes).enumerate() {
        c = c.child(
            size(t, id, row, cx).when(i > 0, |d| d.pt(px(8.)).border_t_1().border_color(t.line)),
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

pub(super) fn cards(t: &Tokens, p: &EnginePage, cx: &mut Context<ContainersView>) -> Drawn {
    match &p.settings {
        Cards::Unread => Drawn::Nothing,
        Cards::TooOld { what, fix } => Drawn::One(
            card(t)
                .child(heading(t, "Settings", None))
                .child(div().child(s(what)))
                .child(mono(fix.clone(), ty::SM, t.dim)),
        ),
        Cards::Known(k) => Drawn::Pair(limits(t, k, p, cx), network(t, k, cx)),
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
