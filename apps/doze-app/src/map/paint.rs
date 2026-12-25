//! The Map's scene, painted directly on one canvas: the band, the regions and bundles far out, the calls in view, the
//! cards as blocks when zoomed out, the focus card's own lines and the selection's dashed use lines.
//!
//! What a call looks like by level (the fix for the whole-map hairball: thousands of calls drawn at full strength):
//!
//! | zoom | small map (Go's layout) | large map |
//! |---|---|---|
//! | under [`LABEL_ZOOM`] | — (a small map is never this far out) | regions tinted, calls between them bundled and weighted; single calls not drawn |
//! | to [`DETAIL_ZOOM`] | polylines | polylines, faint |
//! | above | every call at full strength (Go's look) | every call, half strength |
//!
//! A call is drawn in the cards' frame colours ([`Ink`]), a touch thinner than the Go map's, with a small head; the
//! focus card's (selected, else hovered or framed) are drawn again on top, stronger, at every level, while a selection
//! steps the rest back (the owner, 2026-12-14: the arrows, in the accent, were bolder than the cards). A call into a
//! card that is asleep is dashed, as the card's frame is, and turns solid as the card lifts awake.
//!
//! A map by named region (past sixty cards) draws its frames under everything; at rest its calls are on demand: those
//! inside a region faint, those between regions as the regions' bundles below [`DETAIL_ZOOM`] (none up close), and
//! every line at its old strength when `L` asks.

use std::rc::Rc;
use std::sync::Arc;

use doze_map::{CardId, Layout, Mode, Overview, Rect, Role, Seg, Visible};
use gpui::{
    AnyElement, BorderStyle, Bounds, Hsla, PathBuilder, Pixels, Point, Window, canvas, point,
    prelude::*, px, quad, size,
};

use super::cache::{CALL_WIDTH, Cache, build, level, place};
use super::fade::blend;
use super::{DETAIL_ZOOM, LABEL_ZOOM, MapView};
use crate::theme::{Tokens, alpha, mix};

mod far;

/// What one frame of the scene paints with.
#[derive(Clone)]
struct Scene {
    t: Tokens,
    l: Arc<Layout>,
    o: Rc<Overview>,
    cache: Rc<Cache>,
    states: Rc<Vec<u8>>,
    vis: Visible,
    view: Rect,
    z: f32,
    pan: (f32, f32),
    lit: Option<CardId>,
    focus: Option<CardId>,
    on: Option<Rc<Vec<bool>>>,
    /// Lines on demand: calls faint at rest, the regions' bundles instead of the calls between them.
    quiet: bool,
    /// The focus card's named region.
    home: Option<usize>,
    /// The pointer's card, the fades in flight and how far each is (`super::fade`).
    hover: Option<CardId>,
    fades: super::fade::Fades,
    pl: f32,
    ph: f32,
    /// A small map's framed card, its fades and how far they are.
    framed: Option<CardId>,
    framing: super::fade::Fades,
    pf: f32,
    /// Each card's wakefulness, 0 asleep to 1 up: the calls into it are dashed to solid.
    wake: Rc<Vec<f32>>,
}

/// Each card's wakefulness: 0 asleep, 1 up, and in between as a card in view lifts (its 120 ms lift; at once with
/// motion reduced).
fn wake_of(m: &MapView, vis: &Visible) -> Rc<Vec<f32>> {
    let mut w: Vec<f32> = m
        .layout
        .cards
        .iter()
        .map(|c| {
            if super::cards::up(m.rows.get(&c.name)) {
                1.0
            } else {
                0.0
            }
        })
        .collect();
    if m.moves && m.cam.zoom >= DETAIL_ZOOM {
        for id in &vis.cards {
            if let (Some(c), Some(x)) = (m.layout.card(*id), w.get_mut(id.ix())) {
                *x = super::cards::lift_of(&c.name, m.rows.get(&c.name)).0;
            }
        }
    }
    Rc::new(w)
}

/// The calls' colours, from the cards' frames: at rest the frame a card takes under the pointer (`line2`); lit, a
/// call of the card selected or under the pointer, `dim`; stepped back under a selection, the resting frame
/// (`line`). The resting frame itself was the first proposal for the rest; on the page's ground it all but vanished
/// (the shots in proof/views-polish-2026-12-14, `spec-line-*`), so each step is one up.
pub(super) struct Ink {
    pub(super) rest: Hsla,
    pub(super) lit: Hsla,
    pub(super) back: Hsla,
}

pub(super) fn ink(t: &Tokens) -> Ink {
    Ink {
        rest: t.line2,
        lit: t.dim,
        back: t.line,
    }
}

/// Which cards a selection keeps lit: the card, its calls, callers and uses.
pub(crate) fn lit_set(l: &Layout, lit: Option<CardId>) -> Option<Vec<bool>> {
    let id = lit?;
    let c = l.card(id)?;
    let mut on = vec![false; l.cards.len()];
    for x in std::iter::once(&id)
        .chain(&c.calls)
        .chain(&c.callers)
        .chain(&c.uses)
    {
        if let Some(b) = on.get_mut(x.ix()) {
            *b = true;
        }
    }
    Some(on)
}

impl MapView {
    /// What the selection keeps lit, the rest faded; in a neighbourhood, nothing fades while its centre is selected
    /// (every card there is the centre's).
    pub(crate) fn lit_on(&self) -> Option<Vec<bool>> {
        let centre = match &self.lens {
            Some(super::Lens::Hood { centre, .. }) => self.layout.card_named(centre),
            _ => None,
        };
        if centre.is_some() && centre == self.lit {
            return None;
        }
        lit_set(&self.layout, self.lit)
    }
}

/// Whether the map is big enough that far out it is drawn as regions and bundles.
pub(crate) fn bundled(m: &MapView) -> bool {
    m.layout.mode == Mode::Layered && m.cam.zoom < LABEL_ZOOM
}

/// The scene element: fills its parent, and records the viewport (window position and size) in `viewport`.
pub(crate) fn scene(
    t: &Tokens,
    m: &MapView,
    vis: &Visible,
    viewport: Rc<std::cell::Cell<(f32, f32, f32, f32)>>,
) -> AnyElement {
    let me = m.me;
    let s = Scene {
        t: *t,
        l: m.layout.clone(),
        o: m.overview.clone(),
        cache: m.cache.clone(),
        states: m.states.clone(),
        vis: vis.clone(),
        view: m.cam.view(),
        z: m.cam.zoom,
        pan: m.cam.pan,
        lit: m.lit,
        focus: m.focus_card(),
        on: m.lit_on().map(Rc::new),
        quiet: m.quiet(),
        home: m.home_region(),
        hover: m.hover,
        fades: m.fades.clone(),
        pl: m.fades.lit(std::time::Instant::now()),
        ph: m.fades.hover(std::time::Instant::now()),
        framed: m.framed,
        framing: m.framing.clone(),
        pf: m.framing.hover(std::time::Instant::now()),
        wake: wake_of(m, vis),
    };
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            if s.paint(bounds, window, &viewport) {
                // The first frame, a resize, or a stale cache: the Map is drawn again with what it learnt. (Asked for
                // while drawing, a refresh or a notify is dropped, which left the Map blank after a switch to it: so
                // after this frame.)
                cx.defer(move |cx| cx.notify(me));
            }
        },
    )
    .absolute()
    .top(px(0.))
    .left(px(0.))
    .size_full()
    .into_any_element()
}

impl Scene {
    fn paint(
        &self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        viewport: &std::cell::Cell<(f32, f32, f32, f32)>,
    ) -> bool {
        let vp = (
            f32::from(bounds.origin.x),
            f32::from(bounds.origin.y),
            f32::from(bounds.size.width),
            f32::from(bounds.size.height),
        );
        let resized = viewport.get() != vp;
        if resized {
            viewport.set(vp);
        }
        self.cache.begin();
        let o = point(
            bounds.origin.x - px(self.pan.0 * self.z),
            bounds.origin.y - px(self.pan.1 * self.z),
        );
        self.band(bounds, o, window);
        let far = self.l.mode == Mode::Layered && self.z < LABEL_ZOOM;
        let named = !self.l.regions.is_empty();
        // A map by region at a glance: one link per pair of regions, under the frames (opaque), so the cards stay
        // clean; up close, where cards read, a card's own calls show on hover instead.
        if named && self.quiet && self.z < DETAIL_ZOOM {
            self.links(o, window);
        }
        self.frames(o, window);
        // The region in hand: its links again, over the frames, so each can be followed end to end (transient).
        if named && self.quiet && self.z < DETAIL_ZOOM && self.home.is_some() {
            self.links_of_home(o, window);
        }
        if far && !named {
            self.regions(o, window);
            self.bundles(o, window);
        }
        if !far {
            self.lines(o, window);
        }
        if self.z < LABEL_ZOOM {
            self.far_blocks(o, window);
        } else if self.z < DETAIL_ZOOM {
            self.blocks(o, window);
        }
        self.focus_lines(o, window);
        if let Some(c) = self.lit {
            self.uses(c, o, window);
        }
        // A cache the frame found stale is drawn again next frame, as a resize is.
        resized || self.cache.stale.get()
    }

    fn at(&self, o: Point<Pixels>, x: f64, y: f64) -> Point<Pixels> {
        point(o.x + px(x as f32 * self.z), o.y + px(y as f32 * self.z))
    }

    fn rect(&self, o: Point<Pixels>, r: Rect) -> Bounds<Pixels> {
        Bounds {
            origin: self.at(o, r.x, r.y),
            size: size(px(r.w as f32 * self.z), px(r.h as f32 * self.z)),
        }
    }

    /// The shared band: a quieter floor under what the stack shares.
    fn band(&self, bounds: Bounds<Pixels>, o: Point<Pixels>, window: &mut Window) {
        let Some(band) = self.l.band else { return };
        let top = self.at(o, 0.0, band).y.max(bounds.origin.y);
        let h = (bounds.origin.y + bounds.size.height - top).max(px(0.));
        let b = Bounds {
            origin: point(bounds.origin.x, top),
            size: size(bounds.size.width, h),
        };
        window.paint_quad(gpui::fill(b, alpha(self.t.panel, 0.45)));
        // Its top rule is dashed, 1 px (Go `.band { border-top: 1px dashed var(--line2) }`), dashes as WebKit draws them.
        let dash = px((3.0 * self.z).max(1.));
        let y = top + px(0.5);
        let mut rule = PathBuilder::stroke(px(1.)).dash_array(&[dash, dash]);
        rule.move_to(point(b.origin.x, y));
        rule.line_to(point(b.origin.x + b.size.width, y));
        if let Ok(path) = rule.build() {
            window.paint_path(path, self.t.line2);
        }
        self.beside(o, window);
    }

    /// Between the stack's own and what other stacks share, where they stand side by side in the band: a line.
    fn beside(&self, o: Point<Pixels>, window: &mut Window) {
        let mut caps = self
            .l
            .captions
            .iter()
            .filter(|c| c.kind == doze_map::CaptionKind::Band);
        let (Some(_), Some(theirs)) = (caps.next(), caps.next()) else {
            return;
        };
        let cards = || {
            let shared = self.l.cards.iter();
            shared.filter(|c| c.role == doze_map::Role::Shared)
        };
        let Some(last) = cards()
            .filter(|c| c.rect.right() < theirs.at.x)
            .map(|c| c.rect.right())
            .reduce(f64::max)
        else {
            return;
        };
        let bottom = cards().map(|c| c.rect.bottom()).fold(theirs.at.y, f64::max);
        let (from, to) = (
            self.at(o, (last + theirs.at.x) / 2.0, theirs.at.y),
            self.at(o, 0.0, bottom),
        );
        let line = Bounds {
            origin: from,
            size: size(px(1.), (to.y - from.y).max(px(0.))),
        };
        window.paint_quad(gpui::fill(line, self.t.line2));
    }

    /// Single calls: batched polylines up to [`DETAIL_ZOOM`], curves with heads above it. Past
    /// sixty cards they are faint at rest (lines on demand) and the calls between regions are left
    /// to the bundles, unless every line is asked for.
    fn lines(&self, o: Point<Pixels>, window: &mut Window) {
        let lv = level(self.z);
        let large = self.l.mode == Mode::Layered;
        let strength = match (large, self.quiet) {
            // A neighbourhood: the centre's own calls are drawn strong on top; the rest between shown cards faint.
            (false, _) if self.l.mode == Mode::Focus => 0.5,
            (false, _) => 1.0,
            // Inside a region, quieter than the links between regions.
            (true, true) => 0.22,
            (true, false) if self.z < DETAIL_ZOOM => 0.3,
            (true, false) => 0.55,
        };
        if !self.quiet {
            self.across(o, window, lv, strength);
        }
        let rest = self.rest(strength);
        // A dimmed call, while a card is selected: under the rest, quieter still past sixty cards.
        let faded = if large {
            alpha(ink(&self.t).back, 0.6)
        } else {
            ink(&self.t).back
        };
        let from = self.fades.lit_from;
        if lv < DETAIL_ZOOM {
            let of = |lit: Option<CardId>| if lit.is_some() { faded } else { rest };
            let c = blend(of(from), of(self.lit), self.pl);
            self.cache.chunks(&self.l, self.view, lv, &mut |p, at| {
                window.paint_path(place(p, self.z / at, o), c)
            });
            return;
        }
        for &e in &self.vis.edges {
            let Some(edge) = self.l.edges.get(e).filter(|e| !e.across) else {
                continue;
            };
            let of = |lit: Option<CardId>| match lit {
                None => rest,
                Some(c) if edge.from == c || edge.to == c => ink(&self.t).lit,
                Some(_) => faded,
            };
            // The Go map's `.edge { transition: stroke .2s }`: a line changes colour, it does not pop.
            let color = blend(of(from), of(self.lit), self.pl);
            self.edge(o, window, (e, lv, self.lit.is_some()), color, edge.to);
        }
    }

    /// A call at rest ([`Ink::rest`]), quieter where `strength` says (past sixty cards, around a neighbourhood's centre).
    fn rest(&self, strength: f32) -> Hsla {
        alpha(ink(&self.t).rest, (strength * 1.8).min(1.0))
    }

    /// One call up close in `color`: solid into a card that is up, dashed into one asleep, the one fading into the
    /// other as the card lifts awake or settles asleep.
    fn edge(
        &self,
        o: Point<Pixels>,
        window: &mut Window,
        (e, lv, dimmed): (usize, f32, bool),
        color: Hsla,
        to: CardId,
    ) {
        let k = self.wake.get(to.ix()).copied().unwrap_or(1.0);
        for (dashed, share) in [(false, k), (true, 1.0 - k)] {
            if share <= 0.01 {
                continue;
            }
            let c = alpha(color, color.a * share.min(1.0));
            self.cache
                .line(&self.l, e, (lv, dimmed, dashed), &mut |p, at| {
                    window.paint_path(place(p, self.z / at, o), c)
                });
        }
    }

    /// Every line asked for: the calls between regions too, one by one.
    fn across(&self, o: Point<Pixels>, window: &mut Window, lv: f32, strength: f32) {
        let rest = self.rest(strength);
        let of = |lit: Option<CardId>| {
            if lit.is_some() {
                alpha(ink(&self.t).back, 0.6)
            } else {
                rest
            }
        };
        let color = blend(of(self.fades.lit_from), of(self.lit), self.pl);
        for &e in &self.vis.edges {
            if let Some(x) = self.l.edges.get(e).filter(|x| x.across) {
                self.edge(o, window, (e, lv, self.lit.is_some()), color, x.to);
            }
        }
    }

    /// The focus card's own calls, on top of everything, lit ([`Ink::lit`]): curves with heads at any zoom, built fresh at the
    /// exact zoom (a card has a handful), [`CALL_WIDTH`] wide (scaling with the map as Go's SVG stroke does) and
    /// with a head that still shows far out; dashed into a card that is asleep.
    ///
    /// They fade: a selection's in over the dim's 200 ms (and the last selection's out), the pointer's card's (or a
    /// small map's framed card's) in over the hover's 120 ms as the last card's fade out.
    fn focus_lines(&self, o: Point<Pixels>, window: &mut Window) {
        let lit = ink(&self.t).lit;
        let draw = |c: CardId, a: f32, window: &mut Window| {
            if a < 0.01 {
                return;
            }
            let z = self.z;
            let head = 1.0_f64.max(0.7 / f64::from(z));
            for edge in self.l.edges.iter().filter(|e| e.from == c || e.to == c) {
                let k = self.wake.get(edge.to.ix()).copied().unwrap_or(1.0);
                for (dashed, share) in [(false, k), (true, 1.0 - k)] {
                    if share * a < 0.01 {
                        continue;
                    }
                    for p in build(&edge.path, z, CALL_WIDTH, (head, dashed)) {
                        window.paint_path(place(&p, 1.0, o), alpha(lit, a * share));
                    }
                }
            }
        };
        if let Some(c) = self.lit {
            draw(c, self.pl, window);
        }
        if let Some(c) = self.fades.lit_from.filter(|f| Some(*f) != self.lit) {
            draw(c, 1.0 - self.pl, window);
        }
        if self.lit.is_none() {
            if let Some(h) = self.hover {
                draw(h, self.ph, window);
            }
            if let Some(h) = self.fades.hover_from.filter(|f| Some(*f) != self.hover) {
                draw(h, 1.0 - self.ph, window);
            }
            if let Some(f) = self.framed {
                draw(f, self.pf, window);
            }
            if let Some(f) = self.framing.hover_from.filter(|f| Some(*f) != self.framed) {
                draw(f, 1.0 - self.pf, window);
            }
        }
    }

    fn state_color(&self, i: usize) -> Hsla {
        let pal = [
            self.t.good,
            self.t.warn,
            self.t.dim,
            self.t.cool,
            self.t.bad,
        ];
        let s = usize::from(self.states.get(i).copied().unwrap_or(2));
        pal.get(s).copied().unwrap_or(self.t.dim)
    }

    /// Between far and close: each card in view a block with a state strip.
    fn blocks(&self, o: Point<Pixels>, window: &mut Window) {
        for &c in &self.vis.cards {
            let Some(card) = self.l.card(c) else { continue };
            let b = self.rect(o, card.rect);
            let a = self
                .fades
                .opacity(self.on.as_deref().map(Vec::as_slice), c.ix(), self.pl);
            let bg = if card.role == Role::Shared {
                mix(self.t.accent, self.t.panel, 8.)
            } else {
                self.t.panel
            };
            let hot = if self.lit == Some(c) {
                1.0
            } else {
                self.fades.heat(c, self.hover, self.ph)
            };
            // In trouble, a red frame, as every screen draws it (the strip says which state).
            let rest = if self.states.get(c.ix()) == Some(&4) {
                self.t.bad
            } else {
                self.t.line2
            };
            let border = mix(self.t.accent, rest, hot * 100.0);
            let radius = px((11.0 * self.z).max(1.0));
            let bw = if b.size.height > px(6.) {
                px(1.)
            } else {
                px(0.)
            };
            window.paint_quad(quad(
                b,
                radius,
                alpha(bg, a),
                bw,
                alpha(border, a),
                BorderStyle::Solid,
            ));
            let strip = Bounds {
                origin: b.origin,
                size: size((b.size.width * 0.05).max(px(2.)), b.size.height),
            };
            window.paint_quad(quad(
                strip,
                radius,
                alpha(self.state_color(c.ix()), a),
                px(0.),
                self.t.dim,
                BorderStyle::Solid,
            ));
            if card.members > 1 && b.size.height > px(8.) {
                // A collapsed group: a second edge behind, like a stack of cards.
                let back = Bounds {
                    origin: point(b.origin.x + px(3.), b.origin.y + b.size.height),
                    size: size(b.size.width - px(6.), px(2.)),
                };
                window.paint_quad(gpui::fill(back, alpha(self.t.line2, a)));
            }
        }
    }

    /// The selection's dashed lines to what it uses, each ending in a dot.
    fn uses(&self, card: CardId, o: Point<Pixels>, window: &mut Window) {
        let z = self.z;
        let w = (2.0 * z).max(1.0);
        for (_, _, p) in self.l.use_lines(card) {
            let mut b = PathBuilder::stroke(px(w))
                .dash_array(&[px((5.0 * z).max(2.)), px((4.0 * z).max(2.))]);
            for s in &p.segs {
                match *s {
                    Seg::Move(q) => b.move_to(self.at(o, q.x, q.y)),
                    Seg::Line(q) => b.line_to(self.at(o, q.x, q.y)),
                    Seg::Cubic(a, c, q) => b.cubic_bezier_to(
                        self.at(o, q.x, q.y),
                        self.at(o, a.x, a.y),
                        self.at(o, c.x, c.y),
                    ),
                    Seg::Quad(c, q) => b.curve_to(self.at(o, q.x, q.y), self.at(o, c.x, c.y)),
                    _ => {}
                }
            }
            if let Ok(path) = b.build() {
                window.paint_path(path, self.t.accent);
            }
            if let Some((end, _)) = p.tip() {
                far::dot(
                    window,
                    self.at(o, end.x, end.y),
                    (3.5 * z).max(2.0),
                    self.t.accent,
                );
            }
        }
    }
}
