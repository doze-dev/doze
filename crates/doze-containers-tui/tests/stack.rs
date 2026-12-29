//! A Compose project or a doze stack on a screen of its own (⏎ on its heading in the list, or its name in the
//! search box): its services, its file and the log of all of them. Reading wakes nothing; what is done to all
//! members is what one container's keys do, member after member.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
mod support;

use doze_containers_client::control::{ContainerView, EventKind};
use doze_containers_tui::{Cmd, Key, Msg, Screen};
use doze_containers_view::Here;
use serde_json::json;
use support::group::*;
use support::*;

#[test]
fn a_heading_is_a_stop_in_the_list_and_says_what_enter_opens() {
    let mut run = Run::opened(awake(), shop());
    run.send(Msg::Stats(stats()));
    // The list opens on its first container; one step up is its group's heading.
    assert_eq!(run.model.on_group, None);
    run.keys("k");
    assert_eq!(run.model.on_group, Some(kind()));
    run.assert_screen(
        120,
        "
 dzc   ● awake 41m · VM 1.1 GB                                                                                    0.1.0
 3 awake · 1 asleep · 1 failed     memory 187 MB     disk 14 GB (5.7 GB reclaimable)

 ╭────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╮
 │ 64 MB given back by 1 sleeping container                                                             ● 187 MB held │
 │ ▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░ │
 ╰────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯
 ╭─ Containers ──────────────────────────────────── 5 ─╮ ╭─ shop ────────────────────────────────────── 2 of 3 awake ─╮
 │ shop · compose                                      │ │ A Compose project of 3 services.                           │
 │ ● shop-api-1                  awake           60 MB │ │ /Users/you/code/shop/compose.yaml                          │
 │   acme/api:1 · api.shop.containers.doze:8080    41m │ │                                                            │
 │                                                     │ │  ● api       awake        60 MB     api…:8080              │
 │ · shop-db-1                   asleep        [64 MB] │ │  · db        asleep       [64 MB]   db…:5432               │
 │   postgres:17 · db.shop.containers.doze:5432   2h5m │ │  ● web       awake        118 MB    web…                   │
 │                                                     │ │                                                            │
 │ ● shop-web-1                  awake          118 MB │ │ ⏎ opens it: its services, its file and their logs together │
 │   node:22-alpine · web.shop.containers.doze     41m │ │                                                            │
 │                                                     │ │                                                            │
 │ on their own                                        │ │                                                            │
 │ ✗ build-tmp                   exited (1)          - │ │                                                            │
 │   nginx                                          3h │ │                                                            │
 │                                                     │ │                                                            │
 │ ● happy_kare                  awake            9 MB │ │                                                            │
 │   nginx · localhost:8080                         2m │ │                                                            │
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
 │                                                     │ │                                                            │
 │                                                     │ │                                                            │
 ╰─────────────────────────────────────────────────────╯ ╰────────────────────────────────────────────────────────────╯

 ⏎ open shop  / filter  : go to  ^k find anything  ? keys  q quit",
    );
    run.assert_screen(
        80,
        "
 dzc   ● awake 41m · VM 1.1 GB                                            0.1.0
 3 awake · 1 asleep · 1 failed     memory 187 MB

     NAME           STATE       MEM       ADDRESS
 shop · compose
   ● shop-api-1     awake       60 MB     api.shop.containers.doze:8080
   · shop-db-1      asleep      [64 MB]   db.shop.containers.doze:5432
   ● shop-web-1     awake       118 MB    web.shop.containers.doze
 on their own
   ✗ build-tmp      exited (1)  -         -
   ● happy_kare     awake       9 MB      localhost:8080












 ⏎ open shop  / filter  : go to  ? keys  q quit",
    );
}

#[test]
fn a_key_for_a_container_does_nothing_on_a_heading_and_moving_goes_on_through_the_list() {
    let mut run = Run::opened(awake(), shop());
    run.keys("k");
    // A key that acts on a container says that none is selected, and does nothing.
    run.asked.clear();
    run.keys("x");
    assert!(run.asked.is_empty() && run.model.ask.is_none());
    assert!(
        run.text(80, 24)
            .contains("shop · compose is selected, not a container")
    );
    // Further up there is nothing; down goes through its containers to the ones on their own, which have no
    // heading to stop on.
    run.keys("kkj");
    assert_eq!(run.model.on_group, None);
    assert_eq!(run.model.selected, Some(id("shop-api-1")));
    run.keys("jjj");
    assert_eq!(run.model.selected, Some(id("build-tmp")));
    assert_eq!(run.model.on_group, None);
}

#[test]
fn enter_on_the_heading_opens_the_three_parts_and_wakes_nothing() {
    let mut run = Run::opened(awake(), shop());
    run.send(Msg::Stats(stats()));
    run.keys("k\n");
    assert_eq!(run.model.screen, Screen::Stack(kind()));
    assert!(run.asked.contains(&Cmd::ReadFile(FILE.into())));
    let members = vec![
        (id("shop-api-1"), true),
        (id("shop-db-1"), true),
        (id("shop-web-1"), true),
    ];
    assert!(run.asked.contains(&Cmd::GroupLogs(members)));
    assert!(run.asked.iter().all(|c| !c.wakes()));
    run.assert_screen(
        120,
        "
 dzc › shop · compose                                                                                      2 of 3 awake

 ╭─ Services ───────────────────────────────────── 3 ─╮ ╭─ compose.yaml ────────── /Users/you/code/shop/compose.yaml ─╮
 │    SERVICE   STATE        MEM       ADDRESS        │ │  reading…                                                   │
 │  ● api       awake        60 MB     api…:8080      │ │                                                             │
 │  · db        asleep       [64 MB]   db…:5432       │ │                                                             │
 │  ● web       awake        118 MB    web…           │ │                                                             │
 │                                                    │ │                                                             │
 │                                                    │ │                                                             │
 │                                                    │ │                                                             │
 │                                                    │ │                                                             │
 │                                                    │ │                                                             │
 │                                                    │ │                                                             │
 ╰────────────────────────────────────────────────────╯ ╰─────────────────────────────────────────────────────────────╯
 ╭─ Logs ────────────────────────────────────────────────────────────────────────────────── following · 0 lines kept ─╮
 │  reading wakes nothing                                                                                             │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 ╰─ no lines from api, db, web ───────────────────────────────────────────────────────────────────────────────────────╯

 ⏎ details  a wake all  z sleep all  x stop all  f file  l logs  esc back  ^k find anything",
    );
}

#[test]
fn the_three_parts_stand_together_in_a_wide_window_and_esc_is_back_on_the_heading() {
    let mut run = Run::opened(awake(), shop());
    run.send(Msg::Stats(stats()));
    run.keys("k\n");
    let path = FILE.to_owned();
    run.send(Msg::FileRead {
        path,
        answer: Ok(COMPOSE.into()),
    });
    chatter(&mut run);
    run.assert_screen(
        120,
        "
 dzc › shop · compose                                                                                      2 of 3 awake

 ╭─ Services ───────────────────────────────────── 3 ─╮ ╭─ compose.yaml ────────── /Users/you/code/shop/compose.yaml ─╮
 │    SERVICE   STATE        MEM       ADDRESS        │ │  name: shop                                                 │
 │  ● api       awake        60 MB     api…:8080      │ │  services:                                                  │
 │  · db        asleep       [64 MB]   db…:5432       │ │    web:                                                     │
 │  ● web       awake        118 MB    web…           │ │      image: node:22-alpine                                  │
 │                                                    │ │      ports: [3000:3000]                                     │
 │                                                    │ │      depends_on: [api]                                      │
 │                                                    │ │    api:                                                     │
 │                                                    │ │      image: acme/api:1                                      │
 │                                                    │ │      ports: [8081:8080]                                     │
 │                                                    │ │  … 7 below · f to scroll                                    │
 ╰────────────────────────────────────────────────────╯ ╰─────────────────────────────────────────────────────────────╯
 ╭─ Logs ────────────────────────────────────────────────────────────────────────────────── following · 6 lines kept ─╮
 │  14:55:00Z db  │ database system is ready to accept connections                                                    │
 │  16:58:00Z api │ listening on :8080                                                                                │
 │  16:58:01Z web │ ready on http://0.0.0.0:3000                                                                      │
 │  16:59:40Z api │ GET /v1/cart 200 4ms                                                                              │
 │  16:59:40Z web │ GET /cart 200 12ms                                                                                │
 │  16:59:41Z api │ WARN slow query 812ms                                                                             │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 ╰────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯

 ⏎ details  a wake all  z sleep all  x stop all  f file  l logs  esc back  ^k find anything",
    );
    // Esc is back on the heading it was opened from, and the logs are closed.
    run.keys("\x1b");
    assert_eq!(run.model.screen, Screen::Containers);
    assert_eq!(run.model.on_group, Some(kind()));
    assert_eq!(run.model.stack, None);
    assert_eq!(run.asked.last(), Some(&Cmd::LogsStop));
}

#[test]
fn the_keys_for_all_act_on_the_members_they_can() {
    let mut run = shop_opened();
    // db sleeps: `a` wakes it, and only it.
    run.keys("a");
    assert_eq!(each(&run), [Cmd::Start(id("shop-db-1"))]);
    assert!(run.text(120, 40).contains("waking 1 of shop"));
    // `z` puts the awake ones to sleep.
    run.keys("z");
    let slept = each(&run);
    assert_eq!(
        slept,
        [Cmd::Sleep(id("shop-api-1")), Cmd::Sleep(id("shop-web-1"))]
    );
    assert!(
        run.text(120, 40)
            .contains("sleeping 2 of shop: a connection wakes each")
    );
    // `x` asks, and a yes stops every one that is not stopped, each said to be stopping.
    run.keys("x");
    run.assert_screen(
        120,
        "
 dzc › shop · compose                                                                                      2 of 3 awake
 sleeping 2 of shop: a connection wakes each
 ╭─ Services ───────────────────────────────────── 3 ─╮ ╭─ compose.yaml ────────── /Users/you/code/shop/compose.yaml ─╮
 │    SERVICE   STATE        MEM       ADDRESS        │ │  name: shop                                                 │
 │  ● api       awake        60 MB     api…:8080      │ │  services:                                                  │
 │  · db        asleep       [64 MB]   db…:5432       │ │    web:                                                     │
 │  ● web       awake        118 MB    web…           │ │      image: node:22-alpine                                  │
 │                                                    │ │      ports: [3000:3000]                                     │
 │                                                    │ │      depends_on: [api]                                      │
 │                                                    │ │    api:                                                     │
 │                                                    │ │      image: acme/api:1                                      │
 │                                                    │ │      ports: [8081:8080]                                     │
 │                                                    │ │  … 7 below · f to scroll                                    │
 ╰────────────────────────────────────────────────────╯ ╰─────────────────────────────────────────────────────────────╯
 ╭─ Logs ────────────────────────────────────────────────────────────────────────────────── following · 6 lines kept ─╮
 │  14:55:00Z db  │ database system is ready to accept connections                                                    │
 │  16:58:00Z api │ listening on :8080                                                                                │
 │  16:58:01Z web │ ready on http://0.0.0.0:3000                                                                      │
 │  16:59:40Z api │ GET /v1/cart 200 4ms                                                                              │
 │  16:59:40Z web │ GET /cart 200 12ms                                                                                │
 │  16:59:41Z api │ WARN slow query 812ms                                                                             │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 ╰────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯
 Stop all 3 of shop: shop-web-1, shop-db-1, shop-api-1? Nothing wakes them after.
   y stop them    n no",
    );
    run.keys("y");
    assert_eq!(each(&run).len(), 3);
    assert_eq!(run.model.stopping.len(), 3);
    // An engine that does not answer is asked nothing.
    run.send(Msg::Lost("gone".into()));
    run.asked.clear();
    run.keys("azx");
    assert!(run.asked.is_empty() && run.model.ask.is_none());
}

#[test]
fn enter_on_a_service_is_its_details_and_esc_comes_back() {
    let mut run = shop_opened();
    run.keys("j\n");
    let details =
        matches!(&run.model.screen, Screen::Details { id: shown, .. } if *shown == id("shop-db-1"));
    assert!(details, "{:?}", run.model.screen);
    // The group's logs are not read behind the details.
    assert!(run.asked.contains(&Cmd::LogsStop));
    assert!(run.model.stack.is_some());
    run.asked.clear();
    run.keys("\x1b");
    assert_eq!(run.model.screen, Screen::Stack(kind()));
    assert!(run.asked.iter().any(|c| matches!(c, Cmd::GroupLogs(_))));
    // What was read is still there, and the row it was left on.
    let stack = run.model.stack.as_ref().unwrap();
    assert_eq!((stack.row, stack.logs.lines.len()), (1, 6));
}

#[test]
fn a_member_that_wakes_is_followed_again_and_a_new_one_joins() {
    let mut run = shop_opened();
    run.send(Msg::LogEnded {
        id: id("shop-db-1"),
    });
    run.asked.clear();
    let mut woke = serde_json::to_value(db(0)).unwrap();
    woke["phase"] = json!("running");
    let woke: ContainerView = serde_json::from_value(woke).unwrap();
    let woke = member(woke, "shop", "db", Some(FILE));
    run.send(event(EventKind::Container(Box::new(woke))));
    assert_eq!(
        run.asked,
        [Cmd::LogsAlso {
            id: id("shop-db-1"),
            framed: true
        }]
    );
    assert!(run.asked.iter().all(|c| !c.wakes()));
    // A fourth service comes up: every member's log is read from its kept end, and nothing is kept twice.
    let cache = container("shop-cache-1", "running", &[], json!({"project": "shop"}));
    run.asked.clear();
    run.send(event(EventKind::Container(Box::new(member(
        cache,
        "shop",
        "cache",
        Some(FILE),
    )))));
    assert!(matches!(run.asked.as_slice(), [Cmd::GroupLogs(m)] if m.len() == 4));
    assert!(run.model.stack.as_ref().unwrap().logs.lines.is_empty());
    chatter(&mut run);
    chatter(&mut run);
    let stack = run.model.stack.as_ref().unwrap();
    assert_eq!(stack.logs.lines.len(), 6);
    assert_eq!(
        stack.logs.lines[0].split(" │ ").next().unwrap(),
        "2026-12-06T14:55:00.000Z db   "
    );
    // Its last container gone, the screen says so and esc leaves.
    for name in ["shop-web-1", "shop-api-1", "shop-db-1", "shop-cache-1"] {
        run.send(event(EventKind::ContainerRemoved { id: id(name) }));
    }
    assert!(
        run.text(80, 24)
            .contains("That group has no containers any more.")
    );
    run.keys("\x1b");
    assert_eq!(run.model.screen, Screen::Containers);
}

#[test]
fn the_search_box_finds_a_group_by_its_name() {
    let mut run = Run::opened(awake(), shop());
    run.keys("jj");
    run.send(Msg::Key(Key::Jump));
    run.keys("shop");
    run.assert_screen(
        120,
        "
 dzc   ● awake 41m · VM 1.1 GB                                                                                    0.1.0
 3 awake · 1 asleep · 1 failed     disk 14 GB (5.7 GB reclaimable)

 ╭────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╮
 │ 64 MB given back by 1 sleeping container                                                                           │
 │ ░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░ │
 ╰──────────────────────╭─ Find anything ─────────────────────────────────────────── 38 found ─╮──────────────────────╯
 ╭─ Containers ─────────│ › shop▏                                                              │──────── ● awake 41m ─╮
 │ shop · compose       │ ──────────────────────────────────────────────────────────────────── │ · created 1 day ago  │
 │ ● shop-api-1         │ Stacks                                                               │                      │
 │   acme/api:1 · api.sh│   shop                                        compose · 2 of 3 awake │                      │
 │                      │ Containers                                                           │                      │
 │ · shop-db-1          │   shop-api-1                                                   awake │                      │
 │   postgres:17 · db.sh│   shop-web-1                                                   awake │                      │
 │                      │   shop-db-1                                                   asleep │ze                    │
 │ ● shop-web-1         │ Actions                                                              │· this Mac's port →   │
 │   node:22-alpine · we│   Connect to shop-web-1                              its address · ⏎ │                      │
 │                      │   Logs of shop-web-1                       reading wakes nothing · l │l                     │
 │ on their own         │   Shell in shop-web-1                                              s │s> gives it a rule    │
 │ ✗ build-tmp          │   Details of shop-web-1                                            d │                      │
 │   nginx              │   Files of shop-web-1                    looking wakes nothing · d f │                      │
 │                      │   Environment of shop-web-1         secrets hidden until asked · d e │                      │
 │ ● happy_kare         │   Inspect shop-web-1                       everything, as JSON · d i │                      │
 │   nginx · localhost:8│   Copy the address of shop-web-1                                   c │                      │
 │                      │   Sleep shop-web-1                         a connection wakes it · z │                      │
 │                      ╰─ ↓ 25 more ──────────────────────────────────────────────────────────╯                      │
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

 ⏎ open web.shop.containers.doze  l logs  s shell  d details  z sleep  x stop  : go to  ^k find anything  ? keys  q quit",
    );
    run.keys("\n");
    assert_eq!(run.model.screen, Screen::Stack(kind()));
    assert!(run.asked.iter().all(|c| !c.wakes()));
    run.keys("\x1b");
    assert_eq!(run.model.on_group, Some(kind()));
}

/// The list sorted by memory: a sample that puts one member above another moves the rows, and nothing else. The
/// logs being read are still those of the same members, so no stream is closed and read again from its end, and
/// the selection stays on the service it was on. Each such sample used to read every member's log again and move
/// the highlight to whichever service took the row.
#[test]
fn a_sample_that_reorders_the_members_reads_no_log_again_and_keeps_the_selection() {
    use doze_containers_tui::Msg;
    use doze_containers_view::top::Column;
    let mut run = shop_opened();
    run.model.sort = run.model.sort.pressed(Column::Mem);
    run.send(Msg::Stats(stats()));
    let reads = |run: &Run| {
        fn count(cmds: &[Cmd]) -> usize {
            let one = |c: &Cmd| match c {
                Cmd::GroupLogs(_) => 1,
                Cmd::Each(inner) | Cmd::Together(inner) => count(inner),
                _ => 0,
            };
            cmds.iter().map(one).sum()
        }
        count(&run.asked)
    };
    run.keys("j");
    let picked = |run: &Run| {
        let s = run.model.stack.as_ref().unwrap();
        let group = run.model.groups().into_iter().find(|g| g.kind == s.kind);
        group.unwrap().rows[s.row].id.clone()
    };
    let (before, on) = (reads(&run), picked(&run));
    // api now uses more than web: the two swap rows.
    let mut swapped = stats();
    for c in &mut swapped.containers {
        if c.id == id("shop-api-1") {
            c.memory_bytes = 300 << 20;
        }
    }
    run.send(Msg::Stats(swapped));
    assert_eq!(reads(&run), before, "the members' logs were read again");
    assert_eq!(picked(&run), on, "the selection moved to another service");
}

/// The engine does not know where a stack's container is served with names off: its doze is asked, when the list is read and
/// when one of its containers moves, and what it says is on the row.
#[test]
fn a_stacks_doze_is_asked_where_its_containers_are_served() {
    let more = json!({"owner": {"kind": "doze-stack", "stack": "shop", "block": "db"}});
    let mut db = container("shop-db", "running", &[], more);
    db.request
        .labels
        .insert("dev.doze.port".into(), "5432".into());
    let mut run = Run::new();
    run.model.here = Here::Ports;
    run.send(Msg::Snapshot(Box::new(
        doze_containers_view::fold::Snapshot {
            engine: awake(),
            containers: vec![db.clone()],
            images: Vec::new(),
            volumes: Vec::new(),
            disk: None,
            reclaimable: None,
        },
    )));
    assert_eq!(run.asked, [Cmd::Tell]);
    assert!(!run.asked[0].wakes());
    assert!(
        !run.text(140, 20).contains("localhost"),
        "the container's own port is not this machine's"
    );
    let told = doze_containers_view::Told {
        port: Some(28_918),
        rests: false,
        at_localhost: false,
    };
    run.send(Msg::Told(vec![(id("shop-db"), told)]));
    assert!(run.text(140, 20).contains("localhost:28918"));
    // Its figures move: nobody is asked. It stops: its doze may have ended.
    run.asked.clear();
    db.wakes = 3;
    run.send(event(EventKind::Container(Box::new(db.clone()))));
    assert_eq!(run.asked, []);
    db.phase = doze_containers_client::control::ContainerPhase::Exited;
    run.send(event(EventKind::Container(Box::new(db))));
    assert_eq!(run.asked, [Cmd::Tell]);
}
