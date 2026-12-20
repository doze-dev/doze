//! Storyboard page 3, boards 10 and 11: the disk and cleaning, and a pull seen on the stream.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
mod support;

use doze_containers_client::control::EventKind;
use doze_containers_tui::{Cmd, Msg, Screen};
use serde_json::{Value, json};
use support::*;

/// Board tui-10: the disk, and cleaning. What would go is on screen before the key that removes it; images go on
/// a yes, volumes on their word typed.
#[test]
fn board_10_disk_and_cleaning() {
    let mut run = opened(awake());
    run.keys(":disk\n").stock(shelf());
    run.assert_screen(
        100,
        "
 dzc › disk                                                       14 GB in use · 5.7 GB reclaimable

 images       ██████████████████████████░░░░  9.8 GB   1.6 GB unused
 volumes      ██████░                         2.6 GB   614 MB unused
 containers   ███                             1.2 GB
 build cache  █                               410 MB
 logs                                         88 MB

 Clean would remove 2 images, 1.6 GB. Volumes are kept.
   legacy/billing:4 1.2 GB · postgres:16 438 MB

 c clean these  v include volumes  : go to  esc back",
    );
    run.asked.clear();
    run.keys("c");
    assert!(
        run.text(100, 12)
            .ends_with(" Remove them?   y remove    n no\n")
    );
    run.keys("x");
    assert_eq!((run.model.ask.clone(), run.asked.len()), (None, 0));
    run.keys("v");
    run.assert_screen(
        100,
        "
 dzc › disk                                                       14 GB in use · 5.7 GB reclaimable

 images       ██████████████████████████░░░░  9.8 GB   1.6 GB unused
 volumes      ██████░                         2.6 GB   614 MB unused
 containers   ███                             1.2 GB
 build cache  █                               410 MB
 logs                                         88 MB

 Clean would remove 2 images, 1.6 GB.
   legacy/billing:4 1.2 GB · postgres:16 438 MB
 Clean would remove 1 volume, 614 MB. A volume is data. This cannot be undone.
   old_pgdata 614 MB

 c clean these  v keep volumes  : go to  esc back",
    );
}

/// Board tui-10's keys: volumes go on their word, typed; then what went is said, with what the engine held before
/// and holds now.
#[test]
fn board_10_cleaning_with_volumes_takes_the_word() {
    let mut run = opened(awake());
    run.keys(":disk\n").stock(shelf()).keys("v");
    run.asked.clear();
    run.keys("cvolume");
    assert!(
        run.text(100, 14)
            .ends_with(" Type the word volumes to go on: volume▏\n")
    );
    run.keys("\n");
    assert_eq!(
        (run.model.ask.clone(), run.asked.len()),
        (None, 0),
        "the wrong word removes nothing"
    );
    run.keys("cvolumes\n");
    assert_eq!(run.asked, [Cmd::Clean { volumes: true }]);
    assert!(run.asked[0].wakes() && !Cmd::Clean { volumes: false }.wakes());
    // What went, and what the engine held before and holds now.
    let went = json!({
        "dry_run": false, "bytes": 2281u64 << 20,
        "images": [{"digest": digest(4), "references": ["legacy/billing:4"], "bytes": 1229u64 << 20},
                   {"digest": digest(5), "references": ["postgres:16"], "bytes": 438u64 << 20}],
        "volumes": [{"name": "old_pgdata", "bytes": 614u64 << 20}],
    });
    run.send(Msg::Cleaned(serde_json::from_value(went).unwrap()));
    let mut after = disk();
    after.images_bytes -= 1667 << 20;
    after.volumes_bytes -= 614 << 20;
    after.reclaimable_bytes = 0;
    let nothing = || {
        serde_json::from_value(json!({"dry_run": true, "bytes": 0, "images": [], "volumes": []}))
            .ok()
    };
    run.stock(Stock {
        images: Vec::new(),
        volumes: Vec::new(),
        disk: after,
        reclaimable: nothing().unwrap(),
    });
    run.assert_screen(
        100,
        "
 dzc › disk                                                          12 GB in use · 0 B reclaimable

 images       ██████████████████████████████  8.2 GB
 volumes      ███████                         2.0 GB
 containers   ████                            1.2 GB
 build cache  █                               410 MB
 logs         █                               88 MB

 Clean would remove nothing: no image and no volume is unused.

 ✓  removed 2 images and 1 volume · 2.2 GB back · 14 GB before, 12 GB now

 v keep volumes  : go to  esc back",
    );
    // With nothing to remove there is no key that cleans.
    run.asked.clear();
    run.keys("c");
    assert_eq!((run.model.ask.clone(), run.asked.len()), (None, 0));
}

fn pull(step: Value) -> Msg {
    event(EventKind::Pull(serde_json::from_value(step).unwrap()))
}

/// Board tui-11: a pull seen on the stream, whoever started it. The engine tells only the client that asked
/// today, so this line never appears until it tells everyone; the seam is held here.
#[test]
fn board_11_a_pull_elsewhere() {
    let mut run = opened(awake());
    assert!(
        !run.text(100, 13).contains("pull"),
        "no pull, no line and no key"
    );
    run.send(pull(
        json!({"step": "resolved", "layers": 6, "bytes": 43_000_000, "reference": "redis:8"}),
    ));
    for (n, state) in [
        (1, "cached"),
        (2, "done"),
        (3, "done"),
        (4, "converting"),
        (5, "fetching"),
    ] {
        run.send(pull(
            json!({"step": "layer", "digest": digest(n), "state": state, "done_bytes": 0}),
        ));
    }
    run.assert_screen(
        100,
        "
 dzc   ● awake 41m · VM 1.1 GB                                                                0.1.0
 3 awake · 1 asleep · 1 failed     ◌ pulling redis:8 · 4 of 6, converting

     NAME           STATE       MEM       ADDRESS                        LAST WOKE BY
 shop · compose
   ● shop-api-1     awake       60 MB     api.shop.containers.doze:8080  -
   · shop-db-1      asleep      [64 MB]   db.shop.containers.doze:5432   a connection 702 ms
   ● shop-web-1     awake       118 MB    web.shop.containers.doze       -
 on their own
   ✗ build-tmp      exited (1)  -         -                              -
   ● happy_kare     awake       9 MB      localhost:8080                 -

 ⏎ how to connect  l logs  s shell  d details  x stop  : go to  ? keys  p pull layers  q quit",
    );
    run.keys("p");
    run.assert_screen(
        100,
        "
 dzc   ● awake 41m · VM 1.1 GB                                                                0.1.0
 3 awake · 1 asleep · 1 failed     ◌ pulling redis:8 · 4 of 6, converting

   010101010101  cached
   020202020202  done
   030303030303  done
   040404040404  converting
   050505050505  fetching
   1 more        waiting

 ⏎ how to connect  l logs  s shell  d details  x stop  : go to  ? keys  p hide layers  q quit",
    );
    run.send(pull(
        json!({"step": "ready", "digest": digest(9), "references": ["redis:8"],
        "platform": {"os": "linux", "architecture": "arm64"},
        "unique_bytes": 41u64 << 20, "shared_bytes": 0, "pulled_ms": NOW}),
    ));
    assert_eq!(
        run.text(100, 4).lines().nth(1),
        Some(" 3 awake · 1 asleep · 1 failed     ● redis:8 ready · 41 MB")
    );
    // It closes itself: five seconds after the image is ready the line and its key are gone.
    assert_eq!(run.model.tick_after_ms(), 1000);
    run.after(5000);
    assert_eq!(
        run.model.pulling(),
        None,
        "the model keeps the pull; the screen no longer says it"
    );
    assert!(!run.text(100, 13).contains("redis") && !run.text(100, 13).contains(" p "));
    assert_eq!(
        run.asked,
        [],
        "following a pull asks the engine for nothing"
    );
}

/// A pull that failed is not left on its way: its notice takes the line away.
#[test]
fn board_11_a_failed_pull_leaves_no_line() {
    let mut run = opened(awake());
    run.send(pull(json!({"step": "resolved", "layers": 2, "bytes": 1})));
    assert!(
        run.text(100, 4)
            .contains("◌ pulling an image · downloading 2 layers, 1 B")
    );
    run.send(event(EventKind::NeedsYou(
        serde_json::from_value(
            json!({"code": "registry", "message": "Pulling x failed: no such image",
            "kind": "pull-failed", "subject": "x", "since_ms": NOW}),
        )
        .unwrap(),
    )));
    assert_eq!(
        run.model.pulling(),
        None,
        "the model keeps the pull; the screen no longer says it"
    );
}

/// Going to a screen and looking at it reads stored state and nothing else; only an answered question removes.
#[test]
fn looking_at_the_shelf_wakes_nothing() {
    let mut run = opened(asleep());
    for view in ["images", "volumes", "disk", "engine", "containers"] {
        run.keys(":")
            .keys(view)
            .keys("\n")
            .stock(shelf())
            .keys("jkgG/x\n\x1b");
        run.after(MIN);
    }
    run.keys("d").stock(shelf()).keys("ei\x1b\x1b");
    assert!(run.asked.is_empty(), "{:?}", run.asked);
    // `:` with a name that is no view goes nowhere; ⌫ on nothing typed leaves the line.
    run.keys(":zzz\n");
    assert_eq!(run.model.screen, Screen::Containers);
    run.keys(":\x7f");
    assert_eq!(run.model.go_to, None);
    // The engine screen says what `status` says.
    run.keys(":engine\n");
    assert!(
        run.text(100, 8)
            .contains("\n engine   · asleep 3h17m · 7.9 MB · 0 running\n")
    );
}
