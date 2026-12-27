//! The stacks and pages the person starred (`doze_desk::favourites`), as the app holds them: read from the preferences
//! once, shown by a star on a stack's head and on the head of a service with a page, changed there, by ⌘D, from ⌘K and
//! in Settings › General, and listed in the menu bar.
//!
//! There can be five. A sixth is not refused out of hand: Settings opens on the five, and taking one away gives its
//! place to the one waiting.

use doze_desk::StackView;
use doze_desk::favourites::{self as model, Favourite, MOST};
use doze_desk::palette::{DoKind, Doing, Row};
use gpui::{App, Context, Global, Window, div, prelude::*, px};

use crate::actions::ToggleFavourite;
use crate::shell::{Root, Screen};
use crate::theme::Tokens;
use crate::widgets::{icon, tip};

/// The list, and the one waiting for a place in it.
#[derive(Default)]
struct Kept {
    list: Vec<Favourite>,
    waiting: Option<Favourite>,
}

impl Global for Kept {}

/// Reads the list kept, at the app's start.
pub(crate) fn start(cx: &mut App) {
    cx.set_global(Kept {
        list: crate::prefs::recall::favourites(),
        waiting: None,
    });
}

/// The favourites, in the order they were starred.
pub(crate) fn list(cx: &App) -> &[Favourite] {
    cx.try_global::<Kept>().map_or(&[], |k| &k.list)
}

/// The sixth, while it waits for one of the five to be taken away.
pub(crate) fn waiting(cx: &App) -> Option<&Favourite> {
    cx.try_global::<Kept>().and_then(|k| k.waiting.as_ref())
}

/// What starring did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Starred {
    Done,
    /// There are five already: it waits.
    Waits,
}

/// Stars `f`.
pub(crate) fn add(f: &Favourite, cx: &mut App) -> Starred {
    match model::add(list(cx), f.clone()) {
        Ok(new) => {
            keep(new, None, cx);
            Starred::Done
        }
        Err(model::Full) => {
            cx.default_global::<Kept>().waiting = Some(f.clone());
            cx.refresh_windows();
            Starred::Waits
        }
    }
}

/// Takes `f` away; the one waiting has its place.
pub(crate) fn remove(f: &Favourite, cx: &mut App) {
    let mut new = model::remove(list(cx), f);
    if let Some(w) = waiting(cx).cloned() {
        new = model::add(&new, w).unwrap_or(new);
    }
    keep(new, None, cx);
}

/// The one waiting is given up.
pub(crate) fn forget_waiting(cx: &mut App) {
    if waiting(cx).is_some() {
        cx.default_global::<Kept>().waiting = None;
        cx.refresh_windows();
    }
}

fn keep(list: Vec<Favourite>, waiting: Option<Favourite>, cx: &mut App) {
    crate::prefs::recall::save_favourites(&list);
    cx.set_global(Kept { list, waiting });
    cx.refresh_windows();
    crate::around::follow(cx);
}

/// The star beside the name of `f` on its page: filled when it is a favourite. It does what ⌘D does there.
pub(crate) fn star(t: &Tokens, f: &Favourite, cx: &App) -> impl IntoElement + use<> {
    let on = model::has(list(cx), f);
    let (path, color, words) = if on {
        ("icons/star-on.svg", t.accent, "Remove from favourites")
    } else {
        (
            "icons/star.svg",
            t.dim,
            concat!("Add to favourites, in the ", doze_desk::menu_bar!()),
        )
    };
    let key = crate::actions::all()
        .find(|s| s.label == LABEL)
        .and_then(crate::actions::chip)
        .unwrap_or_default();
    let sel = t.sel;
    div()
        .id("star")
        .size(px(28.))
        .flex_none()
        .rounded(px(7.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |d| d.bg(sel))
        .child(icon(path, 16., color))
        .tooltip(tip(format!("{words} {key}")))
        .on_click(|_, window, cx| {
            cx.stop_propagation();
            window.dispatch_action(Box::new(ToggleFavourite), cx);
        })
        .debug_selector(move || if on { "star-on" } else { "star" }.to_owned())
}

/// The action table's row.
pub(crate) const LABEL: &str = "Add or remove a favourite";

const ADD: &str = "favourite:add";
const REMOVE: &str = "favourite:remove";

/// ⌘K's rows: the stack on screen and its service's page, starred or not, then a way to take each favourite away.
/// Each says what it does, so one kept among Recent does the same again.
pub(crate) fn palette_rows(stacks: &[StackView], (key, inst): (&str, &str), cx: &App) -> Vec<Row> {
    let kept = list(cx);
    let key = doze_desk::StackKey::new(key);
    let here = stacks.iter().find(|s| s.key == key).into_iter();
    let here = here.flat_map(|st| {
        let page = st.instance(inst).filter(|v| model::page_of(v).is_some());
        [
            page.map(|v| Favourite::of(st, &v.name)),
            Some(Favourite::of(st, "")),
        ]
    });
    let new = here.flatten().filter(|f| !model::has(kept, f));
    let row = |f: &Favourite, does: &str, label: String, glyph, note: &str| Row {
        glyph,
        tone: "dim",
        label,
        note: note.to_owned(),
        doing: Doing {
            kind: DoKind::App,
            stack_key: f.key.clone(),
            target: f.service.clone(),
            text: does.to_owned(),
            ..Doing::default()
        },
        also: "star favorite",
        ..Row::default()
    };
    let adds = new.map(|f| {
        let label = format!("Add {} to favourites", f.name(stacks));
        row(
            &f,
            ADD,
            label,
            "☆",
            concat!("in the ", doze_desk::menu_bar!()),
        )
    });
    let removes = kept.iter().map(|f| {
        let label = format!("Remove {} from favourites", f.name(stacks));
        row(f, REMOVE, label, "★", "")
    });
    adds.chain(removes).collect()
}

impl Root {
    /// ⌘D and the star: the page of the service on screen, or the stack on screen.
    pub(crate) fn toggle_favourite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let service = match &self.screen {
            Screen::Instance(_, name) => name.clone(),
            _ => String::new(),
        };
        let Some(st) = self.key().and_then(|k| self.hub().stack(k)) else {
            self.say(
                "Open a stack, or a service with a page, to make it a favourite.",
                cx,
            );
            return;
        };
        let f = Favourite::of(&st, &service);
        if model::has(list(cx), &f) {
            remove(&f, cx);
        } else if !service.is_empty() && st.instance(&service).and_then(model::page_of).is_none() {
            self.say(
                format!(
                    "{service} has no page to open, so it cannot be a favourite. Its stack can."
                ),
                cx,
            );
        } else {
            self.star(&f, window, cx);
        }
    }

    /// A ⌘K row of [`palette_rows`]; false when `d` is none of them.
    pub(crate) fn favourite_doing(
        &mut self,
        d: &Doing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let named = |stack: String| Favourite {
            key: d.stack_key.clone(),
            stack,
            service: d.target.clone(),
        };
        match d.text.as_str() {
            ADD => {
                let st = self.hub().stack(&doze_desk::StackKey::new(&d.stack_key));
                self.star(&named(st.map(|s| s.name).unwrap_or_default()), window, cx);
            }
            REMOVE => remove(&named(String::new()), cx),
            _ => return false,
        }
        true
    }

    /// Stars `f`, or shows the five it would be a sixth to.
    fn star(&mut self, f: &Favourite, window: &mut Window, cx: &mut Context<Self>) {
        if add(f, cx) == Starred::Waits {
            self.open_settings(Some(crate::settings::Section::General), false, window, cx);
        }
    }
}

/// "Five is the most. …", above the five, while one waits.
pub(crate) fn full_words(name: &str) -> String {
    let most = match MOST {
        5 => "Five".to_owned(),
        n => n.to_string(),
    };
    format!("{most} favourites is the most. Take one away and {name} takes its place.")
}
