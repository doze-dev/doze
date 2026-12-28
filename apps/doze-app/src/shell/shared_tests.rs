//! The containers several stacks share, in the window, against the fixture daemons of `--fixture shared`: market, shop
//! and doze's own daemon for the shared ones. That daemon is no stack anywhere; Enter on a shared one opens its page in
//! Containers; no stack's own page sleeps one; and each question's yes asks the one daemon it concerns.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::time::{Duration, Instant};

use doze_control::Verb;
use doze_desk::StackKey;
use doze_desk::act::StackAction;
use doze_desk::shared::SharedAct;
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::tests::{over, window_with};
use super::{Root, Screen};
use crate::containers::{PageTab, Shown};
use crate::source::Source;

fn until(
    vcx: &mut VisualTestContext,
    what: &str,
    mut ok: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let start = Instant::now();
    while !ok(vcx) {
        assert!(start.elapsed() < Duration::from_secs(10), "never: {what}");
        vcx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The window once all three daemons have been read.
fn opened(cx: &mut TestAppContext) -> (Source, Entity<Root>, &mut VisualTestContext) {
    opened_on(cx, "shared")
}

fn opened_on<'a>(
    cx: &'a mut TestAppContext,
    home: &str,
) -> (Source, Entity<Root>, &'a mut VisualTestContext) {
    let (src, root, vcx) = window_with(cx, home, Some("shared"));
    let hub = src.hub.clone();
    until(vcx, "shop and the shared ones", |_| {
        hub.stacks()
            .iter()
            .any(|s| s.name == "shop" && s.link.is_live())
            && hub.sharing().is_some_and(|s| !s.instances.is_empty())
    });
    vcx.simulate_resize(gpui::size(gpui::px(1280.), gpui::px(800.)));
    vcx.update(|_, cx| root.update(cx, |r, cx| r.refresh(cx)));
    vcx.run_until_parked();
    (src, root, vcx)
}

fn go(root: &Entity<Root>, vcx: &mut VisualTestContext, to: Screen) {
    vcx.update(|window, cx| root.update(cx, |r, cx| r.go(to, window, cx)));
    vcx.run_until_parked();
}

fn stack(src: &Source, name: &str) -> StackKey {
    src.hub
        .stacks()
        .into_iter()
        .find(|s| s.name == name)
        .unwrap()
        .key
}

/// The page of the shared container `name`, at Overview.
fn page(root: &Entity<Root>, vcx: &mut VisualTestContext, name: &str) {
    go(root, vcx, Screen::Containers);
    let key = doze_desk::shared::key(name);
    vcx.update(|_, cx| {
        let c = root.read(cx).containers.clone();
        c.update(cx, |c, cx| c.open(&key, PageTab::Overview, cx));
    });
    vcx.run_until_parked();
}

fn title(root: &Entity<Root>, vcx: &mut VisualTestContext) -> String {
    vcx.update(|_, cx| {
        root.read(cx)
            .dialog()
            .unwrap()
            .read(cx)
            .ask
            .dialog
            .title
            .clone()
    })
}

fn type_in(root: &Entity<Root>, vcx: &mut VisualTestContext, text: &str) {
    vcx.update(|window, cx| {
        let d = root.read(cx).dialog().unwrap();
        d.update(cx, |d, cx| d.type_in(text, window, cx));
    });
    vcx.run_until_parked();
}

#[gpui::test]
fn dozes_own_daemon_is_no_stack_and_its_containers_count_once(cx: &mut TestAppContext) {
    let (src, root, vcx) = opened(cx);
    let names: Vec<String> = src.hub.stacks().into_iter().map(|s| s.name).collect();
    assert!(!names.iter().any(|n| n == "shared"), "{names:?}");
    go(&root, vcx, Screen::Library);
    vcx.update(|_, cx| {
        let r = root.read(cx);
        assert!(r.tabs.iter().all(|t| t.name != "shared"));
        let l = r.library.read(cx);
        assert!(l.pulse.cards.iter().all(|c| c.name != "shared"));
        assert_eq!(
            l.pulse.tiles.running.note,
            "shared containers are counted once"
        );
        assert_eq!(l.pulse.tiles.containers.shared, "5 shared by 3 stacks");
    });
}

#[gpui::test]
fn opening_a_shared_one_from_its_stack_opens_it_in_containers(cx: &mut TestAppContext) {
    let (src, root, vcx) = opened(cx);
    go(
        &root,
        vcx,
        Screen::Instance(stack(&src, "market"), "postgres".into()),
    );
    vcx.update(|_, cx| {
        let r = root.read(cx);
        assert_eq!(r.screen, Screen::Containers);
        let Shown::Shared(x) = &r.containers.read(cx).shown else {
            panic!("not its page");
        };
        let used: Vec<&str> = x.page.used.iter().map(|u| u.stack.as_str()).collect();
        assert_eq!(
            (x.page.name.as_str(), used),
            ("postgres-18", vec!["market", "shop"])
        );
        assert_eq!(x.activity.len(), 2, "its wakes and sleeps alone");
    });
    // Esc goes up to the list, on its row.
    vcx.simulate_keystrokes("escape");
    vcx.update(|_, cx| {
        let c = root.read(cx).containers.read(cx);
        assert!(matches!(&c.shown, Shown::List(p) if p.groups[0].title == "Shared"));
        assert_eq!(c.selected.as_deref(), Some("shared:postgres-18"));
    });
}

/// Two of one image have a page each; one that no stack uses says so, and is deleted there.
#[gpui::test]
fn each_has_its_own_page_and_an_unused_one_is_deleted_there(cx: &mut TestAppContext) {
    let (src, root, vcx) = opened(cx);
    for (name, image, stacks) in [
        ("postgres-18", "postgres:18", 2),
        ("analytics", "postgres:18", 2),
        ("mysql-8", "mysql:8", 0),
    ] {
        page(&root, vcx, name);
        vcx.update(|_, cx| {
            let Shown::Shared(x) = root.read(cx).containers.read(cx).shown.clone() else {
                panic!("not its page");
            };
            let p = &x.page;
            assert_eq!(
                (p.name.as_str(), p.image.as_str(), p.used.len()),
                (name, image, stacks)
            );
            assert_eq!(p.menu.contains(&SharedAct::Delete), stacks == 0, "{name}");
        });
    }
    vcx.update(|_, cx| {
        let c = root.read(cx).containers.clone();
        c.update(cx, |c, cx| {
            c.shared_press("shared:mysql-8", SharedAct::Delete, cx);
        });
    });
    until(vcx, "the question", |vcx| over(&root, vcx) == "dialog");
    type_in(&root, vcx, "mysql-8");
    vcx.simulate_keystrokes("enter");
    until(vcx, "it was deleted", |_| {
        src.asked_of_shared() == ["remove mysql-8: shared.mysql-8, shared.mysql-8.data"]
    });
    until(vcx, "the list, without it", |vcx| {
        vcx.update(|_, cx| {
            let c = root.read(cx).containers.read(cx);
            matches!(&c.shown, Shown::List(p) if p.groups[0].rows.iter().all(|r| r.name != "mysql-8"))
        })
    });
}

/// wiki's folder is there without its doze.hcl: letting go of it is a question of its own, and Delete the next one.
#[gpui::test]
fn one_whose_only_user_has_no_doze_hcl_is_deleted_after_two_questions(cx: &mut TestAppContext) {
    let (src, root, vcx) = opened_on(cx, "shared-nofile");
    let press = |vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| {
            let c = root.read(cx).containers.clone();
            c.update(cx, |c, cx| {
                c.shared_press("shared:mysql-8", SharedAct::Delete, cx);
            });
        });
        vcx.run_until_parked();
    };
    page(&root, vcx, "mysql-8");
    press(vcx);
    let asks = "delete mysql-8 · wiki still counts as using it";
    assert_eq!(title(&root, vcx), asks);
    // Cancel is highlighted: Enter lets go of nothing.
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    assert_eq!(over(&root, vcx), "");
    press(vcx);
    vcx.simulate_keystrokes("left enter");
    until(vcx, "what goes with it", |vcx| {
        over(&root, vcx) == "dialog" && title(&root, vcx) == "delete mysql-8 · it lets go of wiki"
    });
    assert!(src.asked_of_shared().is_empty());
    type_in(&root, vcx, "mysql-8");
    vcx.simulate_keystrokes("enter");
    until(vcx, "it was deleted, and wiki let go", |_| {
        src.asked_of_shared()
            == ["remove mysql-8: shared.mysql-8, shared.mysql-8.data, without wiki"]
    });
}

/// The stack's switch and its ⋯ are in the window in every view, at the least width there is and just under one line's,
/// however long the stack's name is.
#[gpui::test]
fn every_views_head_keeps_its_menu_in_the_window(cx: &mut TestAppContext) {
    use crate::overview::View;
    let (src, root, vcx) = window_with(cx, "shared-long", Some("shared"));
    let name = crate::fixture::LONG;
    until(vcx, "the stack with the long name", |_| {
        src.hub
            .stacks()
            .iter()
            .any(|s| s.name == name && s.link.is_live())
    });
    go(&root, vcx, Screen::Stack(stack(&src, name)));
    for width in [760., 900., 1039., 1040., 1280.] {
        vcx.simulate_resize(gpui::size(gpui::px(width), gpui::px(800.)));
        for view in [View::Tiles, View::List, View::Map, View::Grid, View::Setup] {
            vcx.update(|_, cx| {
                let o = root.read(cx).overview.clone();
                o.update(cx, |o, cx| o.set_view(view, cx));
            });
            vcx.run_until_parked();
            let more = vcx.debug_bounds("stack-more").unwrap();
            assert!(
                more.right() <= gpui::px(width - 28. + 0.5),
                "{view:?} at {width}: {more:?}"
            );
        }
    }
}

/// An app that was given a name which leads nowhere now says so as `doze status` does: beside its state, on its page and in
/// Needs you.
#[gpui::test]
fn a_name_that_is_gone_is_said_where_status_says_it(cx: &mut TestAppContext) {
    let (src, root, vcx) = window_with(cx, "shared-names", Some("shared"));
    let shop = stack(&src, "shop");
    let said = "it was given db.shop.doze, and .doze names lead nowhere on this machine now: doze up gives it a port instead";
    until(vcx, "shop's daemon", |_| {
        src.hub.stack(&shop).is_some_and(|s| s.link.is_live())
    });
    let st = src.hub.stack(&shop).unwrap();
    let snap = st.words();
    let api = snap.find("api").unwrap();
    let now = src.hub.now();
    assert!(
        doze_display::because(api, &snap, now).contains(said),
        "{}",
        doze_display::because(api, &snap, now)
    );
    until(vcx, "it is in Needs you", |vcx| {
        vcx.update(|_, cx| {
            let items = &root.read(cx).attn.list.items;
            items
                .iter()
                .any(|i| i.instance == "api" && i.title.ends_with(said))
        })
    });
}

#[gpui::test]
fn no_stacks_page_sleeps_a_shared_one(cx: &mut TestAppContext) {
    let (src, root, vcx) = opened(cx);
    let market = stack(&src, "market");
    let acts = vcx.update(|_, cx| root.read(cx).acts.clone());
    for verb in [
        Verb::Sleep,
        Verb::Wake,
        Verb::Restart,
        Verb::Off,
        Verb::Reset,
    ] {
        vcx.update(|_, cx| acts.update(cx, |a, cx| a.verb(&market, "postgres", verb, cx)));
        vcx.run_until_parked();
        assert_eq!(over(&root, vcx), "", "{verb:?} asks nothing");
    }
    std::thread::sleep(Duration::from_millis(200));
    assert!(src.verbs().is_empty(), "{:?}", src.verbs());
    assert!(src.asked_of_shared().is_empty());
}

#[gpui::test]
fn sleep_from_its_page_asks_while_it_is_in_use_then_asks_its_daemon(cx: &mut TestAppContext) {
    let (src, root, vcx) = opened(cx);
    page(&root, vcx, "postgres-18");
    vcx.simulate_keystrokes("z");
    vcx.run_until_parked();
    assert_eq!(title(&root, vcx), "sleep postgres-18 · it is in use");
    assert!(src.asked_of_shared().is_empty());
    // Cancel is highlighted; the way to yes is one step.
    vcx.simulate_keystrokes("left enter");
    until(vcx, "its daemon slept it", |_| {
        src.asked_of_shared() == ["sleep postgres-18"]
    });
    assert!(src.verbs().is_empty(), "no stack is asked");
}

#[gpui::test]
fn everybodys_reset_needs_the_name_typed(cx: &mut TestAppContext) {
    let (src, root, vcx) = opened(cx);
    page(&root, vcx, "postgres-18");
    vcx.update(|_, cx| {
        let c = root.read(cx).containers.clone();
        c.update(cx, |c, cx| {
            c.shared_press("shared:postgres-18", SharedAct::Reset, cx)
        });
    });
    until(vcx, "the question", |vcx| over(&root, vcx) == "dialog");
    assert_eq!(
        title(&root, vcx),
        "reset postgres-18 · this deletes the data of 2 stacks"
    );
    type_in(&root, vcx, "postgres-18");
    vcx.simulate_keystrokes("enter");
    until(vcx, "its daemon reset it", |_| {
        src.asked_of_shared() == ["reset postgres-18: shared.postgres-18, shared.postgres-18.data"]
    });
}

#[gpui::test]
fn a_restart_that_leaves_data_behind_asks_first(cx: &mut TestAppContext) {
    let (src, root, vcx) = opened(cx);
    let shop = stack(&src, "shop");
    let acts = vcx.update(|_, cx| root.read(cx).acts.clone());
    vcx.update(|_, cx| acts.update(cx, |a, cx| a.stack(&shop, StackAction::Restart, cx)));
    until(vcx, "the question", |vcx| over(&root, vcx) == "dialog");
    assert_eq!(
        title(&root, vcx),
        "db is now shared · its data does not move"
    );
}

/// blog is stopped, so only its start can say that shop uses `analytics` with other settings: the refusal stays on
/// its page, the question comes over it, and its yes is the same start with the change allowed, as far as it was shown:
/// rac has joined since, so it is asked again. What a container of blog's own starts without is on its page then, once.
#[gpui::test]
fn a_start_refused_for_settings_asks_whether_to_change_it_for_all(cx: &mut TestAppContext) {
    let (src, root, vcx) = opened(cx);
    let blog = stack(&src, "blog");
    let acts = vcx.update(|_, cx| root.read(cx).acts.clone());
    vcx.update(|_, cx| acts.update(cx, |a, cx| a.stack(&blog, StackAction::UpLast, cx)));
    until(vcx, "the question", |vcx| over(&root, vcx) == "dialog");
    assert_eq!(
        title(&root, vcx),
        "shop uses analytics too · change it for both?"
    );
    let failed = |vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| acts.read(cx).failed.get(&blog).map(|f| f.problem.clone()))
    };
    let said = failed(vcx).unwrap();
    assert!(
        said.contains("POSTGRES_PASSWORD and volume \"data\" differ"),
        "{said}"
    );
    vcx.simulate_keystrokes("left enter");
    until(vcx, "it is asked again", |vcx| {
        over(&root, vcx) == "dialog"
            && title(&root, vcx) == "shop and rac use analytics too · change it for all 3?"
    });
    let without =
        |vcx: &mut VisualTestContext| vcx.update(|_, cx| acts.read(cx).without.get(&blog).cloned());
    assert_eq!(without(vcx), None);
    vcx.simulate_keystrokes("left enter");
    until(vcx, "it started", |vcx| {
        failed(vcx).is_none() && without(vcx).is_some()
    });
    assert_eq!(without(vcx).map(|w| w.len()), Some(1));
    let key = blog.dir().to_string_lossy().into_owned();
    until(vcx, "it is in Needs you", |vcx| {
        vcx.update(|_, cx| {
            let r = root.read(cx);
            let of = |i: &&doze_desk::attention::Item| i.key == key && i.kind == "without";
            r.attn.list.items.iter().filter(of).count() == 1
        })
    });
    vcx.update(|_, cx| acts.update(cx, |a, cx| a.dismiss_without(&blog, cx)));
    assert_eq!(without(vcx), None);
}

/// `-y` is in every command the app runs, so what doze refuses for the data it would leave behind is a person's to answer.
#[gpui::test]
fn a_start_that_would_leave_data_behind_asks_first(cx: &mut TestAppContext) {
    let (src, root, vcx) = opened(cx);
    let blog = stack(&src, "blog");
    let acts = vcx.update(|_, cx| root.read(cx).acts.clone());
    vcx.update(|_, cx| acts.update(cx, |a, cx| a.stack(&blog, StackAction::UpAll, cx)));
    until(vcx, "the question", |vcx| over(&root, vcx) == "dialog");
    assert_eq!(
        title(&root, vcx),
        "Starting blog is not without risk to its data · start anyway?"
    );
    let failed = |vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| acts.read(cx).failed.get(&blog).map(|f| f.problem.clone()))
    };
    assert_eq!(
        failed(vcx).as_deref(),
        Some("db moves to the shared container postgres-18.")
    );
    vcx.simulate_keystrokes("left enter");
    until(vcx, "it started", |vcx| failed(vcx).is_none());
}

/// Nobody runs the shared containers and no stack is up: the list and each page, tab by tab, come from the record, and
/// looking asks no daemon and no engine for anything (`Kept` would refuse, which the window would say).
#[gpui::test]
fn looking_at_shared_pages_starts_nothing(cx: &mut TestAppContext) {
    let (src, root, vcx) = window_with(cx, "shared-away", Some("shared"));
    go(&root, vcx, Screen::Containers);
    assert_eq!(src.hub.shared().len(), 5);
    for name in ["postgres-18", "rabbitmq-4"] {
        page(&root, vcx, name);
        for tab in [PageTab::Activity, PageTab::Logs, PageTab::Overview] {
            vcx.update(|_, cx| {
                let c = root.read(cx).containers.clone();
                c.update(cx, |c, cx| c.set_tab(tab, cx));
            });
            vcx.run_until_parked();
        }
        vcx.update(|_, cx| {
            let c = root.read(cx).containers.read(cx);
            assert!(matches!(&c.shown, Shown::Shared(x) if x.page.name == name));
            assert!(c.shared_acts.is_empty());
        });
    }
    assert!(src.hub.sharing().is_some_and(|s| !s.running));
}

/// Looking while their daemon runs sends it nothing but what every stack is followed with.
#[gpui::test]
fn looking_asks_their_daemon_for_no_act(cx: &mut TestAppContext) {
    let (src, root, vcx) = opened(cx);
    page(&root, vcx, "postgres-18");
    page(&root, vcx, "mysql-8");
    std::thread::sleep(Duration::from_millis(200));
    assert!(src.asked_of_shared().is_empty());
}

/// Each "From a script" line of a shared container's questions is one doze reads, and says what the button does: the
/// data goes with the delete, and a change is allowed for the same services.
#[test]
fn what_a_script_writes_is_what_the_button_does() {
    use clap::Parser as _;
    use doze_cli::cli::{Cli, Cmd};
    use doze_containers_cli::args::ContainersCmd;
    let read = |d: &doze_desk::act::Dialog| -> Vec<Cli> {
        let line = d
            .foot
            .last()
            .unwrap()
            .strip_prefix("From a script: ")
            .unwrap();
        line.split(" && ")
            .map(|run| Cli::try_parse_from(run.split(' ')).unwrap_or_else(|e| panic!("{run}: {e}")))
            .collect()
    };
    let one = doze_desk::shared::Shared {
        name: "mysql-8".into(),
        image: "mysql:8".into(),
        known: true,
        recorded: false,
        view: doze_control::InstanceView::default(),
        users: Vec::new(),
    };
    let plan = doze_display::Reset::default();
    let of = |d: &doze_desk::act::Dialog| {
        let [cli] = <[Cli; 1]>::try_from(read(d)).ok().unwrap();
        assert!(cli.global.yes);
        match cli.command {
            Some(Cmd::Containers(c)) => c.command.unwrap(),
            _ => panic!("not of the containers"),
        }
    };
    let ContainersCmd::Rm(rm) = of(&doze_desk::shared::delete_dialog(&one, &plan, &[])) else {
        panic!("not rm");
    };
    assert!(rm.volumes && !rm.force);
    assert_eq!(rm.names, ["mysql-8"]);
    let ContainersCmd::Reset(reset) = of(&doze_desk::shared::reset_dialog(&one, &plan)) else {
        panic!("not reset");
    };
    assert_eq!(reset.names, ["mysql-8"]);

    let st = doze_desk::StackView::new(StackKey::new("/tmp/shop"));
    let differs = [doze_desk::shared::Differs::default()];
    for (action, names) in [
        (StackAction::Restart, vec![]),
        (StackAction::Up(vec!["api".into()]), vec!["api"]),
    ] {
        let d = doze_desk::shared::differs_dialog(&st, &differs, &[], &action);
        let Some(Cmd::Up(up)) = read(&d).pop().unwrap().command else {
            panic!("not up");
        };
        assert!(up.change_shared);
        assert_eq!(up.services, names);
    }
}

/// blog's folder was moved, and its data is under the old one: the first button starts it with that.
#[gpui::test]
fn a_start_after_the_folder_was_moved_asks_which_data(cx: &mut TestAppContext) {
    let (src, root, vcx) = opened(cx);
    let blog = stack(&src, "blog");
    let acts = vcx.update(|_, cx| root.read(cx).acts.clone());
    let up = StackAction::Up(vec!["seed".into()]);
    vcx.update(|_, cx| acts.update(cx, |a, cx| a.stack(&blog, up, cx)));
    until(vcx, "the question", |vcx| over(&root, vcx) == "dialog");
    assert_eq!(
        title(&root, vcx),
        "blog was in another folder before · use the data it had there?"
    );
    let failed =
        |vcx: &mut VisualTestContext| vcx.update(|_, cx| acts.read(cx).failed.contains_key(&blog));
    assert!(failed(vcx));
    vcx.simulate_keystrokes("left left enter");
    until(vcx, "it started", |vcx| !failed(vcx));
}
