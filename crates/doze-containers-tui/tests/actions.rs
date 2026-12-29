//! Stop and remove, trouble in the header, the keys and a narrow window.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
mod support;

use doze_containers_client::control::{ContainerPhase, EngineView, EventKind};
use doze_containers_tui::{Ask, Cmd, Msg};
use doze_containers_view::Here;
use doze_containers_view::stack::{Routed, StackVerb};
use serde_json::json;
use support::*;

fn opened() -> Run {
    let mut run = Run::opened(awake(), world());
    run.send(Msg::Stats(stats())).stock(shelf());
    run.asked.clear();
    run
}

/// The row of `name` on the screen.
fn row(run: &Run, name: &str) -> String {
    run.text(100, 13)
        .lines()
        .find(|l| l.contains(name))
        .unwrap_or_default()
        .to_owned()
}

/// Board tui-12: stop. The row stays where it is while its word changes: `stopping…`, then `exited (0)`.
#[test]
fn board_12_stop_keeps_the_row_in_place() {
    let mut run = opened();
    run.keys("G");
    let before = run.text(100, 13);
    let at = before
        .lines()
        .position(|l| l.contains("happy_kare"))
        .unwrap();
    run.keys("x");
    assert_eq!(run.asked, [Cmd::Stop(id("happy_kare"))]);
    assert!(!run.asked[0].wakes());
    assert_eq!(
        row(&run, "happy_kare"),
        "   ● happy_kare     stopping…   9 MB      localhost:8080                 -"
    );
    // The mark turns while it stops; a second x asks for nothing more.
    assert_eq!(run.model.tick_after_ms(), 100);
    run.keys("x");
    assert_eq!(run.asked.len(), 1);
    let mut gone = world()[3].clone();
    gone.phase = ContainerPhase::Exited;
    gone.exit_code = Some(0);
    gone.started_ms = Some(NOW);
    run.send(event(EventKind::Container(Box::new(gone))));
    let after = run.text(100, 13);
    assert_eq!(
        after.lines().nth(at),
        Some("   ○ happy_kare     exited (0)  -         localhost:8080                 -"),
        "the same row, with its new word"
    );
    assert!(
        after.ends_with(
            " l logs  d details  ⌫ remove  X clear 2 stopped  / filter  : go to  ? keys  q quit\n"
        ),
        "{after}"
    );
    assert!(run.model.stopping.is_empty());
    // A stop the engine refuses leaves no row saying that it stops.
    run.keys("gx");
    assert!(row(&run, "shop-api-1").contains("stopping…"));
    run.send(Msg::Refused("the container is already stopped".into()));
    assert!(row(&run, "shop-api-1").contains("awake"));
    // A sleeper is stopped as it is: the key is there, and it wakes nothing.
    run.keys("jx");
    assert_eq!(run.asked.last(), Some(&Cmd::Stop(id("shop-db-1"))));
}

/// The engine measures a volume when its list is read and says 0 of a new one: the question never calls that empty,
/// and says the size as soon as it is measured.
#[test]
fn a_volume_that_was_not_measured_is_not_called_empty() {
    let mut run = opened();
    let mut volumes = run.model.volumes.clone();
    for v in &mut run.model.known.volumes {
        v.bytes = 0;
    }
    let mut gone = world()[3].clone();
    gone.phase = ContainerPhase::Exited;
    gone.exit_code = Some(0);
    run.send(event(EventKind::Container(Box::new(gone))));
    run.keys("G\x7f");
    let asked = " Remove happy_kare? It has an unnamed volume";
    let text = run.text(100, 13);
    assert!(
        text.contains(&format!("{asked} (size not known).")),
        "{text}"
    );
    assert_eq!(run.looked, [Cmd::Volumes]);
    volumes.push(volumes[0].clone());
    volumes.last_mut().unwrap().name = "gone since".into();
    run.send(Msg::Volumes(volumes));
    let text = run.text(100, 13);
    assert!(text.contains(&format!("{asked} (12 MB).")), "{text}");
    run.keys("n:vol\n");
    assert_eq!(run.looked.len(), 2, "the screen of the volumes asks too");
    assert!(!run.text(100, 13).contains("gone since"));
}

/// Board tui-12: remove. Only a stopped container, and only after its question; an unnamed volume of its own is
/// named, with a key that takes it too.
#[test]
fn board_12_remove_asks_and_names_the_volume() {
    let mut run = opened();
    // Running: not asked about, and said why with the key that stops it.
    run.keys("G\x7f");
    assert_eq!((run.model.ask.clone(), run.asked.len()), (None, 0));
    assert_eq!(
        run.text(100, 13).lines().nth(1),
        Some(" happy_kare is awake: stop it first (x)")
    );
    let mut all = world();
    all[3].phase = ContainerPhase::Exited;
    all[3].exit_code = Some(0);
    run.send(event(EventKind::Container(Box::new(all[3].clone()))));
    run.keys("\x7f");
    assert_eq!(
        run.model.ask,
        Some(Ask::Container {
            id: id("happy_kare")
        })
    );
    let asked = run.text(100, 13);
    assert!(
        asked.ends_with(
            "\n Remove happy_kare? It has an unnamed volume (12 MB).\n   y remove, keep the volume    v remove with its volume    n no\n"
        ),
        "{asked}"
    );
    // The size is asked for again as the question opens.
    assert_eq!(run.looked, [Cmd::Volumes]);
    run.keys("n");
    assert_eq!((run.model.ask.clone(), run.asked.len()), (None, 0));
    run.keys("\x7fv");
    assert_eq!(
        run.asked,
        [Cmd::Remove {
            id: id("happy_kare"),
            volumes: true
        }]
    );
    assert!(!run.asked[0].wakes());
    run.send(event(EventKind::ContainerRemoved {
        id: id("happy_kare"),
    }));
    run.after(5000);
    assert!(!run.text(100, 13).contains("happy_kare"));
    // One without a volume has no v: the key does nothing but take the question back.
    run.keys("G\x7f");
    assert_eq!(run.model.selected, Some(id("build-tmp")));
    assert!(
        run.text(100, 13)
            .ends_with("\n Remove build-tmp?\n   y remove    n no\n")
    );
    run.keys("v");
    assert_eq!((run.model.ask.clone(), run.asked.len()), (None, 1));
    run.keys("\x7fy");
    assert_eq!(
        run.asked[1],
        Cmd::Remove {
            id: id("build-tmp"),
            volumes: false
        }
    );
    // A Compose service says that compose brings it back.
    let mut web = world()[0].clone();
    web.phase = ContainerPhase::Exited;
    run.send(event(EventKind::Container(Box::new(web))))
        .keys("gjj\x7f");
    assert!(
        run.text(100, 13)
            .contains("\n Remove shop-web-1? Compose will bring it back on its next up.\n")
    );
}

fn failed() -> EngineView {
    engine(json!({
        "vm": "failed", "running": 0,
        "problem": {"code": "wake-failed", "hint": "move the data folder to an APFS disk, then wake the engine again",
            "message": "the data folder is not on an APFS disk\n~/.doze/containers/data is on \"Backup\" (exFAT)"},
        "needs_you": [{"code": "wake-failed", "kind": "wake-failed", "since_ms": NOW, "details": {"step": "boot"},
            "message": "The containers engine could not wake, at boot: the data folder is not on an APFS disk"}],
    }))
}

/// Board tui-13: trouble, in the same place. The header says the step (from the standing notice: the engine keeps
/// none on a failed view) and the reason; nothing retries by itself, and nothing offers to wake into it.
#[test]
fn board_13_a_failed_wake_in_the_header() {
    let mut run = Run::opened(failed(), vec![db(360 * MIN)]);
    run.assert_screen(
        100,
        "
 dzc   ✗ failed at boot · the data folder is not on an APFS disk                              0.1.0
 ~/.doze/containers/data is on \"Backup\" (exFAT)

     NAME           STATE       MEM       ADDRESS                       LAST WOKE BY
 shop · compose
   · shop-db-1      asleep      [64 MB]   db.shop.containers.doze:5432  a connection 702 ms

 r try again  l logs  d details  x stop  R restart  L engine log  / filter  : go to  ? keys  q quit",
    );
    // An hour passes, the person looks around: nothing asks the engine to try again.
    for _ in 0..60 {
        run.after(MIN);
    }
    // Up from the only container is its group's heading; down is the container again.
    run.keys("jkj\ns");
    assert_eq!(
        run.asked,
        [],
        "⏎ and s do not wake a sleeper into an engine that could not wake"
    );
    run.keys("r");
    assert_eq!(run.asked, [Cmd::WakeEngine], "r is the person choosing to");
    // L reads the engine's own log: a file, so it needs no engine.
    run.keys("L");
    assert_eq!(run.asked.last(), Some(&Cmd::EngineLog));
    run.send(Msg::LogLines {
        skipped: 0,
        id: String::new(),
        lines: vec!["2026-12-06T17:00:00.000Z boot: the data disk is not APFS".into()],
    });
    run.assert_screen(
        100,
        "
 dzc › engine › log                                                                        ✗ failed
 2026-12-06T17:00:00.000Z boot: the data disk is not APFS
 ▏

 f follow off  / search  w wrap  s save to file  g G top bottom  ? keys  esc back",
    );
    run.keys("\x1b");
    assert!(run.model.logs.is_none());
}

/// Board tui-13, another day: nothing answers. What to type is said; `r` connects again and `L` still reads.
#[test]
fn board_13_not_answering() {
    let mut run = opened();
    run.send(Msg::Lost("the engine's socket is gone".into()));
    assert_eq!(
        run.text(100, 13).lines().take(2).collect::<Vec<_>>(),
        [
            format!(
                " dzc   ! not answering · the engine's socket is gone{:>47}",
                "0.1.0"
            )
            .as_str(),
            " trying again by itself · r tries now · start it: dzc wake · check: dzc doctor"
        ]
    );
    assert!(
        run.text(100, 13)
            .ends_with(" r try again  L engine log  / filter  : go to  ? keys  q quit\n")
    );
    // It tries again by itself, and that is all it asks: a key that can do nothing says why.
    run.after(60 * MIN).keys("x\x7fZ\n");
    assert!(
        run.asked.iter().all(|c| matches!(c, Cmd::Reconnect(_))),
        "nothing else is asked of an engine that does not answer: {:?}",
        run.asked
    );
    assert!(!run.asked.is_empty());
    assert!(
        run.text(100, 13)
            .contains("the engine does not answer, so nothing can be asked of it"),
        "{}",
        run.text(100, 13)
    );
    run.asked.clear();
    run.keys("L");
    assert_eq!(run.asked, [Cmd::EngineLog]);
    run.keys("\x1br");
    assert_eq!(run.asked.last(), Some(&Cmd::Reconnect(Some(2))));
}

/// Board tui-14: the sheet of keys leads with the screen's own; any key that does not move in it closes it and does
/// nothing else.
#[test]
fn board_14_the_keys() {
    let mut run = opened();
    run.keys("?");
    run.assert_screen(
        100,
        "
 Containers
  ↑ ↓ j k  move                   z        sleep it               C        copy how to connect
  g G      first, last            x        stop                   /        filter
  ⏎        open, wake, start      R        restart                1…8      sort by a column
  l        logs                   ⌫        remove a stopped one   p        a pull's layers
  s        shell                  X        clear all stopped      ⏎        on a group: open it
  d        details                c        copy its address

 Everywhere
  ^k       find anything          w        wake it                esc      back
  :        go to a view           L        the engine's log       q        back, or quit
  Z        sleep the engine       r        try again              ^c       quit

 Looking wakes nothing. In a pipe: dzc status -w
 esc back",
    );
    run.keys("x");
    assert_eq!(
        (run.model.sheet, run.asked.len()),
        (None, 0),
        "the key closed the sheet and stopped nothing"
    );
    run.keys(":images\n?");
    assert!(run.model.sheet.is_some() && run.text(100, 4).starts_with(" Images"));
    run.keys("q");
    assert!(!run.model.quit);
    // Z: sleeping the engine asks while containers are awake.
    run.keys("\x1bZ");
    assert_eq!(run.model.ask, Some(Ask::SleepEngine));
    assert!(run.text(120, 13).ends_with(
        "\n 3 containers are awake: shop-web-1, shop-api-1, happy_kare.\n Sleeping the engine stops them. Sleep anyway?   y sleep    n no\n"
    ));
    run.keys("n");
    assert_eq!(run.asked.len(), 0);
    run.keys("Zy");
    assert_eq!(run.asked.last(), Some(&Cmd::SleepEngine { force: true }));
}

/// Board tui-14: at 80 columns the table gives up columns in a fixed order (wakes, cpu, for, last woke by), the counts
/// its disk figure, and nothing wraps; narrower still, each address's zone gives way (`db…:5432`), then the memory.
#[test]
fn board_14_eighty_columns() {
    let run = opened();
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

 ⏎ how to connect  l logs  s shell  d details  z sleep  x stop  ? keys  q quit",
    );
    run.assert_screen(
        48,
        "
 dzc   ● awake 41m · VM 1.1 GB            0.1.0
 3 awake · 1 asleep · 1 failed     memory 187 MB

     NAME           STATE       ADDRESS
 shop · compose
   ● shop-api-1     awake       api…:8080
   · shop-db-1      asleep      db…:5432
   ● shop-web-1     awake       web…
 on their own
   ✗ build-tmp      exited (1)  -
   ● happy_kare     awake       :8080

 ⏎ how to connect  l logs  ? keys  q quit",
    );
}

/// `x clear N exited`: offered only when something exited and the selected one has nothing to stop; the question
/// names them, a yes removes each (their volumes kept), anything else takes it back. An exit is said by how it
/// ended.
#[test]
fn x_clears_the_exited_after_naming_them() {
    let mut run = opened();
    let mut killed = world()[3].clone();
    killed.phase = ContainerPhase::Exited;
    killed.exit_code = Some(137);
    run.send(event(EventKind::Container(Box::new(killed))));
    assert!(row(&run, "happy_kare").contains("killed (137)"));
    // On a running row, x stops it, and clearing is not offered.
    run.keys("g");
    assert!(!run.text(100, 13).contains("clear"));
    run.keys("G");
    assert!(run.text(100, 13).contains("X clear 2 stopped"));
    // A second `x` asks nothing: clearing them all is `X`.
    run.keys("x");
    assert_eq!(run.model.ask, None);
    run.keys("X");
    assert!(matches!(run.model.ask, Some(Ask::ClearExited { .. })));
    let asked = run.text(100, 13);
    let question = asked.lines().rev().nth(1).unwrap();
    assert!(
        question.starts_with(" Remove 2 stopped containers: ")
            && question.contains("happy_kare")
            && question.contains("build-tmp")
            && question.ends_with("? Their volumes are kept, other files go."),
        "{asked}"
    );
    assert!(asked.ends_with("\n   y remove them    n no\n"), "{asked}");
    run.keys("n");
    assert_eq!((run.model.ask.clone(), run.asked.len()), (None, 0));
    run.keys("Xy");
    let mut removed: Vec<Cmd> = run.asked.clone();
    removed.sort_by_key(|c| format!("{c:?}"));
    assert_eq!(
        removed,
        [
            Cmd::Remove {
                id: id("build-tmp"),
                volumes: false
            },
            Cmd::Remove {
                id: id("happy_kare"),
                volumes: false
            }
        ]
    );
    assert!(run.asked.iter().all(|c| !c.wakes()));
    // Nothing exited: not offered, and x asks nothing.
    for name in ["happy_kare", "build-tmp"] {
        run.send(event(EventKind::ContainerRemoved { id: id(name) }));
    }
    run.after(5000).keys("G");
    assert!(!run.text(100, 13).contains("clear"));
}

/// The address as every surface says it (docs/addresses.md): a web server opens and copies by its name,
/// with its scheme, and with its published port only while nothing holds doze's front door; a database is reached at
/// its own port, and ⏎ says how to connect instead of opening a browser. `c` asks the engine for nothing.
#[test]
fn a_named_container_opens_and_copies_by_its_name() {
    let web = container(
        "web",
        "running",
        &[(8080, 80)],
        json!({"names": [{"host": "web.containers.doze", "port": 80, "https": false}]}),
    );
    let mut db = container(
        "db",
        "running",
        &[],
        json!({"names": [{"host": "db.containers.doze", "ports": [5432]}]}),
    );
    db.image = "postgres:17".into();
    let mut run = Run::opened(awake(), vec![web.clone(), db.clone()]);
    run.model.here = Here::Fronted;
    run.asked.clear();
    run.keys("j");
    assert!(
        run.text(100, 8).contains("⏎ open web.containers.doze"),
        "{}",
        run.text(100, 8)
    );
    let at = |c: &doze_containers_client::control::ContainerView, here| {
        doze_containers_view::address::of(&c.clone().into(), here).unwrap()
    };
    let address = doze_containers_tui::Address {
        container: "web".into(),
        at: at(&web, Here::Fronted),
        connect: None,
    };
    assert_eq!(address.at.copy, "http://web.containers.doze");
    run.keys("c");
    assert_eq!(run.asked, [Cmd::Copy(address.clone())]);
    assert!(!run.asked.iter().any(Cmd::wakes));
    run.keys("\n");
    assert_eq!(run.asked.last(), Some(&Cmd::Open(address)));
    // Nothing holds the front door: the name takes its published port.
    run.model.here = Here::Ports;
    run.keys("c");
    assert!(
        matches!(run.asked.last(), Some(Cmd::Copy(a)) if a.at.copy == "http://web.containers.doze:8080")
    );
    run.model.here = Here::Fronted;
    run.keys("k");
    let text = run.text(100, 8);
    assert!(
        text.contains("db.containers.doze:5432") && text.contains("⏎ how to connect"),
        "{text}"
    );
    run.keys("\n");
    assert_eq!(
        run.asked.last(),
        Some(&Cmd::Open(doze_containers_tui::Address {
            container: "db".into(),
            at: at(&db, Here::Fronted),
            connect: Some("psql -h db.containers.doze -p 5432 -U postgres".into()),
        }))
    );
}

/// A doze stack's container is its stack's: `x` and Enter ask its daemon, never the engine (which refuses a stop
/// behind the stack's back, and would not tell the stack of a start).
#[test]
fn a_stacks_container_is_turned_off_and_on_by_its_stack() {
    let owned = |name: &str, phase: &str| {
        container(
            name,
            phase,
            &[(8025, 8025)],
            json!({"owner": {"kind": "doze-stack", "stack": "post", "block": "mail"}}),
        )
    };
    let routed = |verb| Routed {
        name: "post-mail".into(),
        stack: "post".into(),
        block: "mail".into(),
        verb,
    };

    let mut run = Run::opened(awake(), vec![owned("post-mail", "running")]);
    assert_eq!(std::mem::take(&mut run.asked), [Cmd::Tell]);
    assert!(run.text(100, 13).contains("x turn off"));
    run.keys("x");
    assert_eq!(
        run.asked,
        [Cmd::TurnOff {
            id: id("post-mail"),
            ask: routed(StackVerb::Off)
        }]
    );
    assert!(row(&run, "post-mail").contains("stopping…"));
    // Removing is refused while it is up, in words that do not promise that turning it off leads to a removal.
    run.send(Msg::StopAnswered {
        id: id("post-mail"),
    });
    run.keys("\x7f");
    assert!(
        run.text(100, 13)
            .contains("post-mail is the stack post's: x turns it off")
    );

    let mut run = Run::opened(awake(), vec![owned("post-mail", "asleep")]);
    assert_eq!(std::mem::take(&mut run.asked), [Cmd::Tell]);
    run.keys("\n");
    assert_eq!(
        run.asked,
        [Cmd::TurnOn {
            ask: routed(StackVerb::On)
        }]
    );
    assert!(run.asked[0].wakes());
}

/// `R` says "restarting" only while that is so: once the container runs again the line says it restarted.
#[test]
fn a_restart_says_when_it_is_done() {
    let mut run = opened();
    run.keys("G");
    let name = run.model.selected().map(|c| c.name.clone()).unwrap();
    run.keys("R");
    assert!(run.text(100, 13).contains(&format!("restarting {name}")));
    let mut back = run.model.selected().cloned().unwrap();
    back.phase = ContainerPhase::Exited;
    run.send(event(EventKind::Container(Box::new(back.view.clone()))));
    assert!(run.text(100, 13).contains(&format!("restarting {name}")));
    back.phase = ContainerPhase::Running;
    run.send(event(EventKind::Container(Box::new(back.view))));
    let after = run.text(100, 13);
    assert!(after.contains(&format!("{name} restarted")), "{after}");
    assert!(!after.contains("restarting"));
}
