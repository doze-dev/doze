//! A group's screen in windows and groups of every size: what gives way in a smaller window (the file first, then
//! the log), a group of one, a group of thirty, and names too long for their column. Nothing wraps.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
mod support;

use doze_containers_client::control::ContainerView;
use doze_containers_tui::{Ask, Cmd, Screen};
use doze_containers_view::top::stack::Part;
use serde_json::json;
use support::group::*;
use support::*;

#[test]
fn eighty_columns_show_the_services_over_the_log_and_the_file_or_the_log_alone() {
    let mut run = shop_opened();
    // Eighty by twenty-four: the services over the log; the file is a key away.
    run.assert_screen(
        80,
        "
 dzc › shop · compose                                              2 of 3 awake

 Services  3
   SERVICE   STATE        MEM       ADDRESS
 ● api       awake        60 MB     api.shop.containers.doze:8080
 · db        asleep       [64 MB]   db.shop.containers.doze:5432
 ● web       awake        118 MB    web.shop.containers.doze
 Logs  following · 6 lines kept
 14:55:00Z db  │ database system is ready to accept connections
 16:58:00Z api │ listening on :8080
 16:58:01Z web │ ready on http://0.0.0.0:3000
 16:59:40Z api │ GET /v1/cart 200 4ms
 16:59:40Z web │ GET /cart 200 12ms
 16:59:41Z api │ WARN slow query 812ms









 ⏎ details  a wake all  z sleep all  x stop all  f file  l logs  esc back",
    );
    run.keys("f");
    run.assert_screen(
        80,
        "
 dzc › shop · compose                                              2 of 3 awake

 compose.yaml  /Users/you/code/shop/compose.yaml
 name: shop
 services:
   web:
     image: node:22-alpine
     ports: [3000:3000]
     depends_on: [api]
   api:
     image: acme/api:1
     ports: [8081:8080]
     depends_on: [db]
   db:
     image: postgres:17
     ports: [5432:5432]
     volumes: [data:/var/lib/postgresql/data]
 volumes:
   data: {}




 g G top bottom  l logs  esc services",
    );
    // It all fits: there is nowhere to scroll to.
    let before = run.text(80, 24);
    run.keys("jjj");
    assert_eq!(run.text(80, 24), before);
    run.keys("l");
    run.assert_screen(
        80,
        "
 dzc › shop · compose                                              2 of 3 awake

 Logs  following · 6 lines kept
 14:55:00Z db  │ database system is ready to accept connections
 16:58:00Z api │ listening on :8080
 16:58:01Z web │ ready on http://0.0.0.0:3000
 16:59:40Z api │ GET /v1/cart 200 4ms
 16:59:40Z web │ GET /cart 200 12ms
 16:59:41Z api │ WARN slow query 812ms
 ▏













 f follow off  / search  w wrap  s save to file  g G top bottom  esc back",
    );
    // Esc from the log is the services again, not the list.
    run.keys("\x1b");
    assert_eq!(run.model.stack.as_ref().unwrap().focus, Part::Services);
    assert_eq!(run.model.screen, Screen::Stack(kind()));
}

#[test]
fn a_narrow_window_gives_up_the_address_then_the_memory_and_nothing_wraps() {
    let run = shop_opened();
    run.assert_screen(
        44,
        "
 dzc › shop · compose          2 of 3 awake

 Services  3
   SERVICE   STATE        MEM
 ● api       awake        60 MB
 · db        asleep       [64 MB]
 ● web       awake        118 MB
 Logs  following · 6 lines kept
 14:55:00Z db  │ database system is ready …
 16:58:00Z api │ listening on :8080
 16:58:01Z web │ ready on http://0.0.0.0:3…
 16:59:40Z api │ GET /v1/cart 200 4ms
 16:59:40Z web │ GET /cart 200 12ms
 16:59:41Z api │ WARN slow query 812ms

 ⏎ details  a wake all  x stop all  esc back",
    );
    run.assert_screen(
        30,
        "
 dzc › shop · compose

 Services  3
   SERVICE   STATE
 ● api       awake
 · db        asleep
 ● web       awake
 Logs  following ·…lines kept
 16:59:40Z web │ GET /cart 2…
 16:59:41Z api │ WARN slow q…

 ⏎ details  esc back",
    );
}

#[test]
fn a_window_too_short_for_two_parts_shows_one() {
    let mut run = shop_opened();
    // The services alone; the file and the log are a key away.
    run.assert_screen(
        80,
        "
 dzc › shop · compose                                              2 of 3 awake

 Services  3
   SERVICE   STATE        MEM       ADDRESS
 ● api       awake        60 MB     api.shop.containers.doze:8080
 · db        asleep       [64 MB]   db.shop.containers.doze:5432
 ● web       awake        118 MB    web.shop.containers.doze

 ⏎ details  a wake all  z sleep all  x stop all  f file  l logs  esc back",
    );
    run.keys("fg");
    run.assert_screen(
        60,
        "
 dzc › shop · compose                          2 of 3 awake

 compose.yaml  /Users/you/code/shop/compose.yaml
 name: shop
 services:
   web:
     image: node:22-alpine
     ports: [3000:3000]
 … 11 below · j k scroll
 g G top bottom  l logs  esc services",
    );
    run.keys("j");
    let down = run.text(60, 10);
    assert!(
        !down.contains("name: shop") && down.contains("1 above"),
        "{down}"
    );
}

#[test]
fn a_group_of_one_has_the_same_screen() {
    let one = member(db(125 * MIN), "shop", "db", None);
    let mut run = Run::opened(awake(), vec![one]);
    run.keys("k\n");
    assert_eq!(run.model.screen, Screen::Stack(kind()));
    // No file is named on its container: said, and nothing is read from the disk.
    assert!(!run.asked.iter().any(|c| matches!(c, Cmd::ReadFile(_))));
    run.assert_screen(
        120,
        "
 dzc › shop · compose                                                                                      0 of 1 awake

 ╭─ Services ───────────────────────────────────── 1 ─╮ ╭─ File ──────────────────────────────────────────────────────╮
 │    SERVICE   STATE        MEM       ADDRESS        │ │  Its containers do not name the project's file, so there is │
 │  · db        asleep       [64 MB]   db…:5432       │ │  none to show.                                              │
 │                                                    │ │  (the label com.docker.compose.project.config_files is not  │
 │                                                    │ │  set)                                                       │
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
 ╰─ no lines from db ─────────────────────────────────────────────────────────────────────────────────────────────────╯

 ⏎ details  a wake all  x stop all  f file  l logs  esc back  ^k find anything",
    );
    run.assert_screen(
        80,
        "
 dzc › shop · compose                                              0 of 1 awake

 Services  1
   SERVICE   STATE        MEM       ADDRESS
 · db        asleep       [64 MB]   db.shop.containers.doze:5432
 Logs  following · 0 lines kept · no lines from db
 reading wakes nothing
















 ⏎ details  a wake all  x stop all  f file  l logs  esc back",
    );
    run.keys("f");
    run.assert_screen(
        80,
        "
 dzc › shop · compose                                              0 of 1 awake

 File
 Its containers do not name the project's file, so there is none to show.
 (the label com.docker.compose.project.config_files is not set)


















 g G top bottom  l logs  esc services",
    );
}

fn thirty() -> Vec<ContainerView> {
    (1..=30)
        .map(|n| {
            let name = format!("fleet-svc{n:02}-1");
            let phase = if n % 2 == 0 { "running" } else { "asleep" };
            let port = 9000 + n;
            let c = container(&name, phase, &[(port, 80)], json!({"project": "fleet"}));
            member(
                c,
                "fleet",
                &format!("svc{n:02}"),
                Some("/srv/fleet/compose.yaml"),
            )
        })
        .collect()
}

/// The screen of the thirty, three of them having written a line.
fn fleet() -> Run {
    let mut run = Run::opened(awake(), thirty());
    run.keys("k\n");
    for n in [3, 17, 30] {
        let line = format!("2026-12-06T16:{n:02}:00.000Z tick from {n}");
        lines(&mut run, &format!("fleet-svc{n:02}-1"), &[&line]);
    }
    run
}

#[test]
fn the_heading_of_thirty_counts_what_its_panel_has_no_room_for() {
    let mut run = Run::opened(awake(), thirty());
    run.keys("k");
    run.assert_screen(
        120,
        "
 dzc   ● awake 41m · VM 1.1 GB                                                                                    0.1.0
 15 awake · 15 asleep     disk 14 GB (5.7 GB reclaimable)

 ╭─ Containers ─────────────────────────────────── 30 ─╮ ╭─ fleet ─────────────────────────────────── 15 of 30 awake ─╮
 │ fleet · compose                                     │ │ A Compose project of 30 services.                          │
 │ · fleet-svc01-1               asleep              - │ │ /srv/fleet/compose.yaml                                    │
 │   nginx · localhost:9001                        41m │ │                                                            │
 │ ● fleet-svc02-1               awake               - │ │  · svc01     asleep       -         :9001                  │
 │   nginx · localhost:9002                        41m │ │  ● svc02     awake        -         :9002                  │
 │ · fleet-svc03-1               asleep              - │ │  · svc03     asleep       -         :9003                  │
 │   nginx · localhost:9003                        41m │ │  ● svc04     awake        -         :9004                  │
 │ ● fleet-svc04-1               awake               - │ │  · svc05     asleep       -         :9005                  │
 │   nginx · localhost:9004                        41m │ │  ● svc06     awake        -         :9006                  │
 │ · fleet-svc05-1               asleep              - │ │  · svc07     asleep       -         :9007                  │
 │   nginx · localhost:9005                        41m │ │  ● svc08     awake        -         :9008                  │
 │ ● fleet-svc06-1               awake               - │ │  · svc09     asleep       -         :9009                  │
 │   nginx · localhost:9006                        41m │ │  ● svc10     awake        -         :9010                  │
 │ · fleet-svc07-1               asleep              - │ │  · svc11     asleep       -         :9011                  │
 │   nginx · localhost:9007                        41m │ │  ● svc12     awake        -         :9012                  │
 │ ● fleet-svc08-1               awake               - │ │  · svc13     asleep       -         :9013                  │
 │   nginx · localhost:9008                        41m │ │  ● svc14     awake        -         :9014                  │
 │ · fleet-svc09-1               asleep              - │ │  · svc15     asleep       -         :9015                  │
 │   nginx · localhost:9009                        41m │ │  ● svc16     awake        -         :9016                  │
 │ ● fleet-svc10-1               awake               - │ │  · svc17     asleep       -         :9017                  │
 │   nginx · localhost:9010                        41m │ │  ● svc18     awake        -         :9018                  │
 │ · fleet-svc11-1               asleep              - │ │  · svc19     asleep       -         :9019                  │
 │   nginx · localhost:9011                        41m │ │  ● svc20     awake        -         :9020                  │
 │ ● fleet-svc12-1               awake               - │ │  · svc21     asleep       -         :9021                  │
 │   nginx · localhost:9012                        41m │ │  ● svc22     awake        -         :9022                  │
 │ · fleet-svc13-1               asleep              - │ │  · svc23     asleep       -         :9023                  │
 │   nginx · localhost:9013                        41m │ │  ● svc24     awake        -         :9024                  │
 │ ● fleet-svc14-1               awake               - │ │  · svc25     asleep       -         :9025                  │
 │   nginx · localhost:9014                        41m │ │  ● svc26     awake        -         :9026                  │
 │ · fleet-svc15-1               asleep              - │ │  · svc27     asleep       -         :9027                  │
 │   nginx · localhost:9015                        41m │ │    and 3 more                                              │
 │ ● fleet-svc16-1               awake               - │ │                                                            │
 │   nginx · localhost:9016                        41m │ │ ⏎ opens it: its services, its file and their logs together │
 ╰─ ↓ 14 more ─────────────────────────────────────────╯ ╰────────────────────────────────────────────────────────────╯

 ⏎ open fleet  / filter  : go to  ^k find anything  ? keys  q quit",
    );
}

#[test]
fn thirty_services_have_half_of_a_wide_window_and_the_log_the_rest() {
    let run = fleet();
    run.assert_screen(
        120,
        "
 dzc › fleet · compose                                                                                   15 of 30 awake

 ╭─ Services ──────────────────────────────────── 30 ─╮ ╭─ compose.yaml ──────────────────── /srv/fleet/compose.yaml ─╮
 │    SERVICE   STATE        MEM       ADDRESS        │ │  reading…                                                   │
 │  · svc01     asleep       -         :9001          │ │                                                             │
 │  ● svc02     awake        -         :9002          │ │                                                             │
 │  · svc03     asleep       -         :9003          │ │                                                             │
 │  ● svc04     awake        -         :9004          │ │                                                             │
 │  · svc05     asleep       -         :9005          │ │                                                             │
 │  ● svc06     awake        -         :9006          │ │                                                             │
 │  · svc07     asleep       -         :9007          │ │                                                             │
 │  ● svc08     awake        -         :9008          │ │                                                             │
 │  · svc09     asleep       -         :9009          │ │                                                             │
 │  ● svc10     awake        -         :9010          │ │                                                             │
 │  · svc11     asleep       -         :9011          │ │                                                             │
 │  ● svc12     awake        -         :9012          │ │                                                             │
 │  · svc13     asleep       -         :9013          │ │                                                             │
 │  ● svc14     awake        -         :9014          │ │                                                             │
 │    ↓ 16 more                                       │ │                                                             │
 ╰────────────────────────────────────────────────────╯ ╰─────────────────────────────────────────────────────────────╯
 ╭─ Logs ────────────────────────────────────────────────────────────────────────────────── following · 3 lines kept ─╮
 │  16:03:00Z svc03 │ tick from 3                                                                                     │
 │  16:17:00Z svc17 │ tick from 17                                                                                    │
 │  16:30:00Z svc30 │ tick from 30                                                                                    │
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
 ╰─ no lines from svc01, svc02, svc04 and 24 more ────────────────────────────────────────────────────────────────────╯

 ⏎ details  a wake all  z sleep all  x stop all  f file  l logs  esc back  ^k find anything",
    );
}

#[test]
fn thirty_services_scroll_in_eighty_columns_and_the_log_keeps_its_rows() {
    let mut run = fleet();
    run.assert_screen(
        80,
        "
 dzc › fleet · compose                                           15 of 30 awake

 Services  30
   SERVICE   STATE        MEM       ADDRESS
 · svc01     asleep       -         localhost:9001
 ● svc02     awake        -         localhost:9002
 · svc03     asleep       -         localhost:9003
 ● svc04     awake        -         localhost:9004
 · svc05     asleep       -         localhost:9005
 ● svc06     awake        -         localhost:9006
 · svc07     asleep       -         localhost:9007
 ● svc08     awake        -         localhost:9008
 · svc09     asleep       -         localhost:9009
 ● svc10     awake        -         localhost:9010
 · svc11     asleep       -         localhost:9011
 ● svc12     awake        -         localhost:9012
 · svc13     asleep       -         localhost:9013
 ● svc14     awake        -         localhost:9014
   ↓ 16 more
 Logs  following · 3 lines kept · no lines from svc01, svc02, svc04 and 24 more
 16:17:00Z svc17 │ tick from 17
 16:30:00Z svc30 │ tick from 30

 ⏎ details  a wake all  z sleep all  x stop all  f file  l logs  esc back",
    );
    run.keys("G");
    assert_eq!(run.model.stack.as_ref().unwrap().row, 29);
    run.assert_screen(
        80,
        "
 dzc › fleet · compose                                           15 of 30 awake

 Services  30
   SERVICE   STATE        MEM       ADDRESS
 · svc17     asleep       -         localhost:9017
 ● svc18     awake        -         localhost:9018
 · svc19     asleep       -         localhost:9019
 ● svc20     awake        -         localhost:9020
 · svc21     asleep       -         localhost:9021
 ● svc22     awake        -         localhost:9022
 · svc23     asleep       -         localhost:9023
 ● svc24     awake        -         localhost:9024
 · svc25     asleep       -         localhost:9025
 ● svc26     awake        -         localhost:9026
 · svc27     asleep       -         localhost:9027
 ● svc28     awake        -         localhost:9028
 · svc29     asleep       -         localhost:9029
 ● svc30     awake        -         localhost:9030
   ↑ 16 more
 Logs  following · 3 lines kept · no lines from svc01, svc02, svc04 and 24 more
 16:17:00Z svc17 │ tick from 17
 16:30:00Z svc30 │ tick from 30

 ⏎ details  a wake all  z sleep all  x stop all  f file  l logs  esc back",
    );
}

#[test]
fn stopping_thirty_asks_first_and_names_a_few() {
    let mut run = fleet();
    run.keys("G");
    run.keys("x");
    assert!(matches!(run.model.ask, Some(Ask::StopAll { .. })));
    run.assert_screen(
        80,
        "
 dzc › fleet · compose                                           15 of 30 awake

 Services  30
   SERVICE   STATE        MEM       ADDRESS
 · svc17     asleep       -         localhost:9017
 ● svc18     awake        -         localhost:9018
 · svc19     asleep       -         localhost:9019
 ● svc20     awake        -         localhost:9020
 · svc21     asleep       -         localhost:9021
 ● svc22     awake        -         localhost:9022
 · svc23     asleep       -         localhost:9023
 ● svc24     awake        -         localhost:9024
 · svc25     asleep       -         localhost:9025
 ● svc26     awake        -         localhost:9026
 · svc27     asleep       -         localhost:9027
 ● svc28     awake        -         localhost:9028
 · svc29     asleep       -         localhost:9029
 ● svc30     awake        -         localhost:9030
   ↑ 16 more
 Logs  following · 3 lines kept · no lines from svc01, svc02, svc04 and 24 more
 16:17:00Z svc17 │ tick from 17
 Stop all 30 of fleet: fleet-svc30-1, fleet-svc29-1, fleet-svc28-1, and 27 more?
Nothing wakes them after.
   y stop them    n no",
    );
    run.asked.clear();
    run.keys("n");
    assert!(run.asked.is_empty() && run.model.ask.is_none());
    run.keys("xy");
    assert_eq!(each(&run).len(), 30);
    assert!(each(&run).iter().all(|c| matches!(c, Cmd::Stop(_))));
}

/// A project of two services with names longer than any column, each having written a line.
fn long_named() -> Run {
    let long = "payments-reconciliation-and-settlement-worker";
    let other = "notifications-fanout-dispatcher-eu-west";
    let a = container(
        &format!("acme-{long}-1"),
        "running",
        &[(8443, 443)],
        json!({"project": "acme"}),
    );
    let b = container(
        &format!("acme-{other}-1"),
        "asleep",
        &[],
        json!({"project": "acme"}),
    );
    let all = vec![
        member(a, "acme", long, None),
        member(b, "acme", other, None),
    ];
    let mut run = Run::opened(awake(), all);
    run.keys("k\n");
    let stamped = "2026-12-06T16:58:01.120Z settled batch 4411 in 812ms with a very long tail of words that goes on";
    lines(&mut run, &format!("acme-{long}-1"), &[stamped]);
    lines(
        &mut run,
        &format!("acme-{other}-1"),
        &["2026-12-06T16:58:02.000Z sent 12"],
    );
    run
}

#[test]
fn long_service_names_are_cut_in_the_middle_and_never_wrap() {
    let run = long_named();
    run.assert_screen(
        120,
        "
 dzc › acme · compose                                                                                      1 of 2 awake

 ╭─ Services ───────────────────────────────────── 2 ─╮ ╭─ File ──────────────────────────────────────────────────────╮
 │    SERVICE                 STATE        MEM        │ │  Its containers do not name the project's file, so there is │
 │  · notificatio…er-eu-west  asleep       -          │ │  none to show.                                              │
 │  ● payments-re…ent-worker  awake        -          │ │  (the label com.docker.compose.project.config_files is not  │
 │                                                    │ │  set)                                                       │
 │                                                    │ │                                                             │
 │                                                    │ │                                                             │
 │                                                    │ │                                                             │
 │                                                    │ │                                                             │
 │                                                    │ │                                                             │
 │                                                    │ │                                                             │
 ╰────────────────────────────────────────────────────╯ ╰─────────────────────────────────────────────────────────────╯
 ╭─ Logs ────────────────────────────────────────────────────────────────────────────────── following · 2 lines kept ─╮
 │  16:58:01Z payments…-worker │ settled batch 4411 in 812ms with a very long tail of words that goes on              │
 │  16:58:02Z notifica…eu-west │ sent 12                                                                              │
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
 ╰────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯

 ⏎ details  a wake all  z sleep all  x stop all  f file  l logs  esc back  ^k find anything",
    );
    run.assert_screen(
        80,
        "
 dzc › acme · compose                                              1 of 2 awake

 Services  2
   SERVICE                   STATE        MEM       ADDRESS
 · notification…her-eu-west  asleep       -         -
 ● payments-rec…ment-worker  awake        -         localhost:8443
 Logs  following · 2 lines kept
 16:58:01Z payments…-worker │ settled batch 4411 in 812ms with a very long tai…
 16:58:02Z notifica…eu-west │ sent 12














 ⏎ details  a wake all  z sleep all  x stop all  f file  l logs  esc back",
    );
}

#[test]
fn long_service_names_in_a_narrow_window_keep_the_state_in_sight() {
    let run = long_named();
    run.assert_screen(
        40,
        "
 dzc › acme · compose      1 of 2 awake

 Services  2
   SERVICE                 STATE
 · notificatio…er-eu-west  asleep
 ● payments-re…ent-worker  awake
 Logs  following · 2 lines kept
 16:58:01Z payments…-worker │ settled …
 16:58:02Z notifica…eu-west │ sent 12




 ⏎ details  a wake all  esc back",
    );
}
