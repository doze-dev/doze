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
use doze_desk::containers::status::{self, Fix, Own, StatusLine};
use doze_desk::{Batch, Parts};
use doze_os::usage::{Usage, cpu_percent, self_usage};
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px};

use super::{Root, attention};
use crate::kit::{dot_tone, s};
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
    own: Own,
    pub(super) docker: Option<Docker>,
    /// Docker was asked about since its files last changed (also while the read is in flight).
    pub(super) docker_asked: bool,
    /// The app looked, this run, for an engine `dzc` installed (`Root::adoption_tick`).
    pub(super) adopt_looked: bool,
    /// The first-run checklist, while it shows.
    pub(super) first: Option<super::first_run::First>,
    /// What the line says.
    pub(crate) line: StatusLine,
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
        if self.status.last.is_none() && crate::prefs::first_run_due() {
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
                .spawn(async move { hub.docker_pointing() })
                .await;
            let _ = this.update(cx, |r, cx| {
                r.status.docker = d;
                r.status_tick(cx);
            });
        })
        .detach();
    }

    #[cfg(not(unix))]
    fn read_docker(&mut self, _: &mut Context<Self>) {}

    /// The line, drawn.
    pub(super) fn status_el(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let l = &self.status.line;
        let sep = || div().text_color(t.line2).child("·");
        let mut left = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .child(div().font_features(ty::tabular()).child(s(&l.own)));
        if let Some((dot, words)) = &l.engine {
            left = left.child(sep()).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().size(px(6.)).rounded_full().bg(dot_tone(&t, dot)))
                    .child(s(words)),
            );
        }
        if !l.running.is_empty() {
            left = left.child(sep()).child(s(&l.running));
        }
        div()
            .id("status-line")
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .h(px(26.))
            .px(px(16.))
            .border_t_1()
            .border_color(t.line)
            .bg(t.side)
            .text_size(px(ty::XS))
            .text_color(t.dim)
            .whitespace_nowrap()
            .overflow_hidden()
            .child(left)
            .child(div().flex_1())
            .children(l.docker.as_ref().map(|d| self.docker_el(d, cx)))
            .into_any_element()
    }

    fn docker_el(&self, d: &status::DockerSaid, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        if d.calm {
            return div().child(s(&d.text)).into_any_element();
        }
        let mut out = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_color(t.warn)
            .child(div().size(px(6.)).rounded_full().bg(t.warn))
            .child(s(&d.text));
        if let Some(fix) = d.fix {
            out = out.child(
                div()
                    .id("status-fix")
                    .px(px(8.))
                    .py(px(1.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(t.line2)
                    .text_color(t.text)
                    .cursor_pointer()
                    .hover(|x| x.border_color(t.dim).text_color(t.bright))
                    .child(fix.label())
                    .on_click(cx.listener(move |this, _, window, cx| match fix {
                        Fix::PointHere => this.show_containers("engine", "", window, cx),
                    })),
            );
        }
        out.into_any_element()
    }
}
