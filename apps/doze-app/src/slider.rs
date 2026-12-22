//! A slider: a rail with a mark at each stop and a knob that is pressed or dragged from one stop to the next. It
//! keeps nothing itself: whoever draws it says where the knob stands and whether it is held, and is told where the
//! pointer took it and where it was let go.

use gpui::{
    App, Bounds, DispatchPhase, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, Window, canvas, div, prelude::*, px, relative,
};

use crate::theme::Tokens;

/// The knob's width, and the room kept either side of the rail for half of it.
const KNOB: f32 = 14.;
/// The slider's height: the pointer takes hold anywhere in it.
const HEIGHT: f32 = 20.;
/// More stops than this are not marked one by one: the marks would touch.
const MARKED: u32 = 48;

/// What the pointer did to a slider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Slid {
    /// Pressed on, or dragged to, this stop: the knob is held there.
    To(u32),
    /// Let go at this stop.
    Let(u32),
}

/// One slider, as drawn now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Slider {
    /// What a test finds its rail by.
    pub(crate) id: &'static str,
    /// Its stops are `0..=steps`.
    pub(crate) steps: u32,
    /// The stop the knob stands at.
    pub(crate) at: u32,
    /// The pointer holds the knob: moves are followed, wherever in the window they are.
    pub(crate) held: bool,
}

impl Slider {
    /// How far along the rail a stop is, from 0 to 1.
    fn along(self, stop: u32) -> f32 {
        // Stops are a few dozen at most: the conversion is exact.
        #[allow(clippy::cast_precision_loss)]
        let (stop, steps) = (stop.min(self.steps) as f32, self.steps.max(1) as f32);
        stop / steps
    }

    /// The stop nearest a pointer at `x` over a rail at `rail`.
    fn stop_at(self, x: Pixels, rail: Bounds<Pixels>) -> u32 {
        let width = f32::from(rail.size.width).max(1.);
        let along = (f32::from(x - rail.origin.x) / width).clamp(0., 1.);
        #[allow(clippy::cast_precision_loss)]
        let stop = (along * self.steps as f32).round();
        // Between 0 and `steps` after the clamp above.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let stop = stop as u32;
        stop.min(self.steps)
    }

    /// The pointer is where a press takes hold: over the rail, or over the half knob past either end.
    fn reaches(rail: Bounds<Pixels>, at: Point<Pixels>) -> bool {
        let half = px(KNOB / 2.);
        at.y >= rail.origin.y
            && at.y <= rail.origin.y + rail.size.height
            && at.x >= rail.origin.x - half
            && at.x <= rail.origin.x + rail.size.width + half
    }

    /// Listens for the pointer while the slider is on screen: a press over it takes hold; while held, a move
    /// drags, and the button coming up (seen as it happens, or by a later move with no button down) lets go.
    fn hear(
        self,
        rail: Bounds<Pixels>,
        window: &mut Window,
        told: impl Fn(Slid, &mut App) + Clone + 'static,
    ) {
        let on = told.clone();
        window.on_mouse_event(move |ev: &MouseDownEvent, phase, _, cx| {
            let pressed = phase == DispatchPhase::Bubble && ev.button == MouseButton::Left;
            if pressed && Self::reaches(rail, ev.position) {
                on(Slid::To(self.stop_at(ev.position.x, rail)), cx);
                cx.stop_propagation();
            }
        });
        if !self.held {
            return;
        }
        let on = told.clone();
        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
            if phase != DispatchPhase::Capture {
                return;
            }
            let stop = self.stop_at(ev.position.x, rail);
            if ev.pressed_button == Some(MouseButton::Left) {
                on(Slid::To(stop), cx);
            } else {
                on(Slid::Let(stop), cx);
            }
        });
        window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture && ev.button == MouseButton::Left {
                told(Slid::Let(self.stop_at(ev.position.x, rail)), cx);
            }
        });
    }
}

/// The slider drawn, as wide as its place allows. `told` hears what the pointer did.
pub(crate) fn slider(
    t: &Tokens,
    s: Slider,
    told: impl Fn(Slid, &mut App) + Clone + 'static,
) -> gpui::Div {
    let at = s.along(s.at);
    let mid = (HEIGHT - 2.) / 2.;
    let marks = (s.steps <= MARKED).then_some(0..=s.steps);
    let rail = div()
        .relative()
        .size_full()
        .debug_selector(move || s.id.to_owned())
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(mid))
                .h(px(2.))
                .rounded(px(1.))
                .bg(t.track),
        )
        .children(marks.into_iter().flatten().map(|stop| {
            div()
                .absolute()
                .left(relative(s.along(stop)))
                .top(px(mid + 5.))
                .w(px(1.))
                .h(px(3.))
                .bg(t.line2)
        }))
        .child(
            div()
                .absolute()
                .left_0()
                .top(px(mid))
                .h(px(2.))
                .w(relative(at))
                .rounded(px(1.))
                .bg(t.accent),
        )
        .child(
            div()
                .absolute()
                .left(relative(at))
                .top(px((HEIGHT - KNOB) / 2.))
                .ml(px(-KNOB / 2.))
                .size(px(KNOB))
                .rounded_full()
                .border_1()
                .border_color(if s.held { t.accent } else { t.line2 })
                .bg(t.bright),
        )
        .child(
            canvas(
                |_, _, _| {},
                move |rail, (), window, _| s.hear(rail, window, told),
            )
            .absolute()
            .size_full(),
        );
    div()
        .h(px(HEIGHT))
        .px(px(KNOB / 2.))
        .cursor_pointer()
        .child(rail)
}
