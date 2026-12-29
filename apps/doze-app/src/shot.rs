//! `doze-app shot`: a screen rendered offscreen to a PNG through GPUI's own renderer (`render_to_image`, behind the
//! `capture` feature): no screen-recording permission and no picture of the desktop. The window is fed by a fixture
//! daemon through the hub, the same path a live window takes; the shot is taken once the page has its stack, the Map
//! has fitted, and the entrance motion is over.

use std::process::ExitCode;
use std::time::{Duration, Instant};

use gpui::{App, AppContext as _, AsyncApp, Bounds, QuitMode, WindowHandle, px, size};

use crate::cli::{Screen, Shot};
use crate::overview::View;
use crate::shell::{Root, Screen as Page};
use crate::theme::{Choice, Density};

pub(crate) fn run(s: Shot) -> ExitCode {
    if s.from.fixture.is_none() && s.from.synth.is_none() && s.home.is_none() {
        eprintln!("doze-app shot: name a stack with --fixture NAME, --synth N or --home PATH");
        return ExitCode::from(2);
    }
    // A fixture's clock starts at the moment the Go fixtures were recorded at, so ages read as the goldens do; a real
    // home's stacks are read live.
    let home = s.home.clone().unwrap_or_else(std::env::temp_dir);
    let source = match crate::source_for(&s.from, home) {
        Ok(src) => std::rc::Rc::new(src),
        Err(e) => {
            eprintln!("doze-app shot: {e:#}");
            return ExitCode::FAILURE;
        }
    };
    // Settings › Machine's PATH row shows what the shell answered, not that it is still being asked.
    let _ = doze_os::shell_env::once();
    // A port held for the shot: a port clash names this process as its holder.
    let _held = s
        .hold
        .and_then(|p| std::net::TcpListener::bind(("127.0.0.1", p)).ok());
    // Far off screen, but a window all the same: it never takes the person's input (`crate::handsoff`).
    crate::handsoff::set();
    gpui_platform::application()
        .with_assets(crate::assets::Assets)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            // A capture finds work that has no place on this thread, as the app itself does.
            doze_desk::drawing::mark();
            crate::app::boot_core(cx);
            cx.set_activation_policy(gpui::ActivationPolicy::Accessory);
            crate::app::boot_ui(cx, Choice { mode: s.mode });
            if s.reduce {
                cx.set_reduce_motion(true);
            }
            let hub = source.hub.clone();
            hub.set_visible(true);
            // Far off the screen, so the pointer is never over it: a shot has no hover in it.
            let bounds = Bounds {
                origin: gpui::point(px(-20_000.), px(-20_000.)),
                size: size(px(s.size.0), px(s.size.1)),
            };
            let first = source.first.clone();
            let facts = source.facts.clone();
            let root_hub = hub.clone();
            let made = cx.open_window(crate::app::options(bounds, true), move |window, cx| {
                cx.new(|cx| Root::new(root_hub, first, facts, window, cx))
            });
            let keep = source.clone();
            cx.spawn(async move |cx: &mut AsyncApp| {
                let Ok(h) = made.await else {
                    eprintln!("doze-app shot: no window");
                    cx.update(|cx| cx.quit());
                    return;
                };
                cx.update(|cx| crate::handsoff::after_open(h.into(), cx));
                cx.spawn(async move |cx: &mut AsyncApp| {
                    // The window hears the hub's batches, as the app's pump has it.
                    while let Ok(batch) = hub.updates().recv().await {
                        let _ = h.update(cx, |root, _, cx| root.apply(&batch, cx));
                    }
                })
                .detach();
                take(cx, h, &s, &keep).await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    ExitCode::SUCCESS
}

/// Lays the window out and paints it now. A frame normally waits for the display; with the display asleep (an idle
/// Mac, a CI runner) none comes, and the shot would read a stale frame, so the shot draws for itself.
fn paint(cx: &mut AsyncApp, h: WindowHandle<Root>) {
    let any: gpui::AnyWindowHandle = h.into();
    let _ = cx.update_window(any, |_, w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    });
}

async fn pause(cx: &mut AsyncApp, ms: u64) {
    cx.background_executor()
        .timer(Duration::from_millis(ms))
        .await;
}

/// Waits for the stack and the first fit, sets the scene up, renders, saves.
async fn take(cx: &mut AsyncApp, h: WindowHandle<Root>, s: &Shot, src: &crate::source::Source) {
    let start = Instant::now();
    loop {
        let ready = h.update(cx, |root, window, cx| {
            root.refresh(cx);
            ready(root, window, cx, s)
        });
        if ready.unwrap_or(false) || start.elapsed() > Duration::from_secs(10) {
            break;
        }
        paint(cx, h);
        pause(cx, 50).await;
    }
    let _ = h.update(cx, |root, window, cx| stage(root, window, cx, s));
    pause(cx, 300).await;
    let _ = h.update(cx, |root, window, cx| map_stage(root, window, cx, s));
    if matches!(s.screen, Screen::Instance | Screen::Logs) {
        // A long log for the instance the shot selects (`--lines`), printed once the stack's page watches its logs.
        if let Some(inst) = s.select.as_deref().filter(|_| s.lines > 0) {
            for i in 0..s.lines {
                src.push(&crate::logbench::line_of(inst, i));
            }
        }
        // The meters and the logs stream once a page watches them.
        pause(cx, 1500).await;
        let _ = h.update(cx, |root, window, cx| inside(root, window, cx, s));
        pause(cx, 600).await;
    }
    // Let the entrance motion finish (280 ms at most), the CLI's answers land, and the cache refine.
    pause(cx, 700).await;
    let _ = h.update(cx, |root, window, cx| {
        crate::shotover::stage(root, window, cx, s);
        logs_at(root, cx, s);
    });
    pause(cx, 500).await;
    let _ = h.update(cx, |root, _, cx| {
        root.take_kept(cx);
        root.refresh(cx);
    });
    paint(cx, h);
    pause(cx, 400).await;
    crate::shot_act::run(cx, h, s.act.as_deref()).await;
    if s.wait > 0 {
        pause(cx, s.wait).await;
        let _ = h.update(cx, |root, _, cx| root.refresh(cx));
    }
    paint(cx, h);
    pause(cx, 60).await;
    // Once more: the entrance motion began at the paint before, and is over now.
    paint(cx, h);
    match h.update(cx, |_, window, _| window.render_to_image()) {
        Ok(Ok(img)) => match img.save(&s.out) {
            Ok(()) => println!("{} {}x{}", s.out.display(), img.width(), img.height()),
            Err(e) => eprintln!("doze-app shot: save: {e}"),
        },
        Ok(Err(e)) => eprintln!("doze-app shot: render: {e:#}"),
        Err(e) => eprintln!("doze-app shot: window: {e:#}"),
    }
}

/// The page the shot wants has what it shows.
fn ready(
    root: &mut Root,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<Root>,
    s: &Shot,
) -> bool {
    let stacks = root.library.read(cx).lib.stacks.len();
    // The Map, the palette and the help sheet are shot over the Map view, which must be shown to fit.
    let over_map = matches!(s.screen, Screen::Map | Screen::Palette | Screen::Help);
    if over_map && root.key().is_some() && root.overview.read(cx).view != View::Map {
        root.overview.update(cx, |o, cx| o.set_view(View::Map, cx));
    }
    match s.screen {
        Screen::Library => s.from.fixture.as_deref() == Some("none") || stacks > 1,
        Screen::Containers => root.hub().engine().reach != doze_desk::containers::Reach::Unknown,
        Screen::Map | Screen::Palette | Screen::Help if s.stack.is_none() => {
            let m = root.map.read(cx);
            root.key().is_some() && m.cam.fitted && !m.layout.cards.is_empty()
        }
        _ => {
            if let Some(key) = target(root, cx, s) {
                if root.key() != Some(&key) {
                    root.go(Page::Stack(key), window, cx);
                }
                !root.overview.read(cx).home.groups.is_empty()
                    || !root
                        .overview
                        .read(cx)
                        .home
                        .stopped
                        .as_ref()
                        .is_none_or(|st| st.problem.is_empty())
            } else {
                false
            }
        }
    }
}

/// The stack the shot names, or the fixture's running one.
fn target(root: &Root, cx: &gpui::App, s: &Shot) -> Option<doze_desk::StackKey> {
    let lib = &root.library.read(cx).lib;
    let row = match &s.stack {
        Some(name) => lib.stacks.iter().find(|r| &r.name == name),
        None => lib.stacks.iter().find(|r| r.running),
    }?;
    Some(doze_desk::StackKey::new(row.key.clone()))
}

/// The page, its view, the selection, the density, the Grid's cell, the overlay the shot asks for.
fn stage(root: &mut Root, window: &mut gpui::Window, cx: &mut gpui::Context<Root>, s: &Shot) {
    if let Some(d) = s.density.as_deref().and_then(Density::parse) {
        root.library.update(cx, |l, cx| l.set_density(d, cx));
        root.overview.update(cx, |o, cx| o.set_density(d, cx));
    }
    let view = match s.screen {
        Screen::Tiles => Some(View::Tiles),
        Screen::List => Some(View::List),
        Screen::Grid => Some(View::Grid),
        Screen::Map => Some(View::Map),
        Screen::Setup => Some(View::Setup),
        _ => None,
    };
    match (s.screen, view) {
        (Screen::Library, _) => root.go(Page::Library, window, cx),
        (_, Some(v)) => {
            root.overview.update(cx, |o, cx| {
                o.set_view(v, cx);
                if let Some(sel) = &s.select {
                    o.select(sel, cx);
                }
                if let (View::Grid, Some(cell)) = (v, &s.hover) {
                    o.cur = grid_cell(o, cell);
                }
                // `--at X,Y` scrolls the Grid there (the sticky head and service column stay).
                if let (View::Grid, Some((x, y))) = (v, s.at) {
                    (o.grid.x, o.grid.y) = (x as f32, y as f32);
                }
                // `--at 0,N` on Setup: row N at the top.
                if let (View::Setup, Some((_, y))) = (v, s.at) {
                    let row = y.max(0.) as usize;
                    o.setup
                        .scroll
                        .scroll_to_item_strict(row, gpui::ScrollStrategy::Top);
                }
            });
        }
        _ => {}
    }
    match s.screen {
        Screen::Palette => root.on_palette(&crate::actions::OpenPalette, window, cx),
        Screen::Help => root.on_help(&crate::actions::ShowHelp, window, cx),
        Screen::Instance => {
            if let Some(name) = &s.select {
                root.open_instance(name, window, cx);
            }
        }
        Screen::Logs => root.open_logs(window, cx),
        Screen::Containers => containers_stage(root, window, cx, s),
        Screen::General | Screen::Machine | Screen::About => {
            let at = match s.screen {
                Screen::Machine => crate::settings::Section::Machine,
                Screen::About => crate::settings::Section::About,
                _ => crate::settings::Section::General,
            };
            root.open_settings(Some(at), false, window, cx);
        }
        _ => {}
    }
}

/// `row/column` in the Grid, as indices.
fn grid_cell(o: &crate::overview::OverviewView, cell: &str) -> Option<(usize, usize)> {
    let (r, c) = cell.split_once('/')?;
    let g = &o.home.grid;
    Some((
        g.rows.iter().position(|x| x.name == r)?,
        g.cols.iter().position(|x| x.name == c)?,
    ))
}

/// The Map's camera, selection and hover, and its find box.
fn map_stage(root: &mut Root, window: &mut gpui::Window, cx: &mut gpui::Context<Root>, s: &Shot) {
    if s.screen != Screen::Map && s.screen != Screen::Palette && s.screen != Screen::Help {
        return;
    }
    root.map.update(cx, |m, cx| {
        if let Some(z) = s.zoom {
            let f = z / m.cam.zoom;
            m.cam.zoom_centre(f, m.layout.bounds);
        }
        if let Some((x, y)) = s.at {
            m.cam.centre_on(x, y, m.layout.bounds);
        }
        if let Some(id) = s.select.as_deref().and_then(|n| m.card_named(n)) {
            m.lit = Some(id);
            if s.zoom.is_some() && s.at.is_none() {
                let c = m.layout.card(id).map(|c| c.rect.center());
                if let Some(c) = c {
                    m.cam.centre_on(c.x, c.y, m.layout.bounds);
                }
            }
        }
        m.hover = s.hover.as_deref().and_then(|n| m.card_named(n));
        // On a small map the pointer frames a card rather than hovering it (`view.rs` `mouse_move`): so does the shot.
        if m.small() {
            m.framed = m.hover.take();
        }
        if let Some(spec) = &s.map {
            m.stage(spec, window, cx);
        }
        cx.notify();
    });
    if let Some(q) = &s.find {
        root.map.update(cx, |m, cx| {
            m.open_search(window, cx);
            if let Some(input) = m.search.clone() {
                input.update(cx, |i, cx| i.set_value(q.clone(), window, cx));
            }
            m.hits = m.layout.search(q).into_iter().take(8).collect();
        });
    }
}

/// The page inside as the shot asks: its tab (a console's order and filter), then the logs' level, filter and find
/// mode.
fn inside(root: &mut Root, window: &mut gpui::Window, cx: &mut gpui::Context<Root>, s: &Shot) {
    if let (Some(v), Some(tab)) = (root.inside_instance(), &s.tab) {
        v.update(cx, |v, cx| v.set_tab(tab, window, cx));
        // A console's focused table ordered (`--sort N`, `N:down`) and filtered (`--filter`).
        if let Some(c) = v.read(cx).console_tab() {
            c.update(cx, |c, cx| {
                let Some(id) = c.focused_table() else {
                    return;
                };
                if let Some(sort) = &s.sort {
                    let (col, down) = sort.split_once(':').unwrap_or((sort, ""));
                    if let Ok(col) = col.parse::<usize>() {
                        c.sort(&id, col, cx);
                        if down == "down" {
                            c.sort(&id, col, cx);
                        }
                    }
                }
                if let Some(words) = &s.filter {
                    c.filter_words(words, window, cx);
                }
            });
        }
    }
    let Some(l) = root.inside_logs(cx) else {
        return;
    };
    l.update(cx, |l, cx| {
        l.stage(s.level, s.filter.as_deref(), s.find_mode, window, cx)
    });
}

/// `--at 0,N` on a log (an instance's, All logs, a container's Logs tab): line N at the top, the end out of view.
fn logs_at(root: &mut Root, cx: &mut gpui::Context<Root>, s: &Shot) {
    let Some((_, y)) = s.at else { return };
    let row = y.max(0.) as usize;
    if let Some(l) = root.inside_logs(cx) {
        l.update(cx, |l, cx| {
            l.follow = false;
            l.scroll
                .scroll_to_item_strict(row, gpui::ScrollStrategy::Top);
            cx.notify();
        });
    }
    if s.screen == Screen::Containers {
        root.containers.update(cx, |c, cx| {
            c.logs.list.scroll_to(gpui::ListOffset {
                item_ix: row,
                offset_in_item: px(0.),
            });
            cx.notify();
        });
    }
}

/// The Containers tab at the page the shot names: `--tab images|volumes|engine`, or a container's page
/// (`--select NAME`) at `--tab overview|logs|files|shell|inspect`.
fn containers_stage(
    root: &mut Root,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<Root>,
    s: &Shot,
) {
    use doze_desk::containers::Pane;
    root.go(Page::Containers, window, cx);
    let tab = s.tab.as_deref().unwrap_or("");
    root.containers.update(cx, |c, cx| match &s.select {
        Some(name) => {
            c.open(
                name,
                crate::containers::PageTab::parse(tab).unwrap_or_default(),
                cx,
            );
            // The Files tab at a folder (`--find /etc/`) or with a file previewed (`--find /etc/hosts`).
            if let Some(path) = s.find.as_deref() {
                c.files_shot(path, cx);
            }
        }
        None => {
            let pane = Pane::ALL
                .into_iter()
                .find(|p| p.title().eq_ignore_ascii_case(tab))
                .unwrap_or(Pane::Containers);
            c.show(pane, cx);
            // The list's Filter typed (`--filter`), and the row the keys are on (`--hover NAME`).
            c.stage_list(s.filter.as_deref(), s.hover.as_deref(), window, cx);
        }
    });
}
