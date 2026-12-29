//! A group's head on the Containers list: its chevron folds it (the head stays under the pointer), its title and
//! line, and for a Compose project its count (`2 of 3 awake`), Start all, Stop all and a ⋯ with Restart all and
//! Remove project. While a project's button is under way its buttons give way to what it is doing (`Stopping…`).
//! What each asks, in what order, is doze-desk's (`containers::project`); a doze stack's group has none of it.

use doze_containers_view::container::GroupKind;
use doze_desk::containers::last_word::NOT_ANSWERED;
use doze_desk::containers::project::{
    self as words, Project, ProjectAct, REMOVE_PROJECT, RESTART_ALL, START_ALL, STOP_ALL,
};
use doze_desk::containers::{Ask, ListGroup};
use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};

use super::ContainersView;
use super::fetch::named;
use super::row_menu::Pop;
use crate::aside::Aside as _;
use crate::kit::{Btn, btn, btn_led, s};
use crate::library::menu::{Entry, entry, more, pop};
use crate::theme::{Tokens, ty};
use crate::widgets::tip;

impl ContainersView {
    /// Start all, Stop all or Restart all on the Compose project `name`: each member pressed, then the engine asked
    /// one member at a time, stops first. A member's clock starts at its turn (a restart's at its start, so that the
    /// others' stops are not counted against it). A member already under way on its own is left to that press;
    /// pressed again while under way, it asks nothing. A refusal ends the run: what comes after is not asked.
    pub(crate) fn project_act(&mut self, name: &str, act: ProjectAct, cx: &mut Context<Self>) {
        let key = words::key(&GroupKind::Compose(name.to_owned()));
        let run = words::run(&self.state, name, act);
        let pressed = self.acts.press_group(&key, run.busy, &run.pressed);
        if pressed.is_empty() {
            return;
        }
        let ours = |n: &String| pressed.contains(n);
        let asks: Vec<(Ask, String, String)> = run
            .stop
            .into_iter()
            .filter(ours)
            .map(|n| (Ask::Stop, n))
            .chain(run.start.into_iter().filter(ours).map(|n| (Ask::Start, n)))
            .map(|(ask, n)| (ask, self.id_of(ask, &n), n))
            .collect();
        self.refresh(cx);
        cx.spawn(async move |this, cx| {
            for (i, (ask, id, name)) in asks.iter().enumerate() {
                let clock = ask == &Ask::Start || act != ProjectAct::RestartAll;
                let Ok(hub) = this.update(cx, |v, cx| {
                    if clock {
                        v.acts.sent(name, v.hub.now_ms());
                        v.watch_late(cx);
                    }
                    v.hub.clone()
                }) else {
                    return;
                };
                let (ask, who) = (*ask, id.clone());
                let asked = cx
                    .background_executor()
                    .aside(move || hub.engine_ask(ask, &who, false))
                    .await;
                if let Err(why) = asked {
                    let rest: Vec<String> =
                        asks.iter().skip(i + 1).map(|(_, _, n)| n.clone()).collect();
                    let why = named(&why, id, name);
                    let _ = this.update(cx, |v, cx| v.halt(act, name, why, &rest, cx));
                    return;
                }
            }
        })
        .detach();
    }

    /// The engine refused `member`'s ask in a project's run: it is said, and the members after it are released
    /// unasked.
    fn halt(
        &mut self,
        act: ProjectAct,
        member: &str,
        why: String,
        rest: &[String],
        cx: &mut Context<Self>,
    ) {
        for n in rest {
            self.acts.refused(n);
        }
        if !rest.is_empty() {
            self.fail(act.halted(member), cx);
        }
        self.refused(member, why, cx);
    }

    /// Remove project: every member behind the Undo bar, as one.
    pub(crate) fn remove_project(&mut self, p: &Project, cx: &mut Context<Self>) {
        self.menu = None;
        self.remove_later_of(p.members.clone(), Some(p.name.clone()), cx);
    }

    /// Folds the group `key` to its head, or opens it. Folding keeps the list at least as tall as it was, so a
    /// fold near the end does not scroll the head from under the pointer; the floor goes once nothing is folded.
    pub(crate) fn flip_fold(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.folded.remove(key) {
            if self.folded.is_empty() {
                self.fold_floor = None;
            }
        } else {
            let (b, max) = (self.scroll.bounds(), self.scroll.max_offset());
            let tall = f32::from(b.size.height) + f32::from(max.y) - 2. * super::BODY_PAD_Y;
            self.fold_floor = Some(self.fold_floor.map_or(tall, |f| f.max(tall)));
            self.folded.insert(key.to_owned());
        }
        cx.notify();
    }
}

/// A group's head: what folds it, what it is, and a project's buttons.
pub(super) fn head(
    t: &Tokens,
    v: &ContainersView,
    g: &ListGroup,
    cx: &mut Context<ContainersView>,
) -> gpui::Stateful<gpui::Div> {
    let open = !v.folded.contains(&g.key);
    let key = g.key.clone();
    let mut line = g.sub.clone();
    if let Some(p) = &g.project {
        line = if line.is_empty() {
            p.awake.clone()
        } else {
            format!("{line} · {}", p.awake)
        };
    }
    div()
        .id(SharedString::from(format!("ct-group-{}", g.key)))
        .relative()
        .flex()
        .items_center()
        .gap(px(10.))
        .px(px(16.))
        .py(px(8.))
        .min_h(px(46.))
        .cursor_pointer()
        .on_click(cx.listener(move |v, _, _, cx| v.flip_fold(&key, cx)))
        .child(crate::widgets::chevron(
            t,
            &format!("ct-fold-{}", g.key),
            open,
        ))
        .child(
            div()
                .flex_none()
                .text_size(px(ty::MD_UP))
                .font_weight(ty::HEADING)
                .text_color(t.bright)
                .child(s(&g.title)),
        )
        .when(g.key == doze_desk::shared::GROUP, |d| {
            d.child(crate::shared_mark::rings(t, 13.))
        })
        .child(
            div()
                .min_w_0()
                .flex_1()
                .text_size(px(ty::SM))
                .text_color(t.dim)
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(s(&line)),
        )
        .children(g.project.as_ref().map(|p| buttons(t, v, g, p, cx)))
}

/// Start all, Stop all and the ⋯; or, while one is under way, what it is doing.
fn buttons(
    t: &Tokens,
    v: &ContainersView,
    g: &ListGroup,
    p: &Project,
    cx: &mut Context<ContainersView>,
) -> AnyElement {
    let row = div().flex().flex_none().items_center().gap(px(8.));
    if let Some(doing) = p.doing() {
        let spin = crate::widgets::spinner(format!("ct-group-spin-{}", g.key), 12., t.cool);
        return row
            .child(
                btn_led(
                    t,
                    "ct-group-doing",
                    (Some(spin), doing),
                    "",
                    Btn::Quiet,
                    None,
                )
                .cursor_default()
                .on_click(|_, _, cx| cx.stop_propagation()),
            )
            .into_any_element();
    }
    let silent = p.silent;
    let act = |label: &'static str, id: &'static str, act: ProjectAct, on: bool| {
        let (e, name) = (cx.entity(), p.name.clone());
        let click: crate::kit::Click = Box::new(move |_, _, cx| {
            cx.stop_propagation();
            if on {
                e.update(cx, |v, cx| v.project_act(&name, act, cx));
            }
        });
        let click = Some(click);
        btn(
            t,
            id,
            label,
            "",
            if on { Btn::Plain } else { Btn::Quiet },
            click,
        )
        .when(!on, |b| b.cursor_default())
        .when(silent, |b| b.tooltip(tip(NOT_ANSWERED)))
    };
    let start = act(
        START_ALL,
        "ct-start-all",
        ProjectAct::StartAll,
        !p.start.is_empty(),
    );
    let stop = act(
        STOP_ALL,
        "ct-stop-all",
        ProjectAct::StopAll,
        !p.stop.is_empty(),
    );
    row.child(start)
        .child(stop)
        .child(dots(t, v, g, p, cx))
        .into_any_element()
}

/// The project's ⋯ and its menu while open: Restart all, Remove project.
fn dots(
    t: &Tokens,
    v: &ContainersView,
    g: &ListGroup,
    p: &Project,
    cx: &mut Context<ContainersView>,
) -> AnyElement {
    let at = format!("group:{}", g.key);
    let open = v.menu.as_ref() == Some(&(at.clone(), Pop::Menu));
    let it = at.clone();
    let button = more(
        t,
        SharedString::from(format!("ct-group-dots-{}", g.key)),
        open,
        move |v: &mut ContainersView, cx| {
            let it = (it.clone(), Pop::Menu);
            v.menu = (v.menu.as_ref() != Some(&it)).then_some(it);
            crate::library::menu::opened();
            cx.notify();
        },
        cx,
    );
    let menu = open.then(|| {
        let (name, project) = (p.name.clone(), p.clone());
        let restart = Entry {
            title: RESTART_ALL.0,
            sub: RESTART_ALL.1,
            key: "",
            on: !p.members.is_empty(),
            mono: false,
        };
        let remove = Entry {
            title: REMOVE_PROJECT.0,
            sub: REMOVE_PROJECT.1,
            key: "",
            on: true,
            mono: false,
        };
        let els = vec![
            entry(t, ("ct-group-menu", 0usize), &restart, cx, move |v, cx| {
                v.menu = None;
                v.project_act(&name, ProjectAct::RestartAll, cx);
            }),
            entry(t, ("ct-group-menu", 1usize), &remove, cx, move |v, cx| {
                v.remove_project(&project, cx);
            }),
        ];
        pop(
            t,
            ("ct-group-menu", 320.),
            34.,
            els,
            |v: &mut ContainersView, cx| {
                if v.menu.take().is_some() {
                    cx.notify();
                }
            },
            cx,
        )
    });
    div()
        .flex_none()
        .child(button)
        .children(menu)
        .into_any_element()
}
