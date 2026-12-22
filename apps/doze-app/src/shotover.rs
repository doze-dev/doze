//! `doze-app shot` for M2's overlays: ⌘K with a query, a scope or a row done (`--query`, `--scope`, `--enter`), and
//! Needs you's surfaces (`--over bell|alerts|away`). An alert is a red item that appeared while the window was open,
//! and the away strip what happened while it was closed, so a shot stages them from the fixture's own items and
//! journal as the window would have met them.

use std::time::Duration;

use gpui::{Context, Window};

use crate::cli::{Screen, Shot};
use crate::overlays::Overlay;
use crate::shell::Root;

/// Sets ⌘K or Needs you up as the shot asks.
pub(crate) fn stage(root: &mut Root, window: &mut Window, cx: &mut Context<Root>, s: &Shot) {
    let stacks = root.hub_stacks();
    if s.screen == Screen::Palette
        && let Some(Overlay::Palette(p)) = root.overlay_now()
    {
        p.update(cx, |p, cx| {
            if let Some(sc) = s.scope.as_deref().and_then(|sc| scope_of(&stacks, sc)) {
                p.set_scope(sc, cx);
            }
            if let Some(q) = &s.query {
                p.type_in(q, window, cx);
            }
            if s.enter {
                p.choose(window, cx);
            }
        });
    }
    if s.machine_unset {
        machine_unset(root, cx);
    }
    match s.over.as_deref() {
        Some("bell") => root.on_bell(&crate::actions::OpenBell, window, cx),
        Some(
            w @ ("checks" | "engine-log" | "undo" | "adopt" | "default-docker" | "sleep-engine"
            | "row-menu" | "row-ports"),
        ) => containers(root, w, window, cx),
        Some(w) if w.starts_with("remove-volume=") || w.starts_with("remove=") => {
            containers(root, w, window, cx)
        }
        Some(w) if w.starts_with("setting=") => {
            setting(root, w.trim_start_matches("setting="), window, cx)
        }
        Some(w) if w.starts_with("status=") => status(root, w.trim_start_matches("status="), cx),
        Some(w) if w.contains('=') && group(root, w, cx) => {}
        Some("first-run") => root.first_run_shot(cx),
        // The help sheet over whatever page the shot is on; `help-words` on its glossary, `help-everywhere` on
        // Everywhere's keys; `--query` typed in.
        Some(w @ ("help" | "help-words" | "help-everywhere")) => {
            help(root, w, s.query.as_deref(), window, cx)
        }
        Some("alerts") => {
            root.attn.alerts = root
                .attn
                .list
                .items
                .iter()
                .filter(|i| i.red && !i.fixed)
                .take(3)
                .cloned()
                .collect();
            cx.notify();
        }
        Some("away") => {
            let now = root.hub_now();
            let since = now
                .checked_sub(Duration::from_secs(3 * 3600 + 30 * 60))
                .unwrap_or(now);
            root.attn.away = doze_desk::attention::away::away_of(
                &stacks,
                since,
                now,
                doze_desk::page::time::Zone::UTC,
            );
            cx.notify();
        }
        Some("note") => note(root, &stacks, cx),
        // The ⋯ menu: the selected Library row's (`--select` a stack by name), or the stack page head's.
        Some("menu") => menu(root, s, cx),
        _ => {}
    }
}

/// The help sheet over the page, on the section `w` names (its own context's for `help`) or with a filter typed.
fn help(root: &mut Root, w: &str, q: Option<&str>, window: &mut Window, cx: &mut Context<Root>) {
    use crate::overlays::help::model::Section;
    root.on_help(&crate::actions::ShowHelp, window, cx);
    let on = match w {
        "help-words" => Some(Section::Words),
        "help-everywhere" => Some(Section::Keys(crate::actions::Scope::Global)),
        _ => None,
    };
    if let Some(Overlay::Help(h)) = root.overlay_now() {
        h.update(cx, |h, cx| {
            if let Some(on) = on {
                h.show(on, window, cx);
            }
            if let Some(q) = q {
                h.type_in(q, window, cx);
            }
        });
    }
}

/// The ⋯ menu: the stack page head's (Home has none).
fn menu(root: &mut Root, s: &Shot, cx: &mut Context<Root>) {
    crate::library::menu::opened();
    if root.key().is_some() {
        root.overview.update(cx, |o, cx| {
            o.menu = true;
            cx.notify();
        });
        return;
    }
    let _ = s;
}

/// A notification said in the app (no bundle, M3): the rules see the stack well, then as the fixture has it, and
/// what they say goes out the way an unbundled app says it.
fn note(root: &Root, stacks: &[doze_desk::StackView], cx: &mut Context<Root>) {
    let mut rules = doze_desk::notify::Rules::new();
    let well: Vec<doze_desk::StackView> = stacks
        .iter()
        .map(|st| {
            let mut st = st.clone();
            let fine = st
                .instances
                .iter()
                .cloned()
                .map(|mut v| {
                    v.state = "active".into();
                    v
                })
                .collect();
            st.instances = std::sync::Arc::new(fine);
            st
        })
        .collect();
    let now = root.hub_now();
    rules.next(&well, &|_, _| false, now);
    for n in rules.next(stacks, &|_, _| false, now) {
        let native = doze_desk::notify::native(&n, &root.attn.list);
        crate::around::notes::in_app(cx, &native);
    }
}

/// `--scope shop` or `--scope shop/db`: a stack by its name, and a service in it.
fn scope_of(stacks: &[doze_desk::StackView], sc: &str) -> Option<doze_desk::palette::Scope> {
    let (stack, name) = match sc.split_once('/') {
        Some((a, b)) => (a, Some(b.to_owned())),
        None => (sc, None),
    };
    let st = stacks.iter().find(|s| s.name == stack)?;
    Some(doze_desk::palette::Scope {
        key: st.key.dir().to_string_lossy().into_owned(),
        name,
    })
}

/// The Containers list narrowed by its head's filter as a press would (`status=asleep`, `stopped`, `awake`,
/// `failed`; `all` or any other word: All).
fn status(root: &mut Root, word: &str, cx: &mut Context<Root>) {
    let chosen = doze_desk::containers::order::Status::ALL
        .into_iter()
        .find(|s| s.word().eq_ignore_ascii_case(word));
    root.containers.update(cx, |c, cx| {
        c.arranged.0 = chosen;
        c.refresh(cx);
        cx.notify();
    });
}

/// The Engine page's sheet for one setting: `setting=Mirrors` opens it holding what is kept,
/// `setting=Proxy:mode=Manual;http=http://proxy:3128` fills fields by id, and a `!` at the end presses Save.
fn setting(root: &mut Root, what: &str, window: &mut Window, cx: &mut Context<Root>) {
    let (what, save) = match what.strip_suffix('!') {
        Some(w) => (w, true),
        None => (what, false),
    };
    let (label, fill) = what.split_once(':').unwrap_or((what, ""));
    let Some(label) = doze_containers_view::settings_form::TYPED
        .into_iter()
        .find(|l| l.eq_ignore_ascii_case(label))
    else {
        return;
    };
    root.engine_setting(label, window, cx);
    let Some(f) = root.form() else { return };
    f.update(cx, |f, cx| {
        for (id, text) in fill.split(';').filter_map(|p| p.split_once('=')) {
            f.type_in(id, text, window, cx);
        }
        if save {
            f.submit(cx);
        }
    });
}

/// The Containers tab's questions (storyboard app-05, app-14 right, moves 7) over whatever page the shot is on,
/// or a remove waiting behind its Undo bar.
fn containers(root: &mut Root, what: &str, window: &mut Window, cx: &mut Context<Root>) {
    use doze_desk::containers::sheets;
    if what == "checks" || what == "engine-log" {
        let tool = if what == "checks" {
            doze_desk::containers::tools::Tool::Checks
        } else {
            doze_desk::containers::tools::Tool::EngineLog
        };
        root.containers.update(cx, |c, cx| c.run_tool(tool, cx));
        return;
    }
    // A row's ⋯ menu (`row-menu`) or its other ports (`row-ports`): blog-api-1's, and happy_kare's ports.
    if let Some(pop) = match what {
        "row-menu" => Some(("blog-api-1", crate::containers::row_menu::Pop::Menu)),
        "row-ports" => Some(("happy_kare", crate::containers::row_menu::Pop::Ports)),
        _ => None,
    } {
        crate::library::menu::opened();
        root.containers.update(cx, |c, cx| {
            c.menu = Some((pop.0.to_owned(), pop.1));
            cx.notify();
        });
        return;
    }
    if what == "undo" {
        root.containers
            .update(cx, |c, cx| c.remove_later(vec!["happy_kare".into()], cx));
        return;
    }
    let e = root.hub().engine();
    let facts = doze_desk::containers::fixtures::docker_facts();
    let d = match what {
        "adopt" => Some(doze_desk::containers::adopt::notice(&e, Some(&facts))),
        "default-docker" => Some(sheets::default_docker(Some(facts.pointed()))),
        w if w.starts_with("remove-volume=") => {
            sheets::remove_volume(&e, w.trim_start_matches("remove-volume="))
        }
        // A stack's container's Remove… (`remove=post-mail`), over its page.
        w if w.starts_with("remove=") => {
            doze_desk::containers::remove::stack_remove(&e, w.trim_start_matches("remove="))
        }
        _ => sheets::sleep_engine(&e),
    };
    if let Some(d) = d {
        root.containers_dialog(d, window, cx);
    }
}

/// A group of the Containers list: `fold=compose/blog` folds it, `group-menu=blog` opens a
/// project's ⋯, `stop=NAME` and `stop-all=blog` press Stop and Stop all (asked of the engine), `start-all=blog`
/// and `restart-all=blog` Start all and Restart all, `remove-project=blog` Remove project (behind its Undo bar).
/// `false` for any other.
fn group(root: &mut Root, what: &str, cx: &mut Context<Root>) -> bool {
    use doze_desk::containers::project::ProjectAct;
    let Some((verb, on)) = what.split_once('=') else {
        return false;
    };
    let on = on.to_owned();
    let known = matches!(
        verb,
        "fold"
            | "group-menu"
            | "stop"
            | "stop-all"
            | "start-all"
            | "restart-all"
            | "remove-project"
    );
    if known {
        root.containers.update(cx, |c, cx| {
            c.refresh(cx);
            match verb {
                "fold" => {
                    c.folded.insert(on);
                }
                "group-menu" => {
                    crate::library::menu::opened();
                    c.menu = Some((
                        format!("group:compose/{on}"),
                        crate::containers::row_menu::Pop::Menu,
                    ));
                }
                "stop" => c.ask(doze_desk::containers::Ask::Stop, &on, false, cx),
                "stop-all" => c.project_act(&on, ProjectAct::StopAll, cx),
                "restart-all" => c.project_act(&on, ProjectAct::RestartAll, cx),
                "remove-project" => {
                    let e = c.state.clone();
                    if let Some(p) = doze_desk::containers::project::of(&e, &on) {
                        c.remove_project(&p, cx);
                    }
                }
                _ => c.project_act(&on, ProjectAct::StartAll, cx),
            }
            cx.notify();
        });
    }
    known
}

/// A machine with its names and a domain not in place and an earlier certificate to tidy: Needs you's one item.
fn machine_unset(root: &mut Root, cx: &mut Context<Root>) {
    let part = |section: &str, name: &str, fix: &str| doze_desk::attention::MachinePart {
        section: section.into(),
        name: name.into(),
        ok: false,
        text: String::new(),
        fix: fix.into(),
        attention: false,
    };
    root.attn.parts = Some(vec![
        part("names", "network", "doze dns-setup"),
        part("domains", "route dev.shop.example", "doze trust"),
        // Works and wants tidying: counted into the one notice, never a row of its own.
        doze_desk::attention::MachinePart {
            ok: true,
            attention: true,
            ..part(
                "names",
                "earlier certificate",
                "doze trust --forget 7c2742e4a8c7",
            )
        },
    ]);
    root.rebuild_attention(cx);
}
