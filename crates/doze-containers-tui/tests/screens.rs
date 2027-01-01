//! Details, images and volumes.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
mod support;

use doze_containers_client::control::EventKind;
use doze_containers_tui::{Ask, Cmd, Msg, Screen};
use ratatui_core::style::Color;
use support::*;

#[test]
fn a_network_of_its_own_is_said_under_the_longest_key() {
    let mut run = opened(awake());
    run.keys("jd");
    run.stock(shelf());
    // On a network of its own, other containers reach it by name: the longest key, which ran into its value
    // (once: `from containersdb:6379`). The keys' column is as wide as the longest key and a space.
    let mut db = world()[2].clone();
    db.request.network_mode =
        serde_json::from_value(serde_json::json!({"Named": "shop_default"})).unwrap();
    run.send(event(EventKind::Container(Box::new(db))));
    let facts = run.text(100, 16);
    assert!(
        facts.contains("\n from containers db:5432 · on network shop_default\n")
            && facts.contains("\n address         db.shop.containers.doze:5432"),
        "{facts}"
    );
}

/// Board tui-07: details. Every row is the container page's fact; what the engine has no source for (who started
/// it, a docker command to copy) is not drawn, and ages are relative.
#[test]
fn board_07_details() {
    let mut run = opened(awake());
    run.keys("jd");
    // Its volumes' sizes and its image's platform are kept already: opening it reads nothing.
    assert!(run.asked.is_empty(), "{:?}", run.asked);
    run.stock(shelf());
    run.assert_screen(
        100,
        "
 dzc › shop-db-1                                                                      · asleep 2h5m
 postgres:17 · compose project shop, service db · created 1 day ago
 Fell asleep 2h5m ago, after 5m with no connection. A connection to its address wakes it.

 address        db.shop.containers.doze:5432 · held while asleep: a connection wakes it
 published      localhost:5432 → 5432 · this Mac's port → the container's
 connect        psql -h db.shop.containers.doze -p 5432 -U postgres
 volume         shop_pgdata → /var/lib/postgresql/data · 2.0 GB
 sleeps         after 5m idle
 woken          7 times since created
 last woken by  a connection to :5432, in 702 ms
 memory         0 now · 64 MB when it slept
 image          postgres:17 · linux/arm64 · 438 MB
 health         healthy at last check

 Vitals  asleep, so nothing is measured

 l logs  s shell (wakes it)  e env  i full inspect (json)  f files  x stop  esc back",
    );
    run.keys("e");
    run.assert_screen(
        100,
        "
 dzc › shop-db-1                                                                      · asleep 2h5m
 postgres:17 · compose project shop, service db · created 1 day ago

 POSTGRES_PASSWORD=••••••••
 PGDATA=/var/lib/postgresql/data

 l logs  s shell (wakes it)  e facts  i full inspect (json)  x stop  v show secrets  esc back",
    );
    run.keys("i");
    let json = run.text(100, 12);
    assert!(
        json.contains(" {\n   \"address\": \"db.shop.containers.doze:5432\"")
            && json.contains("\"dockerState\": \"running\"")
            && json.ends_with(" i facts  x stop  v show secrets  [ ] other containers  esc back\n"),
        "{json}"
    );
    // j moves down in it; esc goes back to the facts, then to the table.
    run.keys("jj");
    assert!(
        run.text(100, 9)
            .contains("\n   \"addresses\": [\n     \"db.shop.containers.doze:5432\"")
    );
    run.keys("\x1b");
    assert!(run.text(100, 9).contains(" address "));
    // The log opens over it and esc comes back to it; a shell is the same key as in the table.
    run.keys("l");
    assert!(run.model.logs.is_some());
    run.keys("\x1b");
    assert!(matches!(run.model.screen, Screen::Details { .. }));
    run.keys("s");
    assert_eq!(run.asked.last(), Some(&Cmd::Shell(id("shop-db-1"))));
    run.keys("\x1b");
    assert_eq!(run.model.screen, Screen::Containers);
    // A container removed while its details are open: the next key is back at the table.
    run.keys("d").send(event(EventKind::ContainerRemoved {
        id: id("shop-db-1"),
    }));
    run.keys("e");
    assert_eq!(run.model.screen, Screen::Containers);
}

/// Board tui-08: images, reached by `:`. An image built for another machine is marked.
#[test]
fn board_08_images_by_colon() {
    let mut run = opened(awake());
    run.keys(":im");
    assert_eq!(
        run.text(100, 4).lines().nth(1),
        Some(" :im▏    containers · images · volumes · disk · engine · settings")
    );
    run.keys("\n");
    assert!(
        run.asked.is_empty(),
        "nothing is read for it: {:?}",
        run.asked
    );
    run.stock(shelf());
    run.assert_screen(
        100,
        "
 dzc › images                                            5 images · 9.8 GB · 1.6 GB used by nothing

   IMAGE              BUILT FOR                 OWN      SHARED   PULLED           USED BY
   nginx              arm64                     192 MB   0        41 minutes ago   build-tmp, happ…
   node:22-alpine     arm64                     61 MB    96 MB    2 days ago       shop-web-1
   postgres:17        arm64                     438 MB   0        2 days ago       shop-db-1
   legacy/billing:4   amd64 · runs translated   1.2 GB   0        9 days ago       nothing
   postgres:16        arm64                     438 MB   0        23 days ago      nothing

 ⏎ its container  ⌫ remove  / filter  : go to  esc back",
    );
    run.model.color = true;
    let t = run.terminal(100, 10);
    assert_eq!(
        t.backend().buffer()[(22, 6)].fg,
        Color::Indexed(208),
        "translated is marked"
    );
    assert_eq!(t.backend().buffer()[(22, 5)].fg, Color::Reset);
    run.model.color = false;
    // The filter narrows by name, platform or user; esc clears it, then leaves.
    run.keys("/postgres");
    run.assert_screen(
        100,
        "
 dzc › images                                            5 images · 9.8 GB · 1.6 GB used by nothing
 /postgres▏                                                                     2 of 5 · esc clears
   IMAGE         BUILT FOR   OWN      SHARED   PULLED        USED BY
   postgres:17   arm64       438 MB   0        2 days ago    shop-db-1
   postgres:16   arm64       438 MB   0        23 days ago   nothing

 ⏎ its container  ⌫ remove  / filter  : go to  esc back",
    );
    run.keys("\x1b\x1b");
    assert_eq!(run.model.screen, Screen::Containers);
}

/// Board tui-08's key: ⌫ asks first; anything but y takes the question back and asks the engine for nothing.
#[test]
fn board_08_removing_an_image_asks_first() {
    let mut run = opened(awake());
    run.keys(":images\n").stock(shelf()).keys("G\x7f");
    assert_eq!(
        run.model.ask,
        Some(Ask::Image {
            id: "postgres:16".into(),
            name: "postgres:16".into()
        })
    );
    assert!(
        run.text(100, 6)
            .ends_with(" Remove postgres:16?   y remove    n no\n")
    );
    run.keys("n");
    assert_eq!((run.model.ask.clone(), run.asked.len()), (None, 0));
    run.keys("\x7fy");
    assert_eq!(
        run.asked.last(),
        Some(&Cmd::RemoveImage("postgres:16".into()))
    );
    assert!(!Cmd::RemoveImage(String::new()).wakes());
    run.send(Msg::Said("removed postgres:16".into()));
    assert_eq!(
        run.text(100, 6).lines().nth(1),
        Some(" removed postgres:16")
    );
    // One a container was made from is not asked about: it is said at once, naming the container (audit
    // 2026-12-09: Docker's conflict text, by id, cut at the screen's edge).
    run.asked.clear();
    run.keys("gj\x7f");
    assert_eq!((run.model.ask.clone(), run.asked.len()), (None, 0));
    assert_eq!(
        run.text(100, 6).lines().nth(1),
        Some(" node:22-alpine stays: shop-web-1 is made from it")
    );
    // What the engine refuses is said in the same place, in its words.
    run.send(Msg::Refused(
        "conflict: image is being used by running container".into(),
    ));
    assert_eq!(
        run.text(100, 6).lines().nth(1),
        Some(" conflict: image is being used by running container")
    );
}

/// Board tui-09: volumes. One that containers mount is not asked about; an unused one asks for its name, typed.
#[test]
fn board_09_volumes() {
    let mut run = opened(awake());
    run.keys(":vol\n").stock(shelf());
    run.assert_screen(
        100,
        "
 dzc › volumes                                                                   4 volumes · 2.6 GB

   VOLUME                   SIZE     USED BY
   a81f00000000 (unnamed)   12 MB    happy_kare
   cache                    4.0 MB   shop-web-1
   old_pgdata               614 MB   nothing · last used 23 days ago
   shop_pgdata              2.0 GB   shop-db-1

 ⏎ its container  ⌫ remove  / filter  : go to  esc back",
    );
    run.asked.clear();
    run.keys("G\x7f");
    assert_eq!(run.model.ask, None);
    assert_eq!(
        run.text(100, 9).lines().nth(1),
        Some(" shop_pgdata is mounted by shop-db-1: remove it first")
    );
    run.keys("k\x7fold");
    assert!(
        run.text(100, 9).ends_with(
            " A volume is data. This cannot be undone. Type old_pgdata to remove it: old▏\n"
        ),
        "{}",
        run.text(100, 9)
    );
    // ⏎ with the wrong word takes the question back; nothing was asked of the engine.
    run.keys("\n");
    assert_eq!((run.model.ask.clone(), run.asked.len()), (None, 0));
    run.keys("\x7fold_pgdatx\x7fa\n");
    assert_eq!(run.asked, [Cmd::RemoveVolume("old_pgdata".into())]);
    // Removing a volume needs the VM: while the engine sleeps the question says that it wakes.
    assert!(run.asked[0].wakes());
    let mut asleep = opened(asleep());
    asleep.keys(":volumes\n").stock(shelf()).keys("jj\x7f");
    // Too long for its row, the question takes two, and what is typed into it stays in sight.
    let asked = asleep.text(120, 9);
    assert!(
        asked.contains("This cannot be undone.")
            && asked.contains("Type old_pgdata to remove it: ▏"),
        "{asked}"
    );
    // An unnamed volume's word is its name as shown.
    asleep.keys("\x1bg\x7f");
    assert_eq!(asleep.model.ask, None, "it is mounted: not asked about");
}

/// Board tui-08's mark, on either machine: the image that runs translated is the one built for the other
/// architecture, so the words do not depend on where the tests run.
#[test]
fn board_08_translated_is_the_other_architecture() {
    let built_for = |arch: &str| -> Vec<String> {
        let mut run = opened(awake());
        run.model.arch = arch.into();
        run.keys(":images\n").stock(shelf());
        let screen = run.text(100, 10);
        ["postgres:17", "legacy/billing:4"]
            .iter()
            .map(|name| {
                let row = screen.lines().find(|l| l.contains(name)).unwrap();
                row.split("   ")
                    .filter(|w| !w.is_empty())
                    .nth(1)
                    .unwrap()
                    .trim()
                    .to_owned()
            })
            .collect()
    };
    assert_eq!(built_for("arm64"), ["arm64", "amd64 · runs translated"]);
    assert_eq!(built_for("amd64"), ["arm64 · runs translated", "amd64"]);
}

/// A container that failed: its details read its last lines once and say why, with the fix to copy.
#[test]
fn details_say_why_a_container_stopped() {
    let pg = container(
        "pg",
        "exited",
        &[],
        serde_json::json!({"image": "postgres:17", "exit_code": 1}),
    );
    let mut run = Run::opened(awake(), vec![pg]);
    run.model.selected = Some(id("pg"));
    run.keys("d");
    assert_eq!(
        run.asked,
        [Cmd::Why {
            id: id("pg"),
            framed: true
        }]
    );
    // Before its lines come: how it ended, and nothing made up.
    let before = run.text(110, 14);
    assert!(before.contains("✗ pg stopped\n"), "{before}");
    let lines = [
        "Error: Database is uninitialized and superuser password is not specified.",
        "       You must specify POSTGRES_PASSWORD to a non-empty value for the",
        "       superuser. For example, \"-e POSTGRES_PASSWORD=password\" on \"docker run\".",
    ];
    run.send(Msg::WhyLines {
        id: id("pg"),
        lines: Ok(lines.iter().map(|l| (*l).to_owned()).collect()),
    });
    let after = run.text(110, 20);
    for said in [
        "✗ Postgres needs a password to start",
        "  │ Error: Database is uninitialized and superuser password is not specified.",
        "    -e POSTGRES_PASSWORD=password",
    ] {
        assert!(after.contains(said), "{said}\n{after}");
    }
}

/// A log that could not be read is not an empty one, at every size.
#[test]
fn details_say_when_the_log_could_not_be_read() {
    let gone = serde_json::json!({"image": "postgres:17", "exit_code": 1});
    let mut run = Run::opened(awake(), vec![container("pg", "exited", &[], gone)]);
    run.model.selected = Some(id("pg"));
    run.keys("d");
    let lines = Err("connection reset by the engine".to_owned());
    run.send(Msg::WhyLines {
        id: id("pg"),
        lines,
    });
    for (w, h) in [(60, 20), (80, 24), (120, 40)] {
        let said = run.text(w, h);
        assert!(said.contains("its log could not be read"), "{said}");
        assert!(said.contains("connection reset by the engine"), "{said}");
        assert!(!said.contains("wrote nothing"), "{said}");
    }
}

#[test]
fn a_secret_is_shown_only_when_it_is_asked_for() {
    let mut run = opened(awake());
    run.keys("jde");
    assert!(run.text(100, 16).contains("POSTGRES_PASSWORD=••••••••"));
    run.keys("v");
    assert!(run.text(100, 16).contains("POSTGRES_PASSWORD=example"));
    // Hidden again, and hidden in the whole view too.
    run.keys("vi");
    let json = run.text(100, 200);
    assert!(
        json.contains("POSTGRES_PASSWORD=••••••••") && !json.contains("=example"),
        "{json}"
    );
}

/// A Compose project's web server that would sleep after 15 s, beside a worker with no such rule: the engine never
/// puts it to sleep, and it says so and by whom, in place of a countdown that stands at nothing.
#[test]
fn details_say_which_neighbour_keeps_a_container_awake() {
    let on = |name: &str, more: serde_json::Value| {
        let mut c = container(name, "running", &[], more);
        c.request.network_mode =
            serde_json::from_value(serde_json::json!({"Named": "hello_default"})).unwrap();
        c
    };
    let web = on(
        "hello-web-1",
        serde_json::json!({"sleep": {"rule": "after", "idle_secs": 15}, "idle_since_ms": NOW - 24_000}),
    );
    let mut run = Run::opened(
        awake(),
        vec![web, on("hello-worker-1", serde_json::json!({}))],
    );
    run.model.selected = Some(id("hello-web-1"));
    run.keys("d");
    for (w, h) in [(60, 20), (80, 24), (120, 40)] {
        let screen = run.text(w, h);
        let said = screen.split_whitespace().collect::<Vec<_>>().join(" ");
        let by = "Kept awake by hello-worker-1, which has no sleep rule.";
        assert!(said.contains(by), "{screen}");
        assert!(!said.contains("0:00"), "{screen}");
    }
    // Nothing counts, so nothing is redrawn each second.
    assert!(run.model.tick_after_ms() > 1000);
    // On its own it counts down, each second, until it is over.
    run.model.containers.truncate(1);
    run.model.containers[0].view.idle_since_ms = Some(NOW - 5_000);
    assert!(run.text(80, 24).contains("Sleeps in 0:10."));
    assert_eq!(run.model.tick_after_ms(), 1000);
    run.after(12_000).send(Msg::Answered);
    assert!(run.model.tick_after_ms() > 1000);
}

/// A container that ends as soon as it starts and is started again each time: a loop, not one that waits for a person.
#[test]
fn a_crash_loop_is_said_as_one_and_its_last_line_is_kept_up_to_date() {
    let api = |phase: &str, more: serde_json::Value| {
        let mut c = container("api", phase, &[], more);
        c.request.restart = serde_json::from_value(serde_json::json!("Always")).unwrap();
        c
    };
    let down = || api("exited", serde_json::json!({"exit_code": 1}));
    let mut run = Run::opened(awake(), vec![down()]);
    for (w, h) in [(60, 20), (80, 24), (120, 40)] {
        let list = run.text(w, h);
        assert!(
            list.contains("restarting (1)") && !list.contains("exited (1)"),
            "{list}"
        );
    }
    let asked_why = |run: &Run| {
        run.asked
            .iter()
            .filter(|c| matches!(c, Cmd::Why { .. }))
            .count()
    };
    let before = asked_why(&run);
    run.keys("d");
    assert_eq!(asked_why(&run), before + 1);
    let wrote = |line: &str| Msg::WhyLines {
        id: id("api"),
        lines: Ok(vec![format!("2026-12-12T10:00:00Z {line}")]),
    };
    run.send(wrote("cannot reach db:5432"));
    let notice = serde_json::json!({
        "code": "host", "message": "api keeps exiting: exit code 1, 7 times in 13 s",
        "kind": "container-keeps-exiting", "subject": id("api"), "since_ms": NOW,
    });
    run.send(event(EventKind::NeedsYou(
        serde_json::from_value(notice).unwrap(),
    )));
    assert_eq!(
        asked_why(&run),
        before + 2,
        "the engine said something new of it"
    );
    for (w, h) in [(60, 20), (80, 24), (120, 40)] {
        let screen = run.text(w, h);
        let said = screen.split_whitespace().collect::<Vec<_>>().join(" ");
        for wanted in [
            "restarting (1)",
            "It starts again by itself (--restart always).",
            "exit code 1, 7 times in 13 s",
            "cannot reach db:5432",
        ] {
            assert!(said.contains(wanted), "{wanted}: {screen}");
        }
        assert!(!said.contains("Nothing wakes"), "{screen}");
    }
    // It ran and ended again: its log is read again, and what was read stays until then.
    run.send(event(EventKind::Container(Box::new(api(
        "running",
        serde_json::json!({}),
    )))));
    assert_eq!(
        asked_why(&run),
        before + 2,
        "an end is what there is to read for"
    );
    run.send(event(EventKind::Container(Box::new(down()))));
    assert_eq!(asked_why(&run), before + 3);
    assert!(run.text(80, 24).contains("cannot reach db:5432"));
    run.send(wrote("cannot reach db:5433"));
    assert!(run.text(80, 24).contains("cannot reach db:5433"));
}

/// Inspect here and `inspect` typed are one document: the same fields, spelled and ordered the same.
#[test]
fn inspect_shows_the_document_the_command_prints() {
    let mut run = opened(awake());
    run.keys("di");
    let c = run.model.detailed().unwrap();
    let printed = doze_containers_view::document::inspected(c, run.model.here);
    let printed = doze_containers_view::document::text(printed);
    let screen = run.text(200, 200);
    for line in printed.lines() {
        assert!(screen.contains(line), "{line}: {screen}");
    }
    for (w, h) in [(60, 20), (80, 24), (120, 40)] {
        assert!(run.text(w, h).contains("\"dockerState\": \"running\""));
    }
}

/// The whole view shows what a command was given, too: `v` is there for it even with no environment at all.
#[test]
fn a_secret_argument_is_hidden_in_the_whole_view() {
    let command = serde_json::json!(["valkey-server", "--requirepass", "s3cret"]);
    let mut cache = container("cache", "running", &[], serde_json::json!({}));
    cache.request.command = serde_json::from_value(command).unwrap();
    let mut run = Run::opened(awake(), vec![cache]);
    run.keys("di");
    let json = run.text(120, 200);
    assert!(
        json.contains("--requirepass") && !json.contains("s3cret"),
        "{json}"
    );
    assert!(json.contains("v show secrets"), "{json}");
    run.keys("v");
    assert!(run.text(120, 200).contains("s3cret"));
}
