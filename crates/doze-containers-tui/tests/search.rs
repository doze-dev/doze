//! The one search (`^k`): any container, image, volume or screen by its name, under a heading for its kind, and
//! any action by what it is called; Enter goes there or does it.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
mod support;

use doze_containers_tui::{Cmd, Key, Msg, Screen};
use doze_containers_view::top::details::Pane;
use support::*;

/// The five containers with board 8's images and board 9's volumes, the search open.
fn searching() -> Run {
    let mut run = Run::opened(awake(), world());
    run.stock(shelf());
    run.send(Msg::Key(Key::Jump));
    run
}

fn typed(run: &mut Run, text: &str) {
    for c in text.chars() {
        run.send(Msg::Key(Key::Char(c)));
    }
}

/// A hundred and fifty containers, images and volumes each, every one with `svc` in its name.
fn hundreds() -> Run {
    let many: Vec<_> = (0..150)
        .map(|n| {
            container(
                &format!("svc-{n:03}"),
                "running",
                &[],
                serde_json::json!({}),
            )
        })
        .collect();
    let mut run = Run::opened(awake(), many);
    let mut stock = shelf();
    let (image, volume) = (stock.images[0].clone(), stock.volumes[1].clone());
    stock.images = (0..150)
        .map(|n| {
            let mut i = image.clone();
            i.digest = format!("sha256:{n:064}").parse().unwrap();
            i.references = vec![format!("registry.example.com/team/svc-{n:03}:latest")];
            i
        })
        .collect();
    stock.volumes = (0..150)
        .map(|n| {
            let mut v = volume.clone();
            v.name = format!("svc-data-{n:03}");
            v
        })
        .collect();
    run.stock(stock);
    run.send(Msg::Key(Key::Jump));
    run
}

#[test]
fn nothing_typed_offers_the_selected_ones_actions_first_and_the_safe_ones_before_the_rest() {
    let run = searching();
    run.assert_screen(
        80,
        "
 dzc   ● awake 41m · VM 1.1 GB                                            0.1.0
 3 a╭─ Find anything ──────────────────────────────────────────────────────╮
    │ › ▏ a container, stack, image, volume, screen or action              │
    │ ──────────────────────────────────────────────────────────────────── │
 sho│ Actions                                                              │
   ●│   Connect to shop-api-1                              its address · ⏎ │
   ·│   Logs of shop-api-1                       reading wakes nothing · l │
   ●│   Shell in shop-api-1                                              s │
 on │   Details of shop-api-1                                            d │
   ✗│   Files of shop-api-1                    looking wakes nothing · d f │
   ●│   Environment of shop-api-1         secrets hidden until asked · d e │
    │   Inspect shop-api-1                       everything, as JSON · d i │
    │   Copy the address of shop-api-1                                   c │
    │   Copy how to connect to shop-api-1                                C │
    │   Sleep shop-api-1                         a connection wakes it · z │
    │   Stop shop-api-1                         nothing wakes it after · x │
    │   Restart shop-api-1                                               R │
    │   Sleep the engine                         asks while containers run │
    │   Keep the engine warm: off           after its last container stops │
    │   Keep the engine warm: 5 min         after its last container stops │
    ╰─ ↓ 11 more ──────────────────────────────────────────────────────────╯


 ⏎ how to connect  l logs  s shell  d details  z sleep  x stop  ? keys  q quit",
    );
}

#[test]
fn a_name_finds_every_kind_under_its_heading_in_a_wide_window() {
    let mut run = searching();
    typed(&mut run, "shop");
    run.assert_screen(
        120,
        "
 dzc   ● awake 41m · VM 1.1 GB                                                                                    0.1.0
 3 awake · 1 asleep · 1 failed     disk 14 GB (5.7 GB reclaimable)

 ╭────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╮
 │ 64 MB given back by 1 sleeping container                                                                           │
 │ ░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░ │
 ╰──────────────────────╭─ Find anything ─────────────────────────────────────────── 39 found ─╮──────────────────────╯
 ╭─ Containers ─────────│ › shop▏                                                              │──────── ● awake 41m ─╮
 │ shop · compose       │ ──────────────────────────────────────────────────────────────────── │reated 1 day ago      │
 │ ● shop-api-1         │ Stacks                                                               │                      │
 │   acme/api:1 · api.sh│   shop                                        compose · 2 of 3 awake │                      │
 │                      │ Containers                                                           │                      │
 │ · shop-db-1          │   shop-api-1                                                   awake │                      │
 │   postgres:17 · db.sh│   shop-web-1                                                   awake │0                     │
 │                      │   shop-db-1                                                   asleep │                      │
 │ ● shop-web-1         │ Volumes                                                              │                      │
 │   node:22-alpine · we│   shop_pgdata                                                 2.0 GB │                      │
 │                      │ Actions                                                              │ze:8080               │
 │ on their own         │   Connect to shop-api-1                              its address · ⏎ │· this Mac's port →   │
 │ ✗ build-tmp          │   Logs of shop-api-1                       reading wakes nothing · l │                      │
 │   nginx              │   Shell in shop-api-1                                              s │l                     │
 │                      │   Details of shop-api-1                                            d │s> gives it a rule    │
 │ ● happy_kare         │   Files of shop-api-1                    looking wakes nothing · d f │                      │
 │   nginx · localhost:8│   Environment of shop-api-1         secrets hidden until asked · d e │64 · 192 MB           │
 │                      │   Inspect shop-api-1                       everything, as JSON · d i │                      │
 │                      ╰─ ↓ 27 more ──────────────────────────────────────────────────────────╯                      │
 │                                                     │ │                                                            │
 │                                                     │ │                                                            │
 │                                                     │ │                                                            │
 │                                                     │ │                                                            │
 │                                                     │ │                                                            │
 │                                                     │ │                                                            │
 │                                                     │ │                                                            │
 │                                                     │ │                                                            │
 │                                                     │ │                                                            │
 │                                                     │ │                                                            │
 │                                                     │ │                                                            │
 ╰─────────────────────────────────────────────────────╯ ╰────────────────────────────────────────────────────────────╯

 ⏎ how to connect  l logs  s shell  d details  z sleep  x stop  / filter  : go to  ^k find anything  ? keys  q quit",
    );
}

#[test]
fn a_name_finds_every_kind_in_a_window_of_eighty_columns() {
    let mut run = searching();
    typed(&mut run, "pg");
    run.assert_screen(
        80,
        "
 dzc   ● awake 41m · VM 1.1 GB                                            0.1.0
 3 awake · 1 asleep · 1 failed     disk 14 GB (5.7 GB reclaimable)

     NAME           STATE       MEM       ADDRESS
 shop · compose
   ●╭─ Find anything ──────────────────────────────────────────── 2 found ─╮
   ·│ › pg▏                                                                │
   ●│ ──────────────────────────────────────────────────────────────────── │
 on │ Volumes                                                              │
   ✗│   old_pgdata                                                  614 MB │
   ●│   shop_pgdata                                                 2.0 GB │
    ╰──────────────────────────────────────────────────────────────────────╯











 ⏎ how to connect  l logs  s shell  d details  z sleep  x stop  ? keys  q quit",
    );
}

#[test]
fn a_narrow_window_cuts_a_long_name_at_its_middle_and_never_wraps_it() {
    let mut all = world();
    all.push(container(
        "zz-payments-reconciliation-nightly-settlement-service-replica-02",
        "running",
        &[],
        serde_json::json!({}),
    ));
    let mut run = Run::opened(awake(), all);
    let mut stock = shelf();
    stock.images[0].references = vec![
        "registry.internal.example.com/platform/payments/reconciliation-worker:2026.12.1".into(),
    ];
    stock.volumes[1].name = "payments-reconciliation-nightly-settlement-ledger-data".into();
    run.stock(stock);
    run.send(Msg::Key(Key::Jump));
    typed(&mut run, "recon");
    run.assert_screen(
        40,
        "
 d╭─ Find anything ─────── 11 found ─╮0
 4│ › recon▏                         │
  │ ──────────────────────────────── │
  │ Containers                       │
 s│   zz-payments-re…ce-replica-02   │
  │ Images                           │
  │   registry.inter…ker:2026.12.1   │
  │ Volumes                          │
 o│   payments-recon…t-ledger-data   │
  │ Actions                          │
  │   Logs of zz-pay…ce-replica-02   │
  ╰─ ↓ 7 more ───────────────────────╯

 ⏎ how to connect  ? keys  q quit",
    );
}

#[test]
fn enter_on_a_container_opens_it_whatever_was_selected_or_filtered() {
    let mut run = Run::opened(awake(), world());
    run.stock(shelf());
    // A filter hides it, and another one is selected.
    run.keys("/api\n");
    run.send(Msg::Key(Key::Jump));
    typed(&mut run, "KARE");
    run.keys("\n");
    assert_eq!(run.model.palette, None);
    assert_eq!(
        run.model.screen,
        Screen::Details {
            id: id("happy_kare"),
            pane: Pane::Facts,
            down: 0
        }
    );
    assert_eq!(run.model.selected, Some(id("happy_kare")));
    assert_eq!(run.asked, [], "going to it asks the engine for nothing");
    // Back is its row in the list, in sight.
    run.keys("\x1b");
    assert_eq!(run.model.screen, Screen::Containers);
    assert!(run.model.shown().contains(&id("happy_kare")));
}

#[test]
fn enter_on_an_image_or_a_volume_goes_to_it_in_its_table() {
    let mut run = searching();
    typed(&mut run, "billing");
    run.keys("\n");
    assert_eq!(run.model.screen, Screen::Images);
    let images = run.model.image_lines();
    assert_eq!(images[run.model.shelf.row].name, "legacy/billing:4");
    assert_ne!(run.model.shelf.row, 0, "not merely the first row");
    // The unnamed volume, found by the start of its name as it is shown.
    run.send(Msg::Key(Key::Jump));
    typed(&mut run, "a81f");
    run.keys("\n");
    assert_eq!(run.model.screen, Screen::Volumes);
    let volumes = run.model.volume_lines();
    assert!(volumes[run.model.shelf.row].full.starts_with("a81f"));
    // And it stays on it when the table changes under it.
    let mut fewer = shelf();
    fewer.volumes.remove(1);
    run.stock(fewer);
    let volumes = run.model.volume_lines();
    assert!(volumes[run.model.shelf.row].full.starts_with("a81f"));
    assert_eq!(run.asked, []);
}

#[test]
fn a_screen_is_found_by_its_name_from_anywhere() {
    let mut run = searching();
    typed(&mut run, "sett");
    assert!(run.text(80, 24).contains("Screens"));
    run.keys("\n");
    assert_eq!(run.model.screen, Screen::Settings);
    run.send(Msg::Key(Key::Jump));
    typed(&mut run, "containers");
    run.keys("\n");
    assert_eq!(run.model.screen, Screen::Containers);
}

/// Two names that match as well as each other: the one that runs comes before the one that exited, whichever the
/// engine lists first, among the names and among the actions.
#[test]
fn of_equal_matches_the_live_one_comes_first() {
    let mut all = vec![container("job-old", "exited", &[], serde_json::json!({}))];
    all.push(container("job-new", "running", &[], serde_json::json!({})));
    all.extend(world());
    let mut run = Run::opened(awake(), all);
    run.send(Msg::Key(Key::Jump));
    typed(&mut run, "job");
    let screen = run.text(80, 30);
    let at = |words: &str| {
        screen
            .find(words)
            .unwrap_or_else(|| panic!("{words}: {screen}"))
    };
    assert!(at("  job-new  ") < at("  job-old  "), "{screen}");
    assert!(at("Logs of job-new") < at("Logs of job-old"), "{screen}");
}

#[test]
fn a_name_comes_before_the_actions_on_it_and_a_beginning_before_a_middle() {
    let mut all = world();
    all.push(container("cobweb", "running", &[], serde_json::json!({})));
    all.push(container("web", "running", &[], serde_json::json!({})));
    let mut run = Run::opened(awake(), all);
    run.send(Msg::Key(Key::Jump));
    typed(&mut run, "Web");
    let screen = run.text(80, 30);
    let at = |words: &str| {
        screen
            .find(words)
            .unwrap_or_else(|| panic!("{words}: {screen}"))
    };
    // The name that begins with it, then a word of a name that does, then a name that only holds it.
    assert!(at("  web  ") < at("  shop-web-1  "), "{screen}");
    assert!(at("  shop-web-1  ") < at("  cobweb  "), "{screen}");
    assert!(at("  cobweb  ") < at("Actions"), "{screen}");
    // The actions on the one named whole come first.
    assert!(at("Actions") < at("Logs of web"), "{screen}");
    assert!(at("Logs of web") < at("Logs of cobweb"), "{screen}");
    // Enter goes to the best match; it does nothing to it.
    run.keys("\n");
    assert!(matches!(&run.model.screen, Screen::Details { id: on, .. } if *on == id("web")));
    assert_eq!(run.asked, []);
}

#[test]
fn an_action_is_still_found_by_its_words_and_asks_as_its_key_does() {
    let mut run = searching();
    typed(&mut run, "sleep web");
    let screen = run.text(80, 24);
    assert!(
        screen.contains("Actions") && !screen.contains("Containers\n"),
        "{screen}"
    );
    run.keys("\n");
    assert_eq!(run.asked, [Cmd::Sleep(id("shop-web-1"))]);
}

#[test]
fn nothing_found_is_said_at_every_size() {
    let mut run = searching();
    typed(&mut run, "no such thing");
    for (width, height) in [(120, 40), (80, 24), (40, 12)] {
        let screen = run.text(width, height);
        assert!(screen.contains("nothing is called that"), "{screen}");
        assert!(!screen.contains("found"), "{screen}");
    }
    // Enter on nothing does nothing, and the box stays for what is typed next.
    run.keys("\n");
    assert!(run.model.palette.is_some());
    assert_eq!(run.asked, []);
}

#[test]
fn hundreds_found_scroll_and_say_how_many_are_out_of_sight() {
    let mut run = hundreds();
    typed(&mut run, "svc");
    run.assert_screen(
        80,
        "
 dzc   ● awake 41m · VM 1.1 GB                                            0.1.0
 150╭─ Find anything ───────────────────────────────────────── 1650 found ─╮
    │ › svc▏                                                               │
    │ ──────────────────────────────────────────────────────────────────── │
 on │ Containers                                                           │
   ●│   svc-000                                                      awake │
   ●│   svc-001                                                      awake │
   ●│   svc-002                                                      awake │
   ●│   svc-003                                                      awake │
   ●│   svc-004                                                      awake │
   ●│   svc-005                                                      awake │
   ●│   svc-006                                                      awake │
   ●│   svc-007                                                      awake │
   ●│   svc-008                                                      awake │
   ●│   svc-009                                                      awake │
   ●│   svc-010                                                      awake │
   ●│   svc-011                                                      awake │
   ●│   svc-012                                                      awake │
   ●│   svc-013                                                      awake │
   ●│   svc-014                                                      awake │
   ●╰─ ↓ 1635 more ────────────────────────────────────────────────────────╯
   ● svc-016        awake       -      -         -            41m
   ↓ 133 more
 l logs  s shell  d details  x stop  / filter  : go to  ? keys  q quit",
    );
    // A page down, then to the end: what is above is counted too, and the last one is in sight.
    run.send(Msg::Key(Key::PageDown));
    let paged = run.text(80, 24);
    assert!(paged.contains("svc-010"), "{paged}");
    for _ in 0..170 {
        run.send(Msg::Key(Key::PageDown));
    }
    let end = run.text(80, 24);
    let edge = end.lines().find(|l| l.contains('╰')).unwrap();
    assert!(edge.contains("↑ 1634 more") && !edge.contains('↓'), "{end}");
    assert!(end.contains("Restart svc-149"), "{end}");
    // A page up from the first row stays on it.
    let mut top = hundreds();
    typed(&mut top, "svc");
    top.send(Msg::Key(Key::PageUp));
    assert!(top.text(80, 24).contains("svc-000"));
}

#[test]
fn two_kinds_of_one_name_are_two_rows_and_each_keeps_its_own_highlight() {
    let mut all = world();
    all.push(container("cache", "running", &[], serde_json::json!({})));
    let mut run = Run::opened(awake(), all);
    run.stock(shelf());
    run.send(Msg::Key(Key::Jump));
    typed(&mut run, "cache");
    run.send(Msg::Key(Key::Down));
    // The volume of that name, not the container above it.
    run.keys("\n");
    assert_eq!(run.model.screen, Screen::Volumes);
    let volumes = run.model.volume_lines();
    assert_eq!(volumes[run.model.shelf.row].full, "cache");
}

fn numbered_id(name: &str) -> String {
    id(&format!("{name}x"))
}

/// `c1`, `c2`, `c10`, `c11`, `c12` and `c19`, the newest first as the engine lists them, the search open.
fn numbered() -> Run {
    let names = ["c19", "c12", "c11", "c10", "c2", "c1"];
    // An id made of `c1` and zeros would be that of `c10` too.
    let all = names.map(|n| {
        let own = serde_json::json!({"id": numbered_id(n)});
        container(n, "running", &[], own)
    });
    let mut run = Run::opened(awake(), all.into());
    run.model.selected = Some(numbered_id("c19"));
    run.model.size = Some((80, 24));
    run.send(Msg::Key(Key::Jump));
    run
}

/// The names in a row's words, top to bottom.
fn rows_with(screen: &str, before: &str) -> Vec<String> {
    let of = |l: &str| {
        Some(
            l.split_once(before)?
                .1
                .split_whitespace()
                .next()?
                .to_owned(),
        )
    };
    screen.lines().filter_map(of).collect()
}

#[test]
fn a_name_typed_whole_comes_first_and_the_rest_as_people_count() {
    for (w, h) in [(60, 20), (80, 24), (120, 40)] {
        let mut run = numbered();
        typed(&mut run, "stop c1");
        let screen = run.text(w, h);
        assert_eq!(
            rows_with(&screen, "│   Stop "),
            ["c1", "c19", "c10", "c11", "c12"],
            "{screen}"
        );
        run.keys("\n");
        assert_eq!(run.asked, [Cmd::Stop(numbered_id("c1"))]);
        // The names alone, too.
        let mut run = numbered();
        typed(&mut run, "c1");
        let screen = run.text(w, h);
        let names = rows_with(&screen, "│   c");
        assert_eq!(names, ["1", "10", "11", "12", "19"], "{screen}");
    }
}

/// `stop c` fits six of them: the first one found is not taken for the one that was meant.
#[test]
fn enter_asks_before_it_ends_the_first_of_several() {
    let mut run = numbered();
    typed(&mut run, "stop c");
    run.keys("\n");
    assert_eq!(run.asked, []);
    let screen = run.text(80, 24);
    assert!(screen.contains(" Stop c19?\n   y yes    n no"), "{screen}");
    run.keys("n");
    assert_eq!((run.asked.len(), run.model.ask.is_none()), (0, true));
    // Asked and answered, it is done to the one named, whatever is selected by then.
    run.send(Msg::Key(Key::Jump));
    typed(&mut run, "restart c");
    run.keys("\n");
    run.model.selected = Some(numbered_id("c2"));
    run.keys("y");
    let [Cmd::Restart { id: on, .. }] = run.asked.as_slice() else {
        panic!("{:?}", run.asked);
    };
    assert_eq!(*on, numbered_id("c19"));
    // Moved to, it was chosen: nothing is asked.
    let mut run = numbered();
    typed(&mut run, "stop c");
    run.send(Msg::Key(Key::Down));
    run.keys("\n");
    assert_eq!(run.asked, [Cmd::Stop(numbered_id("c1"))]);
}

/// A name cut in its row, or a window too small for the box, does not say what would be stopped.
#[test]
fn enter_asks_with_the_whole_name_when_its_row_was_cut() {
    let long = "zz-payments-reconciliation-nightly-settlement-service-replica-02";
    let short = "payments-reconciliation-replica-02";
    let cases = [
        (long, (120, 40), true),
        (long, (40, 12), true),
        (long, (24, 8), true),
        (short, (80, 24), false),
        (short, (60, 20), false),
        (short, (40, 12), true),
    ];
    for (long, size, asks) in cases {
        let one = container(long, "running", &[], serde_json::json!({}));
        let mut run = Run::opened(awake(), vec![one.clone()]);
        run.model.size = Some((120, 40));
        run.send(Msg::Key(Key::Jump));
        run.model.size = Some(size);
        typed(&mut run, "stop recon");
        // The panel beside the list reads its last lines, which is not of interest here.
        run.asked.clear();
        run.keys("\n");
        assert_eq!(run.model.ask.is_some(), asks, "{size:?}");
        if asks {
            assert_eq!(run.asked, []);
            // Wrapped where the window is narrow, and all of it there.
            let said = run.text(size.0, size.1).replace([' ', '\n'], "");
            assert!(said.contains(&format!("Stop{long}?")), "{said}");
            run.keys("y");
        }
        assert_eq!(run.asked, [Cmd::Stop(id(long))]);
    }
}
