//! The Shell tab drawn: its card (the heading, what the session says and its button, Copy the command), and the
//! terminal: the screen's frame painted cell by cell in the app's monospace face and the theme's colours, the
//! selection, the cursor. Measuring the tab tells the screen (and the shell) its size.

use doze_desk::containers::ContainerPage;
use doze_term::{Colour, Frame, Palette, Run, Shape};
use gpui::{
    AnyElement, App, Bounds, Context, FocusHandle, Font, FontStyle, Hsla, IntoElement, MouseButton,
    Pixels, SharedString, StrikethroughStyle, TextAlign, TextRun, UnderlineStyle, Window, canvas,
    div, fill, outline, point, prelude::*, px, size,
};

use super::super::ContainersView;
use super::Grid;
use crate::actions::{ShellClear, ShellCopy, ShellEscape, ShellPaste};
use crate::instance::ui::{button, card, copy_link, heading};
use crate::kit::{flip_copied, s, says_copied};
use crate::theme::{Tokens, ty};
use crate::widgets::MONO_FAMILY;

/// The terminal's type size and line height.
const FONT: f32 = ty::SM;
const LINE: f32 = ty::LH_17;

fn colour(c: Hsla) -> Colour {
    let r = c.to_rgb();
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    Colour(byte(r.r), byte(r.g), byte(r.b))
}

fn hsla(c: Colour) -> Hsla {
    gpui::rgb(c.hex()).into()
}

/// The theme's terminal colours: the status hues for red, green and yellow, the categorical ramp for the rest, the
/// card's ground, the text's colour, the accent for the cursor.
pub(crate) fn palette(t: &Tokens) -> Palette {
    let (black, white, bright_white) = if t.dark {
        (t.line2, t.text, t.bright)
    } else {
        (t.bright, t.dim, t.text)
    };
    let lit = |c: Colour| {
        if t.dark {
            c.toward(Colour(255, 255, 255), 0.2)
        } else {
            c.toward(Colour(0, 0, 0), 0.15)
        }
    };
    let normal = [
        black,
        t.bad,
        t.good,
        t.warn,
        t.cool,
        t.cat(2),
        t.cat(0),
        white,
    ]
    .map(colour);
    let mut bright = normal.map(lit);
    if let Some(b) = bright.first_mut() {
        *b = colour(t.dim);
    }
    if let Some(b) = bright.last_mut() {
        *b = colour(bright_white);
    }
    let mut ansi = [Colour::default(); 16];
    for (slot, c) in ansi.iter_mut().zip(normal.iter().chain(bright.iter())) {
        *slot = *c;
    }
    Palette {
        ansi,
        fg: colour(t.text),
        bg: colour(t.panel),
        cursor: colour(t.accent),
    }
}

fn font(bold: bool, italic: bool) -> Font {
    let mut f = gpui::font(MONO_FAMILY);
    f.features = gpui::FontFeatures::disable_ligatures();
    if bold {
        f.weight = ty::BOLD;
    }
    if italic {
        f.style = FontStyle::Italic;
    }
    f
}

/// One run's text, its ground and its decorations.
fn paint_run(
    r: &Run,
    at: gpui::Point<Pixels>,
    cell: gpui::Size<Pixels>,
    sel: Hsla,
    window: &mut Window,
    cx: &mut App,
) {
    let ground = if r.selected {
        Some(sel)
    } else {
        r.bg.map(hsla)
    };
    if let Some(g) = ground {
        let w = cell.width * f32::from(r.width);
        window.paint_quad(fill(Bounds::new(at, size(w, cell.height)), g));
    }
    if r.text.trim().is_empty() {
        return;
    }
    let fg = hsla(r.fg);
    let run = TextRun {
        len: r.text.len(),
        font: font(r.bold, r.italic),
        color: fg,
        background_color: None,
        underline: r.underline.then_some(UnderlineStyle {
            thickness: px(1.),
            color: Some(fg),
            wavy: false,
        }),
        strikethrough: r.strike.then_some(StrikethroughStyle {
            thickness: px(1.),
            color: Some(fg),
        }),
    };
    let line =
        window
            .text_system()
            .shape_line(SharedString::from(r.text.clone()), px(FONT), &[run], None);
    let _ = line.paint(at, cell.height, TextAlign::Left, None, window, cx);
}

/// The cursor: a block, a beam or an underline in the accent; an outline while the terminal is not focused.
fn paint_cursor(
    f: &Frame,
    origin: gpui::Point<Pixels>,
    cell: gpui::Size<Pixels>,
    colour: Hsla,
    focused: bool,
    window: &mut Window,
) {
    let Some(c) = f.cursor else {
        return;
    };
    let at = point(
        origin.x + cell.width * f32::from(c.col),
        origin.y + cell.height * f32::from(c.row),
    );
    let w = cell.width * if c.wide { 2. } else { 1. };
    let b = match c.shape {
        _ if !focused => {
            return window.paint_quad(outline(
                Bounds::new(at, size(w, cell.height)),
                colour,
                gpui::BorderStyle::Solid,
            ));
        }
        Shape::Block => Bounds::new(at, size(w, cell.height)),
        Shape::Beam => Bounds::new(at, size(px(2.), cell.height)),
        Shape::Underline => Bounds::new(point(at.x, at.y + cell.height - px(2.)), size(w, px(2.))),
    };
    window.paint_quad(fill(
        b,
        colour.opacity(if c.shape == Shape::Block { 0.55 } else { 1. }),
    ));
}

/// Paints `f` at `bounds`.
fn paint(f: &Frame, g: Grid, t: &Tokens, focused: bool, window: &mut Window, cx: &mut App) {
    let origin = g.bounds.origin;
    paint_cursor(f, origin, g.cell, t.accent, focused, window);
    for (i, row) in f.rows.iter().enumerate() {
        let y = origin.y + g.cell.height * i as f32;
        for r in row {
            let at = point(origin.x + g.cell.width * f32::from(r.col), y);
            paint_run(r, at, g.cell, t.sel, window, cx);
        }
    }
}

/// Measures the terminal when it is laid out: the grid's place and cell for the mouse, and its size for the screen
/// and the shell when it moved (after the frame: the view is not changed while it is drawn).
fn measurer(
    grid: std::rc::Rc<std::cell::Cell<Grid>>,
    weak: gpui::WeakEntity<ContainersView>,
    now: Option<doze_term::Size>,
) -> impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static {
    move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
        let id = window.text_system().resolve_font(&font(false, false));
        let w = window
            .text_system()
            .advance(id, px(FONT), 'm')
            .map_or(px(7.), |a| a.width);
        let cell = size(w, px(LINE));
        grid.set(Grid { bounds, cell });
        let cols = (f32::from(bounds.size.width) / f32::from(w).max(1.))
            .floor()
            .clamp(2., 1000.) as u16;
        let rows = (f32::from(bounds.size.height) / LINE)
            .floor()
            .clamp(1., 1000.) as u16;
        if now.is_some_and(|n| (n.cols, n.rows) != (cols, rows)) {
            let px_cell = (f32::from(w).round() as u16, LINE as u16);
            cx.defer(move |cx| {
                let _ = weak.update(cx, |v, cx| v.shell_measured(cols, rows, px_cell, cx));
            });
        }
    }
}

/// The terminal: measured, painted, and wired to the keys and the mouse.
fn terminal(
    t: &Tokens,
    v: &ContainersView,
    focus: &FocusHandle,
    cx: &mut Context<ContainersView>,
) -> AnyElement {
    let frame = v
        .shell
        .screen
        .as_ref()
        .map(doze_term::Screen::frame)
        .unwrap_or_default();
    let (grid, t2) = (v.shell.grid.clone(), *t);
    let now = v.shell.screen.as_ref().map(doze_term::Screen::size);
    let (focus2, grid2) = (focus.clone(), grid.clone());
    let measure = measurer(grid, cx.entity().downgrade(), now);
    let draw = move |_: Bounds<Pixels>, (): (), window: &mut Window, cx: &mut App| {
        let focused = focus2.is_focused(window);
        paint(&frame, grid2.get(), &t2, focused, window, cx);
    };
    div()
        .id("ct-shell-term")
        .key_context("Terminal")
        .track_focus(focus)
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .cursor(gpui::CursorStyle::IBeam)
        .on_key_down(cx.listener(|v, ev, _, cx| v.shell_key(ev, cx)))
        .on_action(cx.listener(|v, _: &ShellCopy, _, cx| v.shell_copy(cx)))
        .on_action(cx.listener(|v, _: &ShellPaste, _, cx| v.shell_paste(cx)))
        .on_action(cx.listener(|v, _: &ShellClear, _, cx| v.shell_clear(cx)))
        .on_action(cx.listener(|v, _: &ShellEscape, _, cx| v.shell_escape(cx)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|v, ev: &gpui::MouseDownEvent, window, cx| {
                if let Some(f) = &v.shell.focus {
                    window.focus(f, cx);
                }
                v.shell_press_at(ev.position, ev.click_count, cx);
            }),
        )
        .on_mouse_move(cx.listener(|v, ev: &gpui::MouseMoveEvent, _, cx| {
            if ev.pressed_button == Some(MouseButton::Left) {
                v.shell_drag(ev.position, false, cx);
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|v, ev: &gpui::MouseUpEvent, _, cx| v.shell_drag(ev.position, true, cx)),
        )
        .on_scroll(cx.listener(|v, ev, _, cx| v.shell_wheel(ev, cx)))
        .child(canvas(measure, draw).size_full())
        .into_any_element()
}

/// The head: Shell, what runs, and Copy the command (for a terminal of the person's own).
fn head(
    t: &Tokens,
    v: &ContainersView,
    p: &ContainerPage,
    cx: &mut Context<ContainersView>,
) -> gpui::Div {
    let sub = match &v.shell.program {
        Some(program) => format!("{program} in {} · ⌘K clears", p.page.name),
        None => format!("a terminal into {}", p.page.name),
    };
    let mut h = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(heading(t, "Shell", Some(&sub)).flex_1());
    if let Some(cmd) = p.page.shell.first() {
        let copied = says_copied("ct-shell-copy", cx);
        let line = cmd.line.clone();
        h = h.child(
            copy_link(
                t,
                "ct-shell-copy",
                if copied { "Copied" } else { "Copy the command" },
            )
            .on_click(cx.listener(move |_, _, _, cx| {
                crate::outward::copy(cx, &line);
                flip_copied("ct-shell-copy", cx);
            })),
        );
    }
    h
}

/// The tab.
pub(crate) fn tab(
    t: &Tokens,
    v: &ContainersView,
    p: &ContainerPage,
    cx: &mut Context<ContainersView>,
) -> gpui::Div {
    let shown = v.shell.session.shown(v.shell_room());
    let mut c = card(t)
        .flex_1()
        .min_h_0()
        .child(head(t, v, p, cx).flex_none());
    if shown.line.is_some() || shown.button.is_some() {
        let mut row = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .text_size(px(ty::SM_UP));
        if let Some(line) = &shown.line {
            row = row.child(div().text_color(t.dim).child(s(line)));
        }
        if let Some((press, label)) = shown.button {
            row = row.child(
                button(t, "ct-shell-start", label, "", true)
                    .on_click(cx.listener(move |v, _, _, cx| v.shell_press(press, cx))),
            );
        }
        c = c.child(row);
    }
    match (&v.shell.focus, shown.screen) {
        (Some(focus), true) => c.child(terminal(t, v, focus, cx)),
        _ => c,
    }
}
