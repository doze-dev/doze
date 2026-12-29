//! A container's files on its details (`f`): a folder listed, a file previewed, a copy saved. Reading only, and
//! never with a wake: a sleeping engine's refusal is said with the key that wakes it.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
mod support;

use doze_containers_client::control::{DirListing, VmPhase};
use doze_containers_tui::{Body, Cmd, Folder, Key, Msg, Refusal, Screen};
use doze_containers_view::files::NoText;
use doze_containers_view::top::details::Pane;
use serde_json::{Value, json};
use support::*;

const DAY: i64 = 86_400;

fn entry(name: &str, kind: &str, size: u64, days_ago: i64) -> Value {
    let now = i64::try_from(NOW / 1000).unwrap();
    json!({"name": name, "kind": kind, "size": size, "mode": 420, "mtime_secs": now - days_ago * DAY})
}

fn listing(path: &str, entries: Vec<Value>) -> DirListing {
    let total = entries.len();
    serde_json::from_value(json!({"path": path, "entries": entries, "total": total})).unwrap()
}

/// The top folder of a small image: folders first, a link to a folder, files, a link to a file, a device.
fn root() -> DirListing {
    let mut lib = entry("lib", "link", 7, 30);
    lib["link"] = json!("usr/lib");
    lib["leads_to"] = json!("dir");
    let mut sh = entry("sh", "link", 12, 30);
    sh["link"] = json!("/bin/busybox");
    sh["leads_to"] = json!("file");
    listing(
        "/",
        vec![
            entry("etc", "dir", 4096, 2),
            lib,
            entry("var", "dir", 4096, 0),
            entry(".dockerenv", "file", 0, 2),
            entry("app.log", "file", 1_258_291, 0),
            entry("null", "other", 0, 30),
            sh,
        ],
    )
}

/// The details of `shop-api-1` with its files open, the engine having listed `/`.
fn browsing() -> Run {
    let mut run = Run::opened(awake(), containers());
    run.keys("df");
    answer(&mut run, "/", Ok(root()));
    run
}

fn answer(run: &mut Run, path: &str, answer: Result<DirListing, Refusal>) {
    let id = id("shop-api-1");
    let path = path.to_owned();
    run.send(Msg::Listed { id, path, answer });
}

fn previewed(
    run: &mut Run,
    path: &str,
    size: u64,
    answer: Result<Result<String, NoText>, Refusal>,
) {
    run.send(Msg::Previewed {
        id: id("shop-api-1"),
        path: path.to_owned(),
        size: Some(size),
        answer,
    });
}

fn files_asked(run: &Run) -> Vec<String> {
    let asked = run.asked.iter().filter_map(|c| match c {
        Cmd::Files { path, .. } => Some(path.clone()),
        _ => None,
    });
    asked.collect()
}

#[test]
fn f_on_the_details_lists_the_top_folder_without_waking_anything() {
    let mut run = Run::opened(awake(), containers());
    run.keys("df");
    assert_eq!(files_asked(&run), ["/"]);
    assert!(run.asked.iter().all(|c| !c.wakes()));
    assert!(run.text(80, 24).contains("reading…"));
    answer(&mut run, "/", Ok(root()));
    run.assert_screen(120, "
 dzc › shop-api-1                                                                                           ● awake 41m
 acme/api:1 · compose project shop · created 1 day ago
 ╭─ Files ────────────────────────────────────────────────────────────────────────────────────────────────────────────╮
 │ /                                              read straight from the container's files: nothing here changes them │
 │   NAME                                                                                         SIZE  MODIFIED      │
 │   etc/                                                                                            —  2 days ago    │
 │   lib → usr/lib                                                                                   —  30 days ago   │
 │   var/                                                                                            —  just now      │
 │   .dockerenv                                                                                    0 B  2 days ago    │
 │   app.log                                                                                    1.2 MB  just now      │
 │   null                                                                                               30 days ago   │
 │   sh → /bin/busybox                                                                                  30 days ago   │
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
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 ╰────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯

 ⏎ open folder  r read again  esc facts  ^k find anything");
}

#[test]
fn a_window_of_eighty_keeps_the_size_and_the_time_and_a_narrow_one_only_the_size() {
    let mut run = browsing();
    run.keys("jjjj");
    run.assert_screen(
        80,
        "
 dzc › shop-api-1                                                   ● awake 41m
 acme/api:1 · compose project shop · created 1 day ago
 /          read straight from the container's files: nothing here changes them
   NAME                                                     SIZE  MODIFIED
   etc/                                                        —  2 days ago
   lib → usr/lib                                               —  30 days ago
   var/                                                        —  just now
   .dockerenv                                                0 B  2 days ago
   app.log                                                1.2 MB  just now
   null                                                           30 days ago
   sh → /bin/busybox                                              30 days ago












 ⏎ preview  s save a copy  r read again  esc facts",
    );
    run.assert_screen(
        44,
        "
 dzc › shop-api-1               ● awake 41m
 acme/api:1 · compose project shop · create…
 /
   NAME                                 SIZE
   etc/                                    —
   lib → usr/lib                           —
   var/                                    —
   .dockerenv                            0 B
   app.log                            1.2 MB
   null
   sh → /bin/busybox




 ⏎ preview  s save a copy  esc facts",
    );
}

#[test]
fn enter_goes_into_a_folder_and_backspace_comes_up_onto_it() {
    let mut run = browsing();
    run.keys("jj\n");
    assert_eq!(files_asked(&run), ["/", "/var"]);
    answer(
        &mut run,
        "/var",
        Ok(listing("/var", vec![entry("log", "dir", 4096, 0)])),
    );
    run.keys("\n");
    answer(&mut run, "/var/log", Ok(listing("/var/log", vec![])));
    run.assert_screen(
        80,
        "
 dzc › shop-api-1                                                   ● awake 41m
 acme/api:1 · compose project shop · created 1 day ago
 /var/log   read straight from the container's files: nothing here changes them

 This folder is empty.






 ⌫ up  r read again  esc facts",
    );
    run.keys("\x7f\x7f");
    assert_eq!(files_asked(&run), ["/", "/var", "/var/log", "/var", "/"]);
    answer(&mut run, "/", Ok(root()));
    // Back at the top, on the folder come from.
    assert_eq!(run.model.files.as_ref().unwrap().row, 2);
    run.keys("\x7f");
    assert!(
        run.text(80, 12)
            .contains("this is the top folder of the container")
    );
    assert_eq!(files_asked(&run).len(), 5);
}

#[test]
fn a_link_to_a_folder_is_listed_where_it_leads() {
    let mut run = browsing();
    run.keys("j\n");
    assert_eq!(files_asked(&run).last().unwrap(), "/lib");
    // The engine follows the link inside the container and says where it found the folder.
    let found = listing("/usr/lib", vec![entry("libc.so.6", "file", 2_000_000, 30)]);
    answer(&mut run, "/lib", Ok(found));
    assert!(run.text(80, 12).contains(" /usr/lib"));
    run.keys("\x7f");
    assert_eq!(files_asked(&run).last().unwrap(), "/usr");
}

#[test]
fn a_text_file_is_shown_with_its_long_lines_cut_and_scrolls() {
    let mut run = browsing();
    run.keys("jjjj\n");
    assert!(run.asked.contains(&Cmd::Preview {
        id: id("shop-api-1"),
        path: "/app.log".into()
    }));
    let text: String = (1..=40)
        .map(|n| {
            format!(
                "line {n}\t{}\n",
                "GET /orders/with/a/long/path ".repeat(n % 5)
            )
        })
        .collect();
    previewed(&mut run, "/app.log", 4321, Ok(Ok(text)));
    run.model.size = Some((80, 16));
    run.keys("jjj");
    run.assert_screen(
        80,
        "
 dzc › shop-api-1                                                   ● awake 41m
 acme/api:1 · compose project shop · created 1 day ago
 /app.log                                                                4.2 KB
 line 4    GET /orders/with/a/long/path GET /orders/with/a/long/path GET /orde…
 line 5
 line 6    GET /orders/with/a/long/path
 line 7    GET /orders/with/a/long/path GET /orders/with/a/long/path
 line 8    GET /orders/with/a/long/path GET /orders/with/a/long/path GET /orde…
 line 9    GET /orders/with/a/long/path GET /orders/with/a/long/path GET /orde…
 line 10
 line 11    GET /orders/with/a/long/path
 line 12    GET /orders/with/a/long/path GET /orders/with/a/long/path
 line 13    GET /orders/with/a/long/path GET /orders/with/a/long/path GET /ord…
 line 14    GET /orders/with/a/long/path GET /orders/with/a/long/path GET /ord…
 … 3 above, 26 below · j k scroll
 s save a copy  g G top bottom  esc files",
    );
    // An escape sequence in a file never reaches the terminal.
    previewed(
        &mut run,
        "/app.log",
        9,
        Ok(Ok("\u{1b}[31mred\u{1b}[0m\n".into())),
    );
    let shown = run.text(80, 16);
    assert!(shown.contains(" red") && !shown.contains('\u{1b}'));
    run.keys("\x1b");
    assert!(run.model.files.as_ref().unwrap().preview.is_none());
    assert!(matches!(
        run.model.screen,
        Screen::Details {
            pane: Pane::Files,
            ..
        }
    ));
}

#[test]
fn a_binary_file_and_one_too_big_say_so_with_their_size_and_how_to_save() {
    let mut run = browsing();
    run.keys("jjjj\n");
    previewed(
        &mut run,
        "/app.log",
        1_258_291,
        Ok(Err(NoText::TooBig(1_258_291))),
    );
    run.assert_screen(
        80,
        "
 dzc › shop-api-1                                                   ● awake 41m
 acme/api:1 · compose project shop · created 1 day ago
 /app.log

 app.log · 1.2 MB

 This file is 1.2 MB, larger than the 256 KB a preview shows.
 s saves a copy to the folder this was started in.



 s save a copy  g G top bottom  esc files",
    );
    previewed(&mut run, "/app.log", 2048, Ok(Err(NoText::Binary)));
    let shown = run.text(80, 12);
    assert!(shown.contains("app.log · 2.0 KB"), "{shown}");
    assert!(shown.contains("This file is binary, so it is not shown."));
    assert!(shown.contains("s saves a copy to the folder this was started in."));
    // A device is not read at all: nothing is asked for it, and there is nothing to save.
    let mut run = browsing();
    run.keys("jjjjj\n");
    assert!(!run.asked.iter().any(|c| matches!(c, Cmd::Preview { .. })));
    let shown = run.text(80, 12);
    assert!(shown.contains("This is not a regular file, so there is nothing to show."));
    run.keys("s");
    assert!(!run.asked.iter().any(|c| matches!(c, Cmd::SaveFile { .. })));
}

#[test]
fn a_sleeping_engine_is_not_woken_to_look_and_w_is_the_persons() {
    let mut run = Run::opened(asleep(), vec![db(125 * MIN)]);
    run.keys("df");
    let db = id("shop-db-1");
    let refused = |run: &mut Run| {
        run.send(Msg::Listed {
            id: db.clone(),
            path: "/".into(),
            answer: Err(Refusal::Asleep),
        });
    };
    refused(&mut run);
    assert!(run.asked.iter().all(|c| !c.wakes()));
    run.assert_screen(
        80,
        "
 dzc › shop-db-1                                                  · asleep 2h5m
 postgres:17 · compose project shop · created 1 day ago
 /

 Containers is asleep: wake it to browse the files of shop-db-1.

 Looking never wakes it. Wake starts the engine only: shop-db-1 stays as it is.




 w wake the engine  r try again  esc facts",
    );
    run.assert_screen(
        40,
        "
 dzc › shop-db-1          · asleep 2h5m
 postgres:17 · compose project shop · c…
 /

 Containers is asleep: wake it to
 browse the files of shop-db-1.

 Looking never wakes it. Wake starts
 the engine only: shop-db-1 stays as it
 is.



 w wake the engine  esc facts",
    );
    run.keys("w");
    assert_eq!(run.asked.last(), Some(&Cmd::WakeEngine));
    // The engine wakes: what was asked is asked again, once, and still without a wake of its own.
    let before = files_asked(&run).len();
    run.send(Msg::Status(awake()));
    assert_eq!(files_asked(&run).len(), before + 1);
    assert_eq!(run.model.files.as_ref().unwrap().folder, Folder::Reading);
    // An engine that says it is awake and still refuses is not asked in a loop.
    refused(&mut run);
    run.send(Msg::Tick).send(Msg::Tick);
    assert_eq!(files_asked(&run).len(), before + 1);
    assert_eq!(run.model.vm(), Some(VmPhase::Awake));
}

#[test]
fn what_the_engine_refuses_is_said_in_its_own_words() {
    // A stopped container, a folder that may not be read, a disk that fails: each as the engine says it.
    let mut run = Run::opened(awake(), containers());
    run.keys("jjjdf");
    let stopped = id("build-tmp");
    assert!(matches!(&run.model.screen, Screen::Details { id, .. } if *id == stopped));
    run.send(Msg::Listed {
        id: stopped,
        path: "/".into(),
        answer: Err(Refusal::Said(
            "container build-tmp has no root to read: its image was removed".into(),
        )),
    });
    run.assert_screen(
        80,
        "
 dzc › build-tmp                                                ✗ exited (1) 3h
 nginx · created 1 day ago
 /

 / could not be read.

 container build-tmp has no root to read: its image was removed




 r try again  esc facts",
    );
    let mut run = browsing();
    run.keys("\n");
    let denied = "open /etc: permission denied (os error 13), which is a long reason that goes on past the window's edge and is not cut";
    answer(&mut run, "/etc", Err(Refusal::Said(denied.into())));
    let shown = run.text(60, 14);
    assert!(shown.contains("/etc could not be read."), "{shown}");
    assert!(
        shown
            .replace("\n     ", "")
            .replace('\n', "")
            .contains("and is not cut"),
        "{shown}"
    );
    // `r` asks again; ⌫ still goes up.
    run.keys("r");
    assert_eq!(files_asked(&run).last().unwrap(), "/etc");
    assert_eq!(run.model.files.as_ref().unwrap().folder, Folder::Reading);
}

#[test]
fn an_engine_from_before_files_says_how_to_update_it() {
    let mut run = Run::opened(awake(), containers());
    run.keys("df");
    answer(&mut run, "/", Err(Refusal::TooOld));
    let shown = run.text(80, 12);
    assert!(shown.contains("This engine is too old to show a container's files."));
    assert!(shown.contains("Update it with dzc install, then press r."));
}

#[test]
fn a_folder_the_engine_cut_short_says_how_many_are_not_shown() {
    let mut run = browsing();
    let many: Vec<Value> = (0..2000)
        .map(|n| entry(&format!("part-{n:05}.parquet"), "file", 1 << 20, 1))
        .collect();
    let mut cut = listing("/var", many);
    cut.total = 5120;
    run.keys("jj\n");
    answer(&mut run, "/var", Ok(cut));
    run.keys("G");
    run.assert_screen(
        80,
        "
 dzc › shop-api-1                                                   ● awake 41m
 acme/api:1 · compose project shop · created 1 day ago
 /var       read straight from the container's files: nothing here changes them
   NAME                                                     SIZE  MODIFIED
   part-01995.parquet                                     1.0 MB  1 day ago
   part-01996.parquet                                     1.0 MB  1 day ago
   part-01997.parquet                                     1.0 MB  1 day ago
   part-01998.parquet                                     1.0 MB  1 day ago
   part-01999.parquet                                     1.0 MB  1 day ago
   ↑ 1995 more
   showing the first 2000 of 5120 entries · 3,120 not shown
 ⏎ preview  s save a copy  ⌫ up  r read again  esc facts",
    );
}

#[test]
fn an_empty_folder_says_so_and_a_long_name_is_cut_not_wrapped() {
    let mut run = browsing();
    run.keys("\n");
    answer(&mut run, "/etc", Ok(listing("/etc", vec![])));
    assert!(run.text(80, 12).contains(" This folder is empty."));
    let long = "a-very-long-name-that-a-build-tool-wrote-with-a-hash-0123456789abcdef0123456789abcdef.tar.gz";
    let deep = format!("/etc/{}", "nested-folder/".repeat(8));
    let entries = vec![
        entry(long, "file", 123_456_789, 3),
        entry("short", "file", 1, 3),
    ];
    run.keys("r");
    answer(&mut run, "/etc", Ok(listing(&deep, entries)));
    run.assert_screen(
        64,
        "
 dzc › shop-api-1                                   ● awake 41m
 acme/api:1 · compose project shop · created 1 day ago
 /etc/nested-folder/nested-folde…r/nested-folder/nested-folder/
   NAME                                     SIZE  MODIFIED
   a-very-long-name-…789abcdef.tar.gz     118 MB  3 days ago
   short                                     1 B  3 days ago



 ⏎ preview  s save a copy  ⌫ up  r read again  esc facts",
    );
    run.assert_screen(
        34,
        "
 dzc › shop-api-1     ● awake 41m
 acme/api:1 · compose project sho…
 /etc/nested-fold…/nested-folder/
   NAME
   a-very-long-nam…89abcdef.tar.gz
   short



 ⏎ preview  esc facts",
    );
    for width in [34_u16, 64, 80, 120] {
        let shown = run.text(width, 18);
        assert!(shown.contains("short"), "{width}: {shown}");
        assert!(
            shown
                .lines()
                .all(|l| l.chars().count() <= usize::from(width))
        );
    }
}

#[test]
fn s_saves_a_copy_of_a_file_and_says_what_the_edge_did() {
    let mut run = browsing();
    // A folder is not saved: said, and nothing asked.
    run.keys("s");
    assert!(
        run.text(100, 12)
            .contains("etc is a folder: ⏎ opens it, and only a file is saved")
    );
    assert!(!run.asked.iter().any(|c| matches!(c, Cmd::SaveFile { .. })));
    run.keys("jjjjs");
    let save = Cmd::SaveFile {
        id: id("shop-api-1"),
        name: "shop-api-1".into(),
        path: "/app.log".into(),
    };
    assert_eq!(run.asked.last(), Some(&save));
    assert!(!save.wakes());
    assert!(run.text(80, 12).contains(" saving app.log…"));
    run.send(Msg::Said("saved app.log to ~/code/shop · 1.2 MB".into()));
    run.assert_screen(
        80,
        "
 dzc › shop-api-1                                                   ● awake 41m
 saved app.log to ~/code/shop · 1.2 MB
 /          read straight from the container's files: nothing here changes them
   NAME                                                     SIZE  MODIFIED
   etc/                                                        —  2 days ago
   lib → usr/lib                                               —  30 days ago
   var/                                                        —  just now
   .dockerenv                                                0 B  2 days ago
   app.log                                                1.2 MB  just now
   null                                                           30 days ago
   sh → /bin/busybox                                              30 days ago
 ⏎ preview  s save a copy  r read again  esc facts",
    );
    // From the preview too, and what failed is said in place of what was saved.
    run.keys("\ns");
    assert_eq!(run.asked.last(), Some(&save));
    let changed = doze_containers_view::files::CHANGED;
    run.send(Msg::Refused(changed.into()));
    assert!(run.text(100, 12).contains(changed));
}

#[test]
fn the_search_box_opens_the_files_of_a_container_by_name() {
    let mut run = Run::opened(awake(), containers());
    run.send(Msg::Key(Key::Jump));
    for c in "files web".chars() {
        run.send(Msg::Key(Key::Char(c)));
    }
    assert!(run.text(100, 30).contains("Files of shop-web-1"));
    run.send(Msg::Key(Key::Enter));
    let web = id("shop-web-1");
    assert!(
        matches!(&run.model.screen, Screen::Details { id, pane: Pane::Files, .. } if *id == web)
    );
    assert_eq!(
        run.asked.last(),
        Some(&Cmd::Files {
            id: web,
            path: "/".into()
        })
    );
}

#[test]
fn an_answer_for_a_folder_already_left_changes_nothing_and_leaving_drops_the_pane() {
    let mut run = browsing();
    run.keys("\n");
    // The answer for `/` comes again, late: the folder asked for now is `/etc`.
    answer(&mut run, "/", Ok(root()));
    assert_eq!(run.model.files.as_ref().unwrap().folder, Folder::Reading);
    answer(
        &mut run,
        "/etc",
        Ok(listing("/etc", vec![entry("hosts", "file", 174, 0)])),
    );
    run.keys("\n");
    previewed(
        &mut run,
        "/etc/passwd",
        10,
        Ok(Ok("not the file asked for\n".into())),
    );
    let open = run.model.files.as_ref().unwrap().preview.as_ref().unwrap();
    assert_eq!(open.body, Body::Reading);
    // The other containers' files open at their own top; esc leaves the file, then the pane, then the details.
    run.keys("]");
    assert_eq!(run.model.files.as_ref().unwrap().path, "/");
    assert_ne!(run.model.files.as_ref().unwrap().id, id("shop-api-1"));
    run.keys("\x1b");
    assert!(matches!(
        run.model.screen,
        Screen::Details {
            pane: Pane::Facts,
            ..
        }
    ));
    assert_eq!(run.model.files, None);
    // The keys that act on the container are not the files pane's: `x` there stops nothing.
    run.keys("fx");
    assert!(
        !run.asked
            .iter()
            .any(|c| matches!(c, Cmd::Stop(_) | Cmd::TurnOff { .. }))
    );
}

#[test]
fn the_sheet_of_keys_and_the_details_name_the_files_keys() {
    let mut run = Run::opened(awake(), containers());
    run.keys("d");
    assert!(run.text(120, 30).contains(" f files "));
    run.keys("?");
    let sheet = run.text(120, 30);
    assert!(sheet.contains("f        files"), "{sheet}");
    // On the files, theirs.
    run.keys("\x1bf?");
    let sheet = run.text(120, 30);
    for said in ["open, preview", "the folder above", "save a copy"] {
        assert!(sheet.contains(said), "{said}\n{sheet}");
    }
}
