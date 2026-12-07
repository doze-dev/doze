//! The first-run checklist on Home (`doze_desk::containers::first_run`): what the app checks to get containers
//! ready, each step with what it found. It sits over Home's page and blocks nothing: the app is open and usable
//! under it. A step that failed waits with "Try again"; one not built yet says so. "Put away" hides it for good.

use std::path::PathBuf;

use doze_desk::containers::first_run::{self, Offer, Seen, State, Step};
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px};

use super::{Root, Screen};
use crate::kit::s;
use crate::theme::{Tokens, tokens, ty};

/// The checklist while it shows.
#[derive(Debug, Default)]
pub(crate) struct First {
    /// The `doze` the app carries, as last looked for.
    cli: Option<PathBuf>,
    pub(crate) steps: Vec<Step>,
}

impl First {
    /// Looks for the app's own `doze` (a path check; it runs nothing).
    pub(crate) fn look() -> First {
        First {
            cli: crate::facts::find_doze(),
            steps: Vec::new(),
        }
    }
}

impl Root {
    /// The steps again, from what the line has read; says whether they changed.
    pub(super) fn first_steps(&mut self) -> bool {
        let engine = self.hub.engine();
        let docker = self.status.docker.clone();
        let Some(f) = self.status.first.as_mut() else {
            return false;
        };
        let steps = first_run::steps(Seen {
            cli: f.cli.as_deref(),
            engine: &engine,
            docker: docker.as_ref(),
        });
        let changed = steps != f.steps;
        f.steps = steps;
        changed
    }

    /// "Try again": looks for the app's `doze` and where docker points now; the engine is looked for by the hub,
    /// which keeps trying by itself.
    fn first_again(&mut self, cx: &mut Context<Self>) {
        self.status.first = Some(First::look());
        self.status.docker_at = None;
        self.status_tick(cx);
        cx.notify();
    }

    /// A shot of the checklist: shown as on a first run, whatever the prefs say.
    #[cfg(feature = "capture")]
    pub(crate) fn first_run_shot(&mut self, cx: &mut Context<Self>) {
        self.status.first = Some(First::look());
        self.status_tick(cx);
    }

    fn first_away(&mut self, cx: &mut Context<Self>) {
        crate::prefs::save_hint("first_run");
        self.status.first = None;
        cx.notify();
    }

    /// The card, on Home only.
    pub(super) fn first_run_el(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.status.first.as_ref()?;
        if self.screen != Screen::Library || f.steps.is_empty() {
            return None;
        }
        let t = tokens(cx);
        let done = first_run::finished(&f.steps);
        let head = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .text_size(px(ty::MD_UP))
                    .font_weight(ty::HEADING)
                    .text_color(t.bright)
                    .child("Getting Doze ready"),
            )
            .child(div().flex_1().text_color(t.dim).child(if done {
                "Everything Doze can do here is done."
            } else {
                "Doze is open meanwhile: nothing here blocks it."
            }))
            .child(
                link(&t, "first-away", "Put away")
                    .on_click(cx.listener(|this, _, _, cx| this.first_away(cx))),
            );
        let rows = f.steps.iter().enumerate().map(|(i, st)| row(&t, i, st, cx));
        Some(
            div()
                .mx(px(28.))
                .mt(px(18.))
                .p(px(16.))
                .rounded(px(10.))
                .border_1()
                .border_color(t.line2)
                .bg(t.panel)
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(head)
                .children(rows)
                .into_any_element(),
        )
    }
}

fn mark(t: &Tokens, state: State) -> AnyElement {
    let (glyph, c) = match state {
        State::Done => ("✓", t.good),
        State::Working => ("…", t.cool),
        State::Failed => ("!", t.warn),
        State::NotBuilt => ("–", t.dim),
    };
    div()
        .w(px(18.))
        .flex_none()
        .text_color(c)
        .font_weight(ty::SEMIBOLD)
        .child(glyph)
        .into_any_element()
}

fn link(t: &Tokens, id: &'static str, label: &str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(10.))
        .py(px(3.))
        .rounded(px(6.))
        .border_1()
        .border_color(t.line2)
        .text_size(px(ty::SM))
        .text_color(t.text)
        .cursor_pointer()
        .hover(|x| x.border_color(t.dim).text_color(t.bright))
        .child(s(label))
}

fn row(t: &Tokens, i: usize, st: &Step, cx: &mut Context<Root>) -> AnyElement {
    let dim = st.state == State::NotBuilt;
    let detail_c = match st.state {
        State::Failed => t.warn,
        _ => t.dim,
    };
    let mut r = div()
        .flex()
        .items_center()
        .gap(px(10.))
        .min_h(px(28.))
        .child(mark(t, st.state))
        .child(
            div()
                .w(px(260.))
                .flex_none()
                .text_color(if dim { t.dim } else { t.text })
                .child(st.title),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_color(detail_c)
                .child(s(&st.detail)),
        );
    if let Some(offer) = st.offer {
        r = r.child(div().id(("first-step", i)).child(
            link(t, "first-offer", offer.label()).on_click(cx.listener(
                move |this, _, window, cx| match offer {
                    Offer::TryAgain => this.first_again(cx),
                    Offer::ShowHow => this.show_containers("engine", "", window, cx),
                },
            )),
        ));
    }
    r.into_any_element()
}
