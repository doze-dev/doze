//! The log of all of a group's members on its screen: in time order with the service in front of each line, with
//! a log's own keys, naming the members that wrote nothing, and read without waking anything.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
mod support;

use doze_containers_client::control::ContainerView;
use doze_containers_tui::{Cmd, Msg, Screen};
use doze_containers_view::top::stack::Part;
use serde_json::json;
use support::group::*;
use support::*;

#[test]
fn the_merged_log_is_in_time_order_and_keeps_no_line_twice() {
    let mut run = shop_opened();
    let kept: Vec<String> = run
        .model
        .stack
        .as_ref()
        .unwrap()
        .logs
        .lines
        .iter()
        .cloned()
        .collect();
    let order: Vec<&str> = kept.iter().map(|l| l.split(' ').nth(1).unwrap()).collect();
    assert_eq!(order, ["db", "api", "web", "api", "web", "api"]);
    // A stream read again from its kept end sends lines that are there: none is kept twice.
    chatter(&mut run);
    assert_eq!(run.model.stack.as_ref().unwrap().logs.lines.len(), 6);
}

/// A program that writes a lot gets one time for each piece of what it wrote. Each such line was compared with every
/// one kept: a service that wrote 30,000 lines a second took a whole processor and held up the keys.
#[test]
fn a_service_that_floods_its_log_does_not_hold_up_the_view() {
    let mut run = shop_opened();
    let piece = |n: usize| -> Vec<String> {
        let time = format!("2026-12-07T17:10:{n:02}.000000000Z");
        (0..4000).map(|l| format!("{time} line {l}")).collect()
    };
    let from = std::time::Instant::now();
    for n in 0..30 {
        run.send(Msg::LogLines {
            id: id("shop-api-1"),
            lines: piece(n),
            skipped: 0,
        });
    }
    let took = from.elapsed();
    assert!(took < std::time::Duration::from_secs(10), "{took:?}");
    let logs = &run.model.stack.as_ref().unwrap().logs;
    assert!(logs.lines.back().unwrap().ends_with("line 3999"));
    // The same line twice in one piece was written twice.
    let twice = vec!["2026-12-07T17:11:00.000000000Z again".to_owned(); 2];
    run.send(Msg::LogLines {
        id: id("shop-api-1"),
        lines: twice,
        skipped: 0,
    });
    let logs = &run.model.stack.as_ref().unwrap().logs;
    let again = logs.lines.iter().filter(|l| l.ends_with("again")).count();
    assert_eq!(again, 2);
}

#[test]
fn the_merged_log_has_a_logs_own_keys() {
    let mut run = shop_opened();
    run.keys("l/cart\n");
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
 ╭─ Logs ────────────────────────────────────────────────────────────────────────────────── following · 2 of 6 lines ─╮
 │  16:59:40Z api │ GET /v1/cart 200 4ms                                                                              │
 │  16:59:40Z web │ GET /cart 200 12ms                                                                                │
 │  ▏                                                                                                                 │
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

 /cart   n N match  f follow off  / search  w wrap  s save to file  g G top bottom  ? keys  esc clear search",
    );
    let stack = run.model.stack.as_ref().unwrap();
    assert_eq!(stack.logs.found().len(), 2);
    // n steps to a match in its place among the others; esc is back to the matches, then to all, then the services.
    run.keys("n");
    assert!(run.text(120, 40).contains("listening on :8080"));
    run.keys("\x1b\x1b");
    let stack = run.model.stack.as_ref().unwrap();
    assert!(stack.logs.search.text.is_empty() && stack.focus == Part::Logs);
    // s saves what is kept, under the group's name.
    run.asked.clear();
    run.keys("s");
    let Some(Cmd::SaveLog { file, lines }) = run.asked.first() else {
        panic!("s saves the merged log");
    };
    assert!(file.starts_with("shop") && lines.len() == 6);
    run.keys("\x1b");
    assert_eq!(run.model.stack.as_ref().unwrap().focus, Part::Services);
    assert_eq!(run.model.screen, Screen::Stack(kind()));
}

#[test]
fn what_is_typed_into_the_search_is_text_and_never_a_key() {
    let mut run = shop_opened();
    run.keys("l/");
    run.asked.clear();
    run.keys("axzq");
    assert!(run.asked.is_empty() && run.model.ask.is_none());
    assert_eq!(run.model.stack.as_ref().unwrap().logs.search.text, "axzq");
    run.send(Msg::Pasted("?:".into()));
    assert_eq!(run.model.stack.as_ref().unwrap().logs.search.text, "axzq?:");
}

#[test]
fn a_service_with_no_log_is_named_under_the_logs() {
    let mut run = Run::opened(awake(), shop());
    run.keys("k\n");
    lines(
        &mut run,
        "shop-web-1",
        &["2026-12-06T16:58:01.120Z ready on http://0.0.0.0:3000"],
    );
    run.send(Msg::LogEnded {
        id: id("shop-db-1"),
    });
    let screen = run.text(120, 40);
    assert!(screen.contains("no lines from api, db"), "{screen}");
    assert!(run.text(80, 24).contains("no lines from api, db"));
    lines(
        &mut run,
        "shop-api-1",
        &["2026-12-06T16:58:00.900Z listening on :8080"],
    );
    assert!(run.text(120, 40).contains("no lines from db "));
    // A line that came without a time is kept at the end, as it came.
    lines(&mut run, "shop-db-1", &["raw line"]);
    let stack = run.model.stack.as_ref().unwrap();
    assert_eq!(stack.logs.lines.back().unwrap(), "db  │ raw line");
    assert!(!run.text(120, 40).contains("no lines from"));
}

/// The three of shop all asleep under a sleeping engine, their screen opened and looked around in: what each kept
/// has been read, and the file.
fn all_asleep() -> Run {
    let asleep_one = |c: ContainerView| {
        let mut v = serde_json::to_value(&c).unwrap();
        v["phase"] = json!("asleep");
        v["slept_at_ms"] = json!(NOW - 125 * MIN);
        serde_json::from_value::<ContainerView>(v).unwrap()
    };
    let all: Vec<ContainerView> = shop()
        .into_iter()
        .filter(|c| c.name.starts_with("shop-"))
        .map(asleep_one)
        .collect();
    let mut run = Run::opened(asleep(), all);
    run.keys("k\n");
    chatter(&mut run);
    for name in ["shop-web-1", "shop-api-1", "shop-db-1"] {
        run.send(Msg::LogEnded { id: id(name) });
    }
    let path = FILE.to_owned();
    run.send(Msg::FileRead {
        path,
        answer: Ok(COMPOSE.into()),
    });
    run.keys("jjkflgG\x1b");
    run
}

#[test]
fn a_group_all_asleep_is_read_without_waking_anything() {
    let run = all_asleep();
    // What each kept is read: the engine answers that without its VM.
    assert!(
        run.asked
            .iter()
            .any(|c| matches!(c, Cmd::GroupLogs(m) if m.len() == 3))
    );
    assert!(run.asked.iter().all(|c| !c.wakes()), "{:?}", run.asked);
    run.assert_screen(
        120,
        "
 dzc › shop · compose                                                                                      0 of 3 awake

 ╭─ Services ───────────────────────────────────── 3 ─╮ ╭─ compose.yaml ────────── /Users/you/code/shop/compose.yaml ─╮
 │    SERVICE   STATE        MEM       ADDRESS        │ │  name: shop                                                 │
 │  · api       asleep       -         api…:8080      │ │  services:                                                  │
 │  · db        asleep       [64 MB]   db…:5432       │ │    web:                                                     │
 │  · web       asleep       -         web…           │ │      image: node:22-alpine                                  │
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

 ⏎ details  a wake all  x stop all  f file  l logs  esc back  ^k find anything",
    );
}

#[test]
fn waking_a_sleeping_group_is_a_key_and_says_what_it_does() {
    let mut run = all_asleep();
    run.assert_screen(
        80,
        "
 dzc › shop · compose                                              0 of 3 awake

 Services  3
   SERVICE   STATE        MEM       ADDRESS
 · api       asleep       -         api.shop.containers.doze:8080
 · db        asleep       [64 MB]   db.shop.containers.doze:5432
 · web       asleep       -         web.shop.containers.doze
 Logs  following · 6 lines kept
 14:55:00Z db  │ database system is ready to accept connections
 16:58:00Z api │ listening on :8080
 16:58:01Z web │ ready on http://0.0.0.0:3000
 16:59:40Z api │ GET /v1/cart 200 4ms
 16:59:40Z web │ GET /cart 200 12ms
 16:59:41Z api │ WARN slow query 812ms









 ⏎ details  a wake all  x stop all  f file  l logs  esc back",
    );
    // Waking is a key, and says what it does.
    run.keys("a");
    assert_eq!(each(&run).len(), 3);
    assert!(run.asked.last().unwrap().wakes());
    assert!(run.text(120, 40).contains("waking 3 of shop"));
}

/// Paused, the logs of all of them stay where they are too, count what came and hold no more than twice what is kept.
#[test]
fn a_paused_merged_log_stays_where_it_is() {
    let mut run = shop_opened();
    run.model.size = Some((120, 40));
    run.keys("lf");
    let top = |run: &Run| -> Vec<String> {
        let text = run.text(120, 40);
        let from = text.lines().position(|l| l.contains("─ Logs ─")).unwrap();
        text.lines()
            .skip(from + 1)
            .take(4)
            .map(str::to_owned)
            .collect()
    };
    let read = top(&run);
    for n in 0..5000 {
        let (s, ms) = (n / 1000, n % 1000);
        run.send(Msg::LogLines {
            skipped: 0,
            id: id("shop-api-1"),
            lines: vec![format!("2026-12-06T18:00:0{s}.{ms:03}Z busy {n}")],
        });
    }
    assert_eq!(top(&run), read);
    let logs = &run.model.stack.as_ref().unwrap().logs;
    assert_eq!(logs.lines.len(), 4000);
    assert!(
        run.text(120, 40)
            .contains("paused · 5,000 new lines, the first 3,994 kept below")
    );
    // Followed again, all of them are read again.
    let asked = run.asked.len();
    run.keys("G");
    assert!(matches!(run.asked[asked..], [Cmd::GroupLogs(_)]));
}
