//! An action's form over the dimmed page (module protocol minor 2): its typed fields (text, secret, a whole number in
//! its range, a choice, on/off, key=value lines), the defaults filled in, help under the field it explains, and an
//! error under the field it is about, the app's own check first and then the module's. Every field is sent, blanks
//! included, with `form` set; the form stays up until the module says it is done, and says why when it is not. Esc
//! (the window's) or a press outside cancels; ⏎ in a box presses the action.

use doze_desk::page::console::Action;
use doze_desk::page::form::{Form, kind};
use doze_desk::{FormOutcome, Hub, StackKey};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    IntoElement, Render, Window, div, prelude::*, px,
};
use gpui_component::input::{InputEvent, InputState, TextareaState};
use std::collections::BTreeMap;

use crate::kit::{Btn, btn, s};
use crate::theme::{Tokens, alpha, tokens, ty};
use crate::widgets::UI_FAMILY;

/// What the form ends with.
#[derive(Debug, Clone)]
pub(crate) enum FormEvent {
    Cancel,
    /// The module ran it and said this.
    Done(String),
}

#[path = "form_fields.rs"]
mod fields;
use fields::placeholder;

/// A field's box.
enum Field {
    Line(Entity<InputState>),
    Lines(Entity<TextareaState>),
    /// A choice or on/off: pressed, not typed.
    Pressed,
}

/// Where a filled form goes, off the UI thread: every field's value in, and what it came to (or why nothing
/// answered) out.
pub(crate) type Sender =
    std::sync::Arc<dyn Fn(BTreeMap<String, String>) -> Result<FormOutcome, String> + Send + Sync>;

/// A form that is not a module's action (an engine setting's sheet): where it goes, what its button says, and
/// which of its fields show for what the others hold.
pub(crate) struct Sheet {
    pub(crate) form: Form,
    pub(crate) send: Sender,
    /// The button's word, in place of the action's name.
    pub(crate) go: Option<&'static str>,
    /// Whether the field with this id shows now; a field that does not is still sent, as it was.
    pub(crate) shows: Option<Shows>,
}

/// Whether a form's field (by id) shows for what its fields hold.
pub(crate) type Shows = fn(&Form, &str) -> bool;

/// The form.
pub(crate) struct FormView {
    send: Sender,
    go: Option<&'static str>,
    shows: Option<Shows>,
    pub(crate) form: Form,
    boxes: Vec<Field>,
    focus: FocusHandle,
    /// The fields' scroll: a form taller than the window scrolls between its title and its buttons.
    scroll: gpui::ScrollHandle,
}

impl EventEmitter<FormEvent> for FormView {}

impl Focusable for FormView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl FormView {
    pub(crate) fn new(
        (hub, key): (Hub, StackKey),
        instance: &str,
        action: &Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FormView {
        let (inst, action_id, resource) = (
            instance.to_owned(),
            action.id.clone(),
            action.resource.clone(),
        );
        let send: Sender = std::sync::Arc::new(move |values| {
            let a = (action_id.as_str(), resource.as_str());
            hub.admin_form(&key, &inst, a, values)
                .map_err(|e| doze_display::humanise(&e.to_string()).to_owned())
        });
        let sheet = Sheet {
            form: Form::new(instance, action),
            send,
            go: None,
            shows: None,
        };
        Self::sheet(sheet, window, cx)
    }

    /// A sheet: a form with its own sender, button and shown fields.
    pub(crate) fn sheet(sheet: Sheet, window: &mut Window, cx: &mut Context<Self>) -> FormView {
        let Sheet {
            form,
            send,
            go,
            shows,
        } = sheet;
        let boxes = Self::boxes(&form, window, cx);
        let focus = cx.focus_handle();
        // The keys start in the first box that shows.
        let shown = |i: usize| {
            let id = form.fields().get(i).map_or("", |f| f.id.as_str());
            shows.is_none_or(|f| f(&form, id))
        };
        match boxes.iter().enumerate().find_map(|(i, b)| match b {
            Field::Line(b) if shown(i) => Some(b.clone()),
            _ => None,
        }) {
            Some(i) => i.update(cx, |i, cx| i.focus(window, cx)),
            None => window.focus(&focus, cx),
        }
        FormView {
            send,
            go,
            shows,
            form,
            boxes,
            focus,
            scroll: gpui::ScrollHandle::new(),
        }
    }

    /// A box for each field, holding what the form holds and telling it what is typed.
    fn boxes(form: &Form, window: &mut Window, cx: &mut Context<Self>) -> Vec<Field> {
        let mut boxes = Vec::new();
        for (i, f) in form.fields().iter().enumerate() {
            let v = form.value(i).to_owned();
            let b = match f.kind.as_str() {
                kind::BOOL | kind::CHOICE => Field::Pressed,
                kind::PAIRS => {
                    let a = cx.new(|cx| {
                        TextareaState::new(window, cx)
                            .auto_grow(2, 6)
                            .placeholder("key=value, one a line")
                    });
                    a.update(cx, |a, cx| a.set_value(v, window, cx));
                    cx.subscribe(&a, move |this: &mut FormView, a, ev: &InputEvent, cx| {
                        if matches!(ev, InputEvent::Change) {
                            let text = a.read(cx).value().to_string();
                            this.form.set(i, &text);
                            cx.notify();
                        }
                    })
                    .detach();
                    Field::Lines(a)
                }
                k => {
                    let hint = placeholder(f);
                    let secret = k == kind::SECRET;
                    let b =
                        cx.new(|cx| InputState::new(window, cx).placeholder(hint).masked(secret));
                    b.update(cx, |b, cx| b.set_value(v, window, cx));
                    cx.subscribe_in(
                        &b,
                        window,
                        move |this: &mut FormView, b, ev: &InputEvent, _, cx| match ev {
                            InputEvent::Change => {
                                let text = b.read(cx).value().to_string();
                                this.form.set(i, &text);
                                cx.notify();
                            }
                            InputEvent::PressEnter { .. } => this.submit(cx),
                            _ => {}
                        },
                    )
                    .detach();
                    Field::Line(b)
                }
            };
            boxes.push(b);
        }
        boxes
    }

    /// The action pressed: checked here first, then sent with every field's value.
    pub(crate) fn submit(&mut self, cx: &mut Context<Self>) {
        if self.form.running {
            return;
        }
        let Some(values) = self.form.submit() else {
            cx.notify();
            return;
        };
        self.form.running = true;
        cx.notify();
        let send = self.send.clone();
        let label = self.form.action.label.clone();
        // The run is followed to its end even if the dialog goes meanwhile (Esc, a press outside): what the module
        // said is then a toast, never lost.
        let acts = crate::act::acts(cx);
        cx.spawn(async move |this, cx| {
            let got = cx
                .background_executor()
                .spawn(async move { send(values) })
                .await;
            let shown = this.upgrade().is_some();
            if !shown {
                let (said, bad) = match got {
                    Ok(FormOutcome::Done(s)) if s.is_empty() => (format!("{label} done"), false),
                    Ok(FormOutcome::Done(s)) => (s, false),
                    Ok(FormOutcome::Refused { message, .. }) => {
                        (format!("{label}: {message}"), true)
                    }
                    Err(e) => (format!("{label}: {e}"), true),
                };
                if let Some(acts) = acts {
                    acts.update(cx, |a, cx| a.say(said, bad, cx));
                }
                return;
            }
            let _ = this.update(cx, |v, cx| {
                match got {
                    Ok(FormOutcome::Done(said)) => {
                        let said = if said.is_empty() {
                            format!("{label} done")
                        } else {
                            said
                        };
                        v.form.running = false;
                        cx.emit(FormEvent::Done(said));
                    }
                    Ok(FormOutcome::Refused { message, field }) => v.form.refused(&message, &field),
                    Err(e) => v.form.refused(&e, ""),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Types `text` into field `id` (a shot).
    #[cfg(feature = "capture")]
    pub(crate) fn type_in(
        &mut self,
        id: &str,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(i) = self.form.fields().iter().position(|f| f.id == id) else {
            return;
        };
        match self.boxes.get(i) {
            Some(Field::Line(b)) => b.update(cx, |b, cx| b.set_value(text.to_owned(), window, cx)),
            Some(Field::Lines(b)) => b.update(cx, |b, cx| b.set_value(text.to_owned(), window, cx)),
            _ => {}
        }
        self.form.set(i, text);
        cx.notify();
    }
}

impl FormView {
    /// Whether field `i` shows for what the others hold.
    fn shown(&self, i: usize) -> bool {
        let id = self.form.fields().get(i).map_or("", |f| f.id.as_str());
        self.shows.is_none_or(|f| f(&self.form, id))
    }

    /// The action's name, and what it acts on.
    fn title(&self, t: &Tokens) -> gpui::Div {
        let a = &self.form.action;
        let on = if a.resource.is_empty() {
            self.form.instance.clone()
        } else {
            format!("{} · {}", a.resource, self.form.instance)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .text_size(px(ty::LG))
                    .font_weight(ty::HEADING)
                    .text_color(t.bright)
                    .child(s(&a.label)),
            )
            .child(div().text_size(px(ty::SM)).text_color(t.dim).child(s(&on)))
    }

    /// Cancel, and the action named (red when it deletes), "Running…" while the module works.
    fn buttons(&self, t: &Tokens, cx: &mut Context<Self>) -> gpui::Div {
        let a = &self.form.action;
        let running = self.form.running;
        let me = cx.entity().downgrade();
        let go: crate::kit::Click = Box::new(move |_, _, cx| {
            let _ = me.update(cx, |v, cx| v.submit(cx));
        });
        let me = cx.entity().downgrade();
        let cancel: crate::kit::Click = Box::new(move |_, _, cx| {
            let _ = me.update(cx, |_, cx| cx.emit(FormEvent::Cancel));
        });
        let label = if running {
            "Running…"
        } else {
            self.go.unwrap_or(a.label.as_str())
        };
        let key = if running { "" } else { "⏎" };
        let mut press = btn(t, "form-go", label, key, Btn::Primary, Some(go));
        if a.destructive {
            press = press.bg(t.bad).border_color(t.bad);
        }
        div()
            .flex()
            .justify_end()
            .items_center()
            .gap(px(8.))
            // While the module works the form cannot be sent again nor cancelled from here (its answer is coming).
            .child(
                btn(
                    t,
                    "form-cancel",
                    "Cancel",
                    "esc",
                    Btn::Plain,
                    (!running).then_some(cancel),
                )
                .when(running, |b| b.opacity(0.5).cursor_default()),
            )
            .child(press.when(running, |b| b.opacity(0.7)))
    }
}

impl FormView {
    /// The fields, scrolling inside the dialog when it has no room for them all: a fade at the edge with more past
    /// it (and a hairline under the title once scrolled) says there is more.
    fn body(&self, t: &Tokens, fields: Vec<AnyElement>, cx: &mut Context<Self>) -> gpui::Div {
        let (off, max) = (-self.scroll.offset().y, self.scroll.max_offset().y);
        let below = max - off > px(1.);
        let above = off > px(1.);
        let fade = |top: bool| {
            let (from, to) = (
                gpui::linear_color_stop(alpha(t.panel, 0.), 0.),
                gpui::linear_color_stop(t.panel, 1.),
            );
            div()
                .absolute()
                .left(px(0.))
                .right(px(0.))
                .h(px(28.))
                .when(top, |d| {
                    d.top(px(0.)).bg(gpui::linear_gradient(0., from, to))
                })
                .when(!top, |d| {
                    d.bottom(px(0.)).bg(gpui::linear_gradient(180., from, to))
                })
        };
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .when(above, |d| d.border_t_1().border_color(t.line))
            // More below: a hairline over the buttons too, under the fade.
            .when(below, |d| d.border_b_1().border_color(t.line))
            .child(
                div()
                    .id("form-fields")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .pb(px(4.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    // The fade follows the scroll: drawn again as the fields move.
                    .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                    .children(fields),
            )
            .when(above, |d| d.child(fade(true)))
            .when(below, |d| d.child(fade(false)))
    }
}

impl Render for FormView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let danger = self.form.action.destructive;
        let fields: Vec<AnyElement> = (0..self.form.fields().len())
            .filter(|i| self.shown(*i))
            .filter_map(|i| self.field(&t, i, window, cx))
            .collect();
        let general = self.form.general_error().map(str::to_owned);
        div()
            .id("form")
            .key_context("Form")
            .track_focus(&self.focus)
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(px(540.))
            // Never taller than the window leaves room for: the fields scroll, the title and buttons stay.
            .max_h((window.viewport_size().height - px(64.)).min(px(620.)))
            .flex()
            .flex_col()
            .gap(px(16.))
            .px(px(22.))
            .py(px(20.))
            .relative()
            .child(super::scrim::frame(
                &t,
                if danger { t.bad } else { t.line2 },
            ))
            .font_family(UI_FAMILY)
            .text_size(px(ty::BASE))
            .line_height(px(ty::LH_19))
            .child(self.title(&t))
            .child(self.body(&t, fields, cx))
            .children(general.map(|g| {
                div()
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .bg(crate::theme::alpha(t.bad, 0.08))
                    .text_size(px(ty::SM))
                    .text_color(t.bad)
                    .child(s(&g))
            }))
            .child(self.buttons(&t, cx))
    }
}
