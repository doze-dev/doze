//! The page's own motion, timed as the Go page's CSS has it (`shell.css`): `settle` on a banner or a card as it mounts
//! (240 ms, from 6 px above, `cubic-bezier(.2,.7,.3,1)`), and colour transitions on hover and selection (`120ms
//! ease-out` on background, border and colour). Reduced motion turns off the keyframe animations, as Go's
//! `prefers-reduced-motion` rule does, and leaves the transitions.
//!
//! A transition here is remembered per element id: the colour it was going to and when that changed. While one
//! runs, the element asks for the next frame; when none does, nothing is scheduled.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::{Animation, AnimationExt as _, AnyElement, Hsla, IntoElement, Styled, px};

/// Go's `settle`, `rise` and `grow` curve: `cubic-bezier(.2, .7, .3, 1)`.
pub(crate) fn curve(x: f32) -> f32 {
    crate::map::fade::bezier(0.2, 0.7, 0.3, 1.0, x)
}

/// CSS's `ease-out`: `cubic-bezier(0, 0, .58, 1)`.
pub(crate) fn ease_out(x: f32) -> f32 {
    crate::map::fade::bezier(0.0, 0.0, 0.58, 1.0, x)
}

/// Go's colour transitions (`.btn`, `.tile`, `.lrow`, `.si`, `.bell`, `.stab`): 120 ms ease-out.
pub(crate) const COLOUR: Duration = Duration::from_millis(120);

/// How many frames a second a "still working" animation draws (a spinner, and any other that goes on for as long as
/// something takes). Each frame draws the whole window, so at the display's own rate one small ring drew it up to 120
/// times a second. Entrances and transitions are over in 120 to 280 ms and keep the display's rate.
pub(crate) const WORKING_FPS: f32 = 12.;

thread_local! {
    /// Per thread, as [`STILL`] is: the window renders on the main thread, and each test thread keeps its own. One for
    /// the whole process let a test's window in use turn a glanced window's motion back on in the middle of its frame,
    /// and its stale banner came in with an entrance: two frames where one was due (2026-12-12).
    static REDUCED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Per thread: the window renders on the main thread, and each test thread keeps its own.
    static STILL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Says, once a frame, whether the system asks to reduce motion (or the window is only glanced at).
pub(crate) fn set_reduced(reduced: bool) {
    REDUCED.with(|r| r.set(reduced));
}

/// Whether keyframe animations are off.
pub(crate) fn reduced() -> bool {
    REDUCED.with(std::cell::Cell::get)
}

/// Says, once a frame, whether the window is only glanced at (`shell::attention`): then a colour or a knob that moves
/// goes straight to where it is going, so a change on a window left alone is one frame, not a transition's dozen
/// (each frame brings the GPU driver's ~150 MB back).
pub(crate) fn set_still(still: bool) {
    STILL.with(|s| s.set(still));
}

/// Whether transitions are off (the window is only glanced at). A chart then neither draws its data in nor answers the
/// pointer: gpui-component's plot re-derives its hover every frame and, when a relayout moves it under a resting
/// pointer, asks for frame after frame (32 frames in 1.6 s on a service page at each 30 s step, measured over a
/// real daemon).
pub(crate) fn still() -> bool {
    STILL.with(std::cell::Cell::get)
}

/// Go's `settle`: fades `el` in from `6 px` above over `ms`, the first frame it shows (again each time it mounts).
pub(crate) fn settle<E>(id: &'static str, el: E, ms: u64) -> AnyElement
where
    E: IntoElement + Styled + 'static,
{
    if reduced() {
        return el.into_any_element();
    }
    el.relative()
        .with_animation(
            id,
            Animation::new(Duration::from_millis(ms)).with_easing(curve),
            |d, p| d.opacity(p).top(px(-6.0 * (1.0 - p))),
        )
        .into_any_element()
}

/// Go's keyframe entrances, as `shell.css` times them (all on [`curve`]): `settle` 240 ms (banners, the away strip,
/// the source card) and 160 ms (the bell's panel, popovers); `rise` 220 ms (toasts); `grow` 180 ms (palette, dialogs,
/// help).
pub(crate) fn go_anim(ms: u64) -> Animation {
    Animation::new(Duration::from_millis(ms)).with_easing(curve)
}

/// Writes an entrance's progress to a scripted run's log (`anim NAME p=…`): the evidence that it moves as timed.
#[cfg_attr(not(feature = "fixtures"), allow(unused_variables))]
pub(crate) fn traced(name: &str, p: f32) -> f32 {
    #[cfg(feature = "fixtures")]
    crate::driver::note("anim", &format!("{name} p={p:.3}"));
    p
}

/// Go's `fade` on a scrim: 160 ms, `ease-out`.
pub(crate) fn scrim_anim() -> Animation {
    Animation::new(Duration::from_millis(160)).with_easing(ease_out)
}

/// A colour on its way somewhere: from, to, since.
#[derive(Clone, Copy)]
struct Blend {
    from: Hsla,
    to: Hsla,
    at: Instant,
}

thread_local! {
    static BLENDS: RefCell<HashMap<String, Blend>> = RefCell::new(HashMap::new());
    /// The frame being drawn, and the frame each id was last drawn in.
    static SEEN: RefCell<(u64, HashMap<String, u64>)> = RefCell::new((0, HashMap::new()));
}

fn seen(id: &str) {
    SEEN.with(|s| {
        let mut s = s.borrow_mut();
        let f = s.0;
        s.1.insert(id.to_owned(), f);
    });
}

/// A new frame: what was not drawn in the last one is forgotten, so an element that went away while under the pointer
/// comes back unhovered, and one that changed while its page was hidden comes back where it is rather than easing
/// from where it was.
pub(crate) fn frame() {
    let gone: Vec<String> = SEEN.with(|s| {
        let mut s = s.borrow_mut();
        let last = s.0;
        s.0 += 1;
        let gone =
            s.1.iter()
                .filter(|(_, f)| **f < last)
                .map(|(k, _)| k.clone())
                .collect();
        s.1.retain(|_, f| *f >= last);
        gone
    });
    if gone.is_empty() {
        return;
    }
    BLENDS.with(|b| b.borrow_mut().retain(|k, _| !gone.contains(k)));
    SLIDES.with(|b| b.borrow_mut().retain(|k, _| !gone.contains(k)));
    HOVERED.with(|b| b.borrow_mut().retain(|k| !gone.contains(k)));
}

/// The colour the element `id` shows now on its way to `to` (a 120 ms ease-out from where it was when `to` last
/// changed), and whether it is still moving (the caller asks for another frame while it is).
pub(crate) fn colour(id: &str, to: Hsla) -> (Hsla, bool) {
    seen(id);
    BLENDS.with(|b| {
        let mut b = b.borrow_mut();
        let now = Instant::now();
        let e = b.entry(id.to_owned()).or_insert(Blend {
            from: to,
            to,
            at: now.checked_sub(COLOUR).unwrap_or(now),
        });
        if still() {
            *e = Blend {
                from: to,
                to,
                at: now.checked_sub(COLOUR).unwrap_or(now),
            };
        } else if e.to != to {
            let (shown, _) = at(e, now);
            *e = Blend {
                from: shown,
                to,
                at: now,
            };
        }
        let (c, moving) = at(e, now);
        #[cfg(feature = "fixtures")]
        if moving {
            let r = c.to_rgb();
            crate::driver::note(
                "blend",
                &format!(
                    "{id} rgba({:.0},{:.0},{:.0},{:.2})",
                    r.r * 255.,
                    r.g * 255.,
                    r.b * 255.,
                    r.a
                ),
            );
        }
        (c, moving)
    })
}

fn at(b: &Blend, now: Instant) -> (Hsla, bool) {
    let x = now.duration_since(b.at).as_secs_f32() / COLOUR.as_secs_f32();
    if x >= 1.0 {
        return (b.to, false);
    }
    (mix(b.from, b.to, ease_out(x)), true)
}

/// `a` to `b` by `p`, in premultiplied RGB as a browser interpolates a colour transition (so a fade from
/// transparent is a fade of the colour, never through black).
fn mix(a: Hsla, b: Hsla, p: f32) -> Hsla {
    let (a, b) = (a.to_rgb(), b.to_rgb());
    let l = |x: f32, y: f32| x + (y - x) * p;
    let alpha = l(a.a, b.a);
    if alpha <= f32::EPSILON {
        return gpui::transparent_black();
    }
    gpui::Rgba {
        r: l(a.r * a.a, b.r * b.a) / alpha,
        g: l(a.g * a.a, b.g * b.a) / alpha,
        b: l(a.b * a.a, b.b * b.a) / alpha,
        a: alpha,
    }
    .into()
}

/// Go's switch knob: `transition: left .12s ease-out`.
pub(crate) const KNOB: Duration = Duration::from_millis(120);

thread_local! {
    static SLIDES: RefCell<HashMap<String, (f32, f32, Instant)>> = RefCell::new(HashMap::new());
}

/// Where the knob `id` is now on its way to `to` (120 ms ease-out from where it was when `to` changed; the first
/// time an id is seen it is already there), and whether it is still moving.
pub(crate) fn slide(id: &str, to: f32) -> (f32, bool) {
    scalar(id, to, "knob", "left")
}

/// How lifted the card `id` is now, 0 flat to 1 lifted, on its way to `to`: a tile falling asleep lets its shadow go
/// over the same 120 ms ease-out as a hover (and takes it back as it wakes), rather than at once.
pub(crate) fn lift(id: &str, to: f32) -> (f32, bool) {
    scalar(&format!("{id}/lift"), to, "lift", "k")
}

/// A number easing to `to` over 120 ms, noted in a scripted run's log as `NOTE id WORD=…`.
#[cfg_attr(not(feature = "fixtures"), allow(unused_variables))]
fn scalar(id: &str, to: f32, note: &str, word: &str) -> (f32, bool) {
    seen(id);
    SLIDES.with(|s| {
        let mut s = s.borrow_mut();
        let now = Instant::now();
        let e = s
            .entry(id.to_owned())
            .or_insert((to, to, now.checked_sub(KNOB).unwrap_or(now)));
        let at = |e: &(f32, f32, Instant)| {
            let x = now.duration_since(e.2).as_secs_f32() / KNOB.as_secs_f32();
            if x >= 1.0 {
                (e.1, false)
            } else {
                (e.0 + (e.1 - e.0) * ease_out(x), true)
            }
        };
        if still() {
            *e = (to, to, now.checked_sub(KNOB).unwrap_or(now));
        } else if (e.1 - to).abs() > f32::EPSILON {
            let (shown, _) = at(e);
            *e = (shown, to, now);
        }
        let (x, moving) = at(e);
        #[cfg(feature = "fixtures")]
        if moving || (x - to).abs() < f32::EPSILON && now.duration_since(e.2) < KNOB * 2 {
            crate::driver::note(note, &format!("{id} {word}={x:.2}"));
        }
        (x, moving)
    })
}

thread_local! {
    /// The elements under the pointer, by id, as their `on_hover` last said.
    static HOVERED: RefCell<std::collections::HashSet<String>> = RefCell::new(std::collections::HashSet::new());
}

/// Whether the element `id` is under the pointer.
pub(crate) fn hovered(id: &str) -> bool {
    HOVERED.with(|h| h.borrow().contains(id))
}

/// Keeps track of whether the element `id` is under the pointer, for [`colour`] to ease towards its hover colours.
pub(crate) fn track<E: gpui::StatefulInteractiveElement>(el: E, id: &str) -> E {
    seen(id);
    let id = id.to_owned();
    el.on_hover(move |over, window, _| {
        let changed = HOVERED.with(|h| {
            let mut h = h.borrow_mut();
            if *over {
                h.insert(id.clone())
            } else {
                h.remove(&id)
            }
        });
        if changed {
            window.refresh();
        }
    })
}

/// A canvas that asks for the next frame while `moving`: put beside an element whose colour is blending.
pub(crate) fn tick(moving: bool) -> impl IntoElement {
    gpui::canvas(
        move |_, window, _| {
            if moving {
                window.request_animation_frame();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_0()
}

#[cfg(test)]
mod tests {
    use super::{colour, curve, lift};

    #[test]
    fn a_card_lets_its_lift_go_over_120_ms() {
        assert_eq!(lift("card", 1.0), (1.0, false));
        let (k, moving) = lift("card", 0.0);
        assert!(moving && k > 0.0 && k <= 1.0);
        std::thread::sleep(super::COLOUR);
        assert_eq!(lift("card", 0.0), (0.0, false));
    }

    #[test]
    fn a_colour_eases_to_where_it_is_going_and_then_stops() {
        let (red, blue) = (gpui::red(), gpui::blue());
        assert_eq!(colour("t", red), (red, false));
        let (now, moving) = colour("t", blue);
        assert!(moving);
        assert_ne!(now, blue);
        std::thread::sleep(super::COLOUR);
        assert_eq!(colour("t", blue), (blue, false));
        assert!((curve(1.0) - 1.0).abs() < 1e-3 && curve(0.0).abs() < 1e-3);
    }
}
