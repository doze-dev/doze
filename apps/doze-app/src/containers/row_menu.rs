//! A container row's own doors (owner, 2026-12-12): its address opens in the browser (a web server's) or is copied
//! (anything else), with `+N` opening a small list of its other ports (Open, Copy); and its ⋯ menu: Open, Copy
//! address, Restart, Show in compose file (a Compose member's), Remove (behind the Undo bar). Each has its key on
//! the list too (keys.rs), and the menu names it. The menu's frame and entries are the Library's (`library::menu`).

use doze_containers_view::address::{self, Address};
use doze_containers_view::container::is_awake;
use doze_desk::overview::Row;
use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};

use super::ContainersView;
use crate::instance::ui::copy_link;
use crate::library::menu::{Entry, entry, more, pop};
use crate::theme::{Tokens, ty};
use crate::widgets::Mono as _;

/// Which of a row's pop-overs is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pop {
    /// Its ⋯ menu.
    Menu,
    /// Its other ports (`+N`).
    Ports,
}

// Compose's label for the files a project was made from, comma-separated.
use doze_containers_view::labels::COMPOSE_FILES as CONFIG_FILES;

impl ContainersView {
    /// The address of the container `name`, as every surface says it.
    pub(crate) fn address_of(&self, name: &str) -> Option<Address> {
        if doze_desk::shared::is_key(name) {
            let s = doze_desk::shared::find(&self.shared, name)?;
            let at = Some(s.view.address.clone()).filter(|a| !a.is_empty())?;
            return Some(Address {
                shown: at.clone(),
                copy: at,
                web: false,
                at: None,
                more: Vec::new(),
                note: None,
            });
        }
        let c = self.state.containers.iter().find(|c| c.name == name)?;
        address::of(c, self.state.fronted)
    }

    /// Opens `pop` on the row `name`, or closes it when it is the one open.
    fn flip_pop(&mut self, name: &str, pop: Pop, cx: &mut Context<Self>) {
        let it = (name.to_owned(), pop);
        self.menu = if self.menu.as_ref() == Some(&it) {
            None
        } else {
            Some(it)
        };
        crate::library::menu::opened();
        cx.notify();
    }

    fn close_pop(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            cx.notify();
        }
    }

    /// `o`, a click on a row's address, Open: a web server's address in the browser; any other is copied, since a
    /// browser has nothing to show for it.
    pub(crate) fn open_address(&mut self, name: &str, cx: &mut Context<Self>) {
        self.menu = None;
        match self.address_of(name) {
            Some(a) if a.web => crate::outward::open_url(cx, &a.copy),
            Some(a) => {
                crate::outward::copy(cx, &a.copy);
                let name = self.row_name(name);
                self.say(
                    format!(
                        "{} is not a web server: copied its address, {}",
                        name, a.shown
                    ),
                    cx,
                );
            }
            None => self.say(format!("{name} has no address to open."), cx),
        }
        cx.notify();
    }

    /// The compose file the container `name` was made from, when it is a Compose project's.
    fn compose_file(&self, name: &str) -> Option<String> {
        let c = self.state.containers.iter().find(|c| c.name == name)?;
        let files = c.request.labels.get(CONFIG_FILES)?;
        files
            .split(',')
            .map(str::trim)
            .find(|f| !f.is_empty())
            .map(str::to_owned)
    }

    /// `r`, Restart: an awake container of the engine's own (a doze stack restarts its own).
    pub(crate) fn can_restart(&self, name: &str) -> bool {
        self.state
            .containers
            .iter()
            .any(|c| c.name == name && is_awake(c))
            && self.restartable(name)
    }
}

/// The address cell: the address, a click opening it; `+N` beside it opens the other ports.
pub(super) fn address_cell(
    t: &Tokens,
    v: &ContainersView,
    r: &Row,
    w: f32,
    cx: &mut Context<ContainersView>,
) -> AnyElement {
    let Some(a) = v.address_of(r.opens()) else {
        return give_way(plain(t, &r.address, w), v).into_any_element();
    };
    let name = r.opens().to_owned();
    let shown = div()
        .id(SharedString::from(format!("ct-addr-{name}")))
        .min_w_0()
        .overflow_hidden()
        .text_ellipsis()
        .cursor_pointer()
        .hover(|d| d.text_color(t.accent).underline())
        .tooltip(crate::widgets::tip(if a.web {
            "Open in browser"
        } else {
            "Copy the address"
        }))
        .on_click(cx.listener(move |v, _, _, cx| {
            cx.stop_propagation();
            v.open_address(&name, cx);
        }))
        .child(SharedString::from(a.shown.clone()));
    let open = v.menu.as_ref() == Some(&(r.name.clone(), Pop::Ports));
    let plus = (!a.more.is_empty()).then(|| {
        let name = r.name.clone();
        div()
            .id(SharedString::from(format!("ct-more-{name}")))
            .flex_none()
            .px(px(4.))
            .rounded(px(4.))
            .text_color(if open { t.accent } else { t.dim })
            .cursor_pointer()
            .hover(|d| d.bg(t.sel).text_color(t.text))
            .on_click(cx.listener(move |v, _, _, cx| {
                cx.stop_propagation();
                v.flip_pop(&name, Pop::Ports, cx);
            }))
            .child(format!("+{}", a.more.len()))
    });
    let ports = open.then(|| ports(t, &a.more, cx));
    give_way(plain(t, "", w), v)
        .relative()
        .flex()
        .items_center()
        .gap(px(4.))
        .child(shown)
        .children(plus)
        .children(ports)
        .into_any_element()
}

/// In a narrow window the address gives way with the name and the state (`list::ADDR_MIN`).
fn give_way(d: gpui::Div, v: &ContainersView) -> gpui::Div {
    d.when(!v.wide, |d| {
        d.flex_shrink(1.).min_w(px(super::list::ADDR_MIN))
    })
}

fn plain(t: &Tokens, text: &str, w: f32) -> gpui::Div {
    div()
        .w(px(w))
        .flex_none()
        .min_w_0()
        .mono_face()
        .text_size(px(ty::SM))
        .text_color(t.text)
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .child(SharedString::from(text.to_owned()))
}

/// The other ports at its name, each with Open and Copy.
fn ports(t: &Tokens, more: &[String], cx: &mut Context<ContainersView>) -> AnyElement {
    let els = more
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let (open, copy) = (format!("http://{m}"), m.clone());
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(10.))
                .min_h(px(30.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .mono_face()
                        .text_size(px(ty::SM))
                        .child(SharedString::from(m.clone())),
                )
                .child(
                    copy_link(t, ("ct-port-open", i), "Open").on_click(cx.listener(
                        move |v, _, _, cx| {
                            cx.stop_propagation();
                            crate::outward::open_url(cx, &open);
                            v.close_pop(cx);
                        },
                    )),
                )
                .child(
                    copy_link(t, ("ct-port-copy", i), "Copy").on_click(cx.listener(
                        move |v, _, _, cx| {
                            cx.stop_propagation();
                            crate::outward::copy(cx, &copy);
                            v.say(format!("copied {copy} to the clipboard"), cx);
                            v.close_pop(cx);
                        },
                    )),
                )
                .into_any_element()
        })
        .collect();
    pop(
        t,
        ("ct-ports", 400.),
        24.,
        els,
        |v: &mut ContainersView, cx| v.close_pop(cx),
        cx,
    )
}

/// The ⋯ at the row's end, and its menu while open.
pub(super) fn menu_button(
    t: &Tokens,
    v: &ContainersView,
    r: &Row,
    cx: &mut Context<ContainersView>,
) -> AnyElement {
    let open = v.menu.as_ref() == Some(&(r.opens().to_owned(), Pop::Menu));
    let name = r.opens().to_owned();
    let dots = more(
        t,
        SharedString::from(format!("ct-dots-{name}")),
        open,
        move |v: &mut ContainersView, cx| v.flip_pop(&name, Pop::Menu, cx),
        cx,
    )
    .flex_none();
    div()
        .w(px(28.))
        .flex_none()
        .child(dots)
        .children(open.then(|| {
            if r.shared.is_empty() {
                menu(t, v, &r.name, cx)
            } else {
                shared_menu(t, v, r, cx)
            }
        }))
        .into_any_element()
}

fn sep(t: &Tokens) -> AnyElement {
    div()
        .h(px(1.))
        .mx(px(6.))
        .my(px(3.))
        .bg(t.line)
        .into_any_element()
}

/// Open, Copy address and Restart, each with its key.
fn verbs(
    t: &Tokens,
    v: &ContainersView,
    name: &str,
    cx: &mut Context<ContainersView>,
) -> Vec<AnyElement> {
    let a = v.address_of(name);
    let n = name.to_owned();
    let item =
        |title: &'static str, sub: String, key: &'static str, on: bool| (title, sub, key, on);
    let mut els = Vec::new();
    let rows = [
        item(
            "Open",
            a.as_ref().map(|a| a.copy.clone()).unwrap_or_default(),
            "o",
            a.as_ref().is_some_and(|a| a.web),
        ),
        item(
            "Copy address",
            a.as_ref().map(|a| a.shown.clone()).unwrap_or_default(),
            "y",
            a.is_some(),
        ),
        item(
            "Restart",
            "stops it, then starts it again".to_owned(),
            "r",
            v.can_restart(name),
        ),
    ];
    for (i, (title, sub, key, on)) in rows.into_iter().enumerate() {
        let n = n.clone();
        let e = Entry {
            title,
            sub: &sub,
            key,
            on,
            mono: i < 2,
        };
        els.push(entry(
            t,
            ("ct-menu", i),
            &e,
            cx,
            move |v: &mut ContainersView, cx| {
                v.menu = None;
                match i {
                    0 => v.open_address(&n, cx),
                    1 => v.copy_named(&n, cx),
                    _ => v.restart(&n, cx),
                }
                cx.notify();
            },
        ));
    }
    els
}

/// A shared container's ⋯: its address, then what its state offers, each for every stack that uses it.
fn shared_menu(
    t: &Tokens,
    v: &ContainersView,
    r: &Row,
    cx: &mut Context<ContainersView>,
) -> AnyElement {
    let copy = Entry {
        title: "Copy address",
        sub: &r.address,
        key: "y",
        on: !r.address.is_empty(),
        mono: true,
    };
    let image = r.shared.clone();
    let mut els = vec![entry(
        t,
        ("ct-menu", 1usize),
        &copy,
        cx,
        move |v: &mut ContainersView, cx| {
            v.menu = None;
            v.copy_named(&image, cx);
            cx.notify();
        },
    )];
    let acts = v.shared_offers(&r.shared);
    if !acts.is_empty() {
        els.push(sep(t));
        els.extend(super::shared_page::entries(t, &r.shared, &acts, cx));
    }
    pop(
        t,
        ("ct-menu", 300.),
        34.,
        els,
        |v: &mut ContainersView, cx| v.close_pop(cx),
        cx,
    )
}

fn menu(
    t: &Tokens,
    v: &ContainersView,
    name: &str,
    cx: &mut Context<ContainersView>,
) -> AnyElement {
    let n = name.to_owned();
    let compose = v.compose_file(name);
    let mut els = verbs(t, v, name, cx);
    if let Some(file) = compose {
        let shown = doze_containers_view::format::tilde(&file, doze_display::home().as_deref());
        let e = Entry {
            title: "Show in compose file",
            sub: &shown,
            key: "",
            on: true,
            mono: true,
        };
        els.push(entry(
            t,
            ("ct-menu", 3usize),
            &e,
            cx,
            move |v: &mut ContainersView, cx| {
                v.close_pop(cx);
                crate::outward::open_path(cx, std::path::Path::new(&file));
            },
        ));
    }
    els.push(sep(t));
    let e = Entry {
        title: "Remove…",
        sub: "with a moment to undo; volumes and image stay",
        key: "⌫",
        on: true,
        mono: false,
    };
    els.push(entry(
        t,
        ("ct-menu", 4usize),
        &e,
        cx,
        move |v: &mut ContainersView, cx| {
            v.menu = None;
            v.ask_remove(&n, cx);
        },
    ));
    pop(
        t,
        ("ct-menu", 300.),
        34.,
        els,
        |v: &mut ContainersView, cx| v.close_pop(cx),
        cx,
    )
}
