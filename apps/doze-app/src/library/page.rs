//! Home as drawn: its head, the two doors and their bar, then the open door. The Stacks door is the stacks' list
//! with its keys, the machine line and the keys bar; the Containers door is the Containers screen itself (the window's
//! one `ContainersView`, with its side list, engine corner, filter and keys), not a copy of it.
//!
//! The stacks' keys live on the Stacks door's own element, not on the page: with the Containers door open its keys
//! (`s` sleeps all, ⌫ removes) must not reach a stack.

use doze_desk::containers::doors::Door;
use gpui::{Context, IntoElement, Render, Window, div, prelude::*, px};

use super::{LibraryView, doors, first, parts, sections};
use crate::actions::{
    CloseOverlay, MoveDown, MoveUp, OpenStack, RemoveStack, SleepStack, ToggleStack,
};
use crate::kit::{chip_of, keys_bar};
use crate::theme::{Tokens, tokens};

impl LibraryView {
    /// The Stacks door's scroll: the first-run checklist, the getting-started steps, the stacks, what else runs.
    fn body(&mut self, t: &Tokens, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let t = *t;
        let mut body = div()
            .id("library-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .pb(px(16.));
        if !self.first.is_empty() {
            body = body.child(first::card(&t, &self.first, cx));
        }
        if !self.lib.steps.is_empty() {
            body = body.child(parts::steps(&t, &self.lib.steps, cx));
        }
        body = if self.lib.stacks.is_empty() {
            body.child(sections::day_one(&t, self.held, cx))
        } else {
            body.child(sections::stacks(&t, self, cx))
                .child(parts::model(&t))
        };
        if !self.lib.others.is_empty() {
            body = body.child(parts::others(&t, &self.lib.others));
        }
        body
    }

    /// The Stacks door: the list, its keys, the machine line and the keys bar.
    fn stacks_door(&mut self, t: &Tokens, cx: &mut Context<Self>) -> gpui::Div {
        let body = self.body(t, cx);
        let keys = [
            (
                format!("{}{}", chip_of("Stack above"), chip_of("Stack below")),
                "move",
            ),
            (chip_of("Up or down"), "up / down"),
            (chip_of("Sleep everything"), "sleep all"),
            (chip_of("Open the stack"), "open"),
            (chip_of("Containers door"), "containers"),
            (chip_of("Remove from doze…"), "remove"),
        ];
        div()
            .key_context("Library")
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            // Esc closes an open ⋯ menu and nothing else (Go: the menu owns the keyboard while open).
            .on_action(cx.listener(|this, _: &CloseOverlay, _, cx| {
                if this.menu.take().is_some() {
                    cx.notify();
                } else {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &MoveUp, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &MoveDown, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &OpenStack, _, cx| {
                if let Some(k) = this.selected.clone() {
                    this.open(&k, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleStack, _, cx| this.toggle_selected(cx)))
            .on_action(cx.listener(|this, _: &SleepStack, _, cx| this.sleep_selected(cx)))
            .on_action(cx.listener(|this, _: &RemoveStack, _, cx| this.remove_selected(cx)))
            .child(body)
            .child(parts::machine_line(
                t,
                (&self.lib.machine, self.lib.engine.as_ref()),
                (self.left, self.repairable, self.repairing),
                cx,
            ))
            .child(keys_bar(t, &keys, "Home is the first tab; it never closes"))
    }
}

impl Render for LibraryView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let open = match (self.door, self.containers.clone()) {
            (Door::Containers, Some(c)) => div()
                .flex()
                .flex_1()
                .min_h_0()
                .border_t_1()
                .border_color(t.line)
                .child(c),
            _ => self.stacks_door(&t, cx),
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(parts::head(&t, self, cx))
            .child(doors::doors(&t, self, cx))
            .child(open)
    }
}
