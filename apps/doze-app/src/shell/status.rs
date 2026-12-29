//! The status line at the foot of every page (`doze_desk::containers::status`): the app's own memory and CPU, the
//! containers engine, how many containers run, and where docker points, calm or amber with one thing to do.
//!
//! It costs nothing a window at rest would notice. The app's figures are read (`doze_os::usage`, a syscall or two)
//! when the window opens and again a second later (a rate needs two readings), then at the line's refresh only
//! while the window is in use and [`OWN_EVERY`] has passed: a window glanced at keeps its last figures, so its own
//! CPU never draws a frame. Where docker points is read off the UI thread when the window opens and again when the
//! hub's watch says its files changed (`Parts::DOCKER`: docker's config, its contexts, the default socket), never on
//! a clock; it runs no program.

use std::time::{Duration, Instant};

use doze_containers_view::docker::Docker;
use doze_desk::containers::status::{self, Own, StatusLine};
use doze_desk::pulse::{Bar, Goes};
use doze_desk::{Batch, Parts};
use doze_os::usage::{Usage, cpu_percent, self_usage};
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px};

use super::{Root, attention};
use crate::aside::Aside as _;
use crate::kit::s;
use crate::library::ink;
use crate::theme::{tokens, ty};

/// The least time between two readings of the app's own figures.
const OWN_EVERY: Duration = Duration::from_secs(5);
/// The second reading after the first, so the line says the CPU soon after the window opens (one reading has no
/// rate).
const SECOND_LOOK: Duration = Duration::from_secs(1);

/// The line's state.
#[derive(Debug, Default)]
pub(crate) struct Status {
    /// The last reading of the app's figures, and when (the wall clock: CPU time is real time).
    last: Option<(Instant, Usage)>,
    pub(crate) own: Own,
    pub(super) docker: Option<Docker>,
    /// Docker was asked about since its files last changed (also while the read is in flight).
    pub(super) docker_asked: bool,
    /// The app looked, this run, for an engine `dzc` installed (`Root::adoption_tick`).
    pub(super) adopt_looked: bool,
    /// The first-run checklist, while it shows.
    pub(super) first: Option<super::first_run::First>,
    /// What the line says.
    pub(crate) line: StatusLine,
    /// The bar's parts, from the line, the stacks, the machine's checks and Needs you.
    pub(crate) bar: Bar,
}

impl Status {
    /// Reads the app's figures again if it is time.
    fn sample(&mut self, force: bool) {
        let now = Instant::now();
        if !force
            && self
                .last
                .is_some_and(|(at, _)| now.duration_since(at) < OWN_EVERY)
        {
            return;
        }
        let u = self_usage();
        self.own = Own {
            bytes: u.footprint,
            cpu: self
                .last
                .map(|(at, before)| cpu_percent(&before, &u, now.duration_since(at))),
        };
        self.last = Some((now, u));
    }
}

impl Root {
    /// Reads what the line says again: the engine as the hub has it, the app's figures while in use, docker now and
    /// then. Redraws only when the words changed.
    pub(super) fn status_tick(&mut self, cx: &mut Context<Self>) {
        let in_use = attention::mode(cx.background_executor().now()) == attention::Mode::Use;
        if self.status.first.is_none() {
            self.status.first = Some(super::first_run::First::look());
        }
        if self.status.last.is_none() {
            self.status.sample(true);
            self.second_look(cx);
        } else if in_use {
            self.status.sample(false);
        }
        if !self.status.docker_asked {
            self.status.docker_asked = true;
            self.read_docker(cx);
        }
        let line = status::line(
            self.status.own,
            &self.hub.engine(),
            self.status.docker.as_ref(),
            self.hub.now_ms(),
        );
        self.first_steps(cx);
        self.adoption_tick(cx);
        if line != self.status.line {
            self.status.line = line;
            cx.notify();
        }
        self.feed_home(cx);
    }

    /// Home's facts from the window: Needs you, the app's own figures, the status line's words.
    pub(super) fn feed_home(&mut self, cx: &mut Context<Self>) {
        let fed = crate::library::Fed {
            attention: self.attn.list.clone(),
            own: self.status.own,
            line: self.status.line.clone(),
        };
        self.library.update(cx, |l, cx| l.feed(fed, cx));
        let stacks = self.hub.stacks();
        let sharing = self.hub.sharing();
        let (shared_awake, _) = doze_desk::pulse::Once::new(sharing.as_ref(), &stacks, &[]).awake();
        let bar = doze_desk::pulse::bar(
            (&stacks, shared_awake),
            &self.status.line,
            (&self.library.read(cx).lib.machine, &self.attn.machine),
            &self.attn.list,
            self.hub.now(),
        );
        if bar != self.status.bar {
            self.status.bar = bar;
            cx.notify();
        }
    }

    /// A batch's word that the machine's files changed (the hub's watch): doctor's answer goes old, where docker
    /// points is read again (the line and the Engine page's card alike), and About reads the update check's answer;
    /// then the line.
    pub(super) fn machine_tick(&mut self, batch: &Batch, cx: &mut Context<Self>) {
        if batch.hub.contains(Parts::MACHINE) {
            self.pages.facts.update(cx, |f, cx| f.machine_changed(cx));
        }
        if batch.hub.contains(Parts::DOCKER) {
            self.status.docker_asked = false;
            self.containers.update(cx, |c, cx| c.docker_moved(cx));
        }
        if batch.hub.contains(Parts::NEWEST)
            && let Some(s) = &self.pages.settings
        {
            s.update(cx, |v, cx| {
                v.reread_update(cx);
            });
        }
        self.status_tick(cx);
    }

    /// The CPU's first rate, a moment after the first reading. Not under test: a test's clock is not the CPU's.
    fn second_look(&mut self, cx: &mut Context<Self>) {
        if cfg!(test) {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SECOND_LOOK).await;
            let _ = this.update(cx, |r, cx| {
                r.status.sample(true);
                r.status_tick(cx);
            });
        })
        .detach();
    }

    #[cfg(unix)]
    fn read_docker(&mut self, cx: &mut Context<Self>) {
        let hub = self.hub.clone();
        cx.spawn(async move |this, cx| {
            let d = cx
                .background_executor()
                .aside(move || hub.docker_pointing())
                .await;
            let _ = this.update(cx, |r, cx| {
                r.status.docker = d;
                r.status_tick(cx);
                // docker pointing at another engine is a Needs you item.
                r.rebuild_attention(cx);
            });
        })
        .detach();
    }

    #[cfg(not(unix))]
    fn read_docker(&mut self, _: &mut Context<Self>) {}

    /// The bar, drawn (direction A, option 1): each part a button that opens where it is fixed, its dot the colour of
    /// the Needs you item about it; Doze's own cost at the right.
    pub(super) fn status_el(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        // Below this the parts keep their dot and word, their values in the tooltip: cut values read as broken.
        const VALUES_FROM: f32 = 960.;
        let values = width >= VALUES_FROM;
        let t = tokens(cx);
        let b = &self.status.bar;
        let mut bar = div()
            .id("status-line")
            .flex()
            .flex_none()
            .items_stretch()
            .h(px(36.))
            .border_t_1()
            .border_color(t.line)
            .bg(t.side)
            .text_size(px(ty::BASE))
            .whitespace_nowrap()
            .overflow_hidden();
        for (i, seg) in b.segs.iter().enumerate() {
            let goes = seg.goes;
            bar = bar.child(
                div()
                    .id(("status-seg", i))
                    .flex()
                    .flex_shrink(1.)
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .px(px(16.))
                    .border_r_1()
                    .border_color(t.line)
                    .cursor_pointer()
                    .hover(|d| d.bg(t.panel))
                    .child(
                        div()
                            .flex_none()
                            .size(px(8.))
                            .rounded_full()
                            .bg(ink(&t, seg.tone)),
                    )
                    .child(div().flex_none().text_color(t.bright).child(seg.label))
                    .when(values, |d| {
                        d.child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .text_color(t.dim)
                                .child(s(&seg.value)),
                        )
                    })
                    .when(!values, |d| {
                        d.tooltip(crate::widgets::tip(seg.value.clone()))
                    })
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.go_seg(goes, window, cx)),
                    ),
            );
        }
        bar.child(div().flex_1())
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .px(px(16.))
                    .font_features(ty::tabular())
                    .text_color(t.dim)
                    .child(s(&b.own)),
            )
            .into_any_element()
    }

    /// A part of the bar pressed: where that part is fixed.
    fn go_seg(&mut self, goes: Goes, window: &mut gpui::Window, cx: &mut Context<Self>) {
        match goes {
            Goes::Home => self.go_door(doze_desk::containers::doors::Door::Stacks, window, cx),
            Goes::Containers => {
                self.go_door(doze_desk::containers::doors::Door::Containers, window, cx)
            }
            Goes::Machine => {
                self.open_settings(Some(crate::settings::Section::Machine), false, window, cx)
            }
            Goes::Engine => self.show_containers("engine", "", window, cx),
        }
    }
}
