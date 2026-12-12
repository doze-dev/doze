//! How it runs, on a container's Overview (`doze_desk::containers::about`): the image, its health, its command,
//! restart rule, networks and mounts, each a row only when there is something; then its environment, a secret's
//! value hidden behind Show secrets.

use doze_desk::containers::ContainerPage;
use doze_desk::containers::about;
use gpui::{Context, div, prelude::*, px};

use super::{ContainersView, parts};
use crate::instance::ui::copy_link;
use crate::kit::{mono, s};
use crate::theme::{Tokens, ty};

/// The card.
pub(super) fn card(
    t: &Tokens,
    v: &ContainersView,
    p: &ContainerPage,
    cx: &mut Context<ContainersView>,
) -> gpui::Div {
    let rows = about::rows(&p.vitals, &p.details, !v.charts.is_empty());
    let shown = v.revealed.as_deref() == Some(p.page.name.as_str());
    let (env, secret) = about::env(&p.details, shown);
    let mut c = parts::facts(t, "How it runs", &rows, cx);
    if env.is_empty() {
        return c;
    }
    let name = p.page.name.clone();
    let toggle = secret.then(|| {
        copy_link(
            t,
            "ct-secrets",
            if shown {
                "Hide secrets"
            } else {
                "Show secrets"
            },
        )
        .on_click(cx.listener(move |v, _, _, cx| {
            v.revealed = if v.revealed.as_deref() == Some(name.as_str()) {
                None
            } else {
                Some(name.clone())
            };
            cx.notify();
        }))
    });
    c = c.child(
        div()
            .flex()
            .items_start()
            .gap(px(12.))
            .pt(px(2.))
            .child(
                div()
                    .w(px(96.))
                    .flex_none()
                    .text_color(t.dim)
                    .child("Environment"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(3.))
                    .children(env.into_iter().map(|l| {
                        mono(s(&l), ty::SM, t.bright)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                    })),
            )
            .children(toggle),
    );
    c
}
