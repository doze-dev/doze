//! What the person does to the terminal: a key (as a terminal sends it, `doze_term::keys`), ⌘C, ⌘V, ⌘K, Escape,
//! and the wheel.

use doze_term::keys::{Mods, bytes};
use gpui::{Context, KeyDownEvent, ScrollEvent};

use super::super::ContainersView;

impl ContainersView {
    /// A key typed with the terminal focused. Keys with ⌘ are left to the app.
    pub(crate) fn shell_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let m = Mods {
            shift: k.modifiers.shift,
            ctrl: k.modifiers.control,
            alt: k.modifiers.alt,
            cmd: k.modifiers.platform,
        };
        let Some(screen) = self.shell.screen.as_mut() else {
            return;
        };
        let Some(out) = bytes(&k.key, k.key_char.as_deref(), m, screen.modes()) else {
            return;
        };
        if self.shell.session.running() {
            // Typing brings the newest lines back and lets go of the selection, as a terminal does.
            screen.to_bottom();
            screen.unselect();
            self.shell_send(out);
            cx.stop_propagation();
            cx.notify();
        }
    }

    /// ⌘C: the selection to the clipboard.
    pub(crate) fn shell_copy(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self
            .shell
            .screen
            .as_ref()
            .and_then(doze_term::Screen::selected)
        {
            crate::outward::copy(cx, &text);
        }
    }

    /// ⌘V: the clipboard's text to the shell.
    pub(crate) fn shell_paste(&mut self, cx: &mut Context<Self>) {
        let text = cx
            .read_from_clipboard()
            .and_then(|c| c.text())
            .unwrap_or_default();
        if let Some(screen) = self.shell.screen.as_mut()
            && !text.is_empty()
            && self.shell.session.running()
        {
            screen.to_bottom();
            let out = screen.paste(&text);
            self.shell_send(out);
            cx.notify();
        }
    }

    /// ⌘K: the scrollback forgotten.
    pub(crate) fn shell_clear(&mut self, cx: &mut Context<Self>) {
        if let Some(screen) = self.shell.screen.as_mut() {
            screen.clear();
            cx.notify();
        }
    }

    /// Escape, which the app would take for Back.
    pub(crate) fn shell_escape(&mut self, cx: &mut Context<Self>) {
        if self.shell.session.running() {
            self.shell_send(vec![0x1b]);
            cx.notify();
        }
    }

    /// The wheel: the scrollback, or arrows for a full-screen program that asked.
    pub(crate) fn shell_wheel(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) {
        let line = self.shell.grid.get().cell.height;
        let dy = f32::from(ev.delta.pixel_delta(line).y) / f32::from(line).max(1.);
        let moved = self.shell.wheel_left + dy;
        let whole = moved.trunc();
        self.shell.wheel_left = moved - whole;
        // Whole lines, a wheel's worth at a time.
        let lines = whole.clamp(-1000., 1000.) as i32;
        if lines == 0 {
            return;
        }
        let Some(screen) = self.shell.screen.as_mut() else {
            return;
        };
        let out = screen.wheel(lines);
        self.shell_send(out);
        cx.stop_propagation();
        cx.notify();
    }
}
