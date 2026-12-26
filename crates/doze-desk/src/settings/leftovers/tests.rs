//! Left behind, against made-up machines: a temporary home and a resolver folder of its own. Nothing here reads or touches
//! the real machine's processes, routes or keychain: the daemons are made up, and hands that only note what they are asked
//! get their pids.

use std::path::{Path, PathBuf};

use super::*;
use crate::settings::record::Record;

/// The mark a made-up daemon has.
pub(super) fn mark_of(pid: u32) -> String {
    format!("{pid}.5")
}

/// The id a list has for a daemon.
pub(super) fn id_of(pid: u32) -> String {
    format!("pid:{pid}:{}", mark_of(pid))
}

/// A made-up folder whose daemon serves a project that is gone.
fn daemon(pid: u32, folder: &str) -> StateDir {
    StateDir {
        dir: format!("/h/projects/{folder}-1").into(),
        project: Some(format!("/work/{folder}").into()),
        gone: true,
        runs: Runs::Daemon {
            pid,
            mark: mark_of(pid),
        },
        up: "up 3h".into(),
        services: vec!["api".into(), "db".into()],
        ..StateDir::default()
    }
}

struct World {
    _home: tempfile::TempDir,
    home: PathBuf,
    resolver: tempfile::TempDir,
}

fn world() -> World {
    let home = tempfile::tempdir().unwrap();
    let h = home.path().to_path_buf();
    // A listed stack, an orphan folder with some data, and the authority.
    std::fs::create_dir_all(h.join("projects/shop")).unwrap();
    std::fs::write(h.join("projects/shop/project.json"), "{}").unwrap();
    std::fs::create_dir_all(h.join("projects/p5-1a2b3c4d/data")).unwrap();
    std::fs::write(h.join("projects/p5-1a2b3c4d/data/x"), vec![0_u8; 2048]).unwrap();
    std::fs::create_dir_all(h.join("ca")).unwrap();
    std::fs::write(h.join("ca/root.crt"), "x").unwrap();
    let rec = serde_json::json!({"stale.test": [h.join("nowhere")], "elsewhere.test": [h.join("nowhere")]});
    std::fs::write(h.join("routes.json"), rec.to_string()).unwrap();
    let resolver = tempfile::tempdir().unwrap();
    std::fs::write(resolver.path().join("stale.test"), ours()).unwrap();
    std::fs::write(
        resolver.path().join("elsewhere.test"),
        "nameserver 10.0.0.1\n",
    )
    .unwrap();
    World {
        _home: home,
        home: h,
        resolver,
    }
}

/// A route file as doze writes one: to this zone's resolver, on its port.
pub(super) fn ours() -> String {
    let addr = doze_names::resolver_addr();
    let port = addr.rsplit_once(':').map_or("53", |(_, p)| p).to_owned();
    format!("nameserver 127.0.0.1\nport {port}\n")
}

/// The record under a test home, its route files in a folder of its own.
pub(super) fn routes_of(home: &Path, resolver: &Path) -> doze_names::routes::Routes {
    doze_names::routes::Routes::with_resolver_dir(home, resolver)
}

/// Whether the record still lists a domain.
fn recorded(home: &Path, d: &str) -> bool {
    doze_names::routes::Routes::open(home)
        .recorded()
        .iter()
        .any(|x| x == d)
}

/// The machine, and two made-up daemons.
fn look(w: &World) -> Machine {
    let mut m = gather_with(&routes_of(&w.home, w.resolver.path()));
    m.dirs
        .extend([daemon(101, "gone"), daemon(102, "gone too")]);
    m.admin = true;
    m
}

#[test]
fn finds_what_no_stack_holds() {
    let w = world();
    let items = find(&look(&w));
    let ids: Vec<&str> = items.iter().map(|l| l.id.as_str()).collect();
    // The two daemons; the unlisted folder; the route that is doze's, not the one that points elsewhere. Never the
    // authority.
    assert_eq!(ids.len(), 4, "{ids:?}");
    assert_eq!(ids[0], id_of(101));
    assert_eq!(
        items[0].what,
        "a stack's daemon, for a project folder that is gone or moved"
    );
    assert_eq!(items[0].detail, "pid 101 · /work/gone · up 3h");
    assert_eq!(ids[1], id_of(102));
    assert!(
        ids[2].starts_with("dir:")
            && Path::new(ids[2].trim_start_matches("dir:")).ends_with("projects/p5-1a2b3c4d")
    );
    let said = "2 KB · from a project called p5; an older doze did not note where. If you still have the project, keep this · ";
    assert!(
        items[2].danger && items[2].detail.starts_with(said),
        "{items:?}"
    );
    assert_eq!(ids[3], "route:stale.test");
    assert_eq!(items[3].action, "Remove (one password)");
    assert_eq!(counts(&items), (3, 1));
    assert_eq!(
        summary(&items),
        "4 things stacks left behind, out of step with doze"
    );
    assert_eq!(kinds(&items), ["daemon", "state", "route"]);
}

/// What a person needs to tell whether the data is still wanted.
#[test]
fn data_says_of_whom_it_is_and_when_it_was_used() {
    let w = world();
    let of = |d: StateDir| StateDir {
        dir: w.home.join("projects/p5-1a2b3c4d"),
        size: "2 KB".into(),
        ..d
    };
    let gone = StateDir {
        project: Some("/work/p5".into()),
        gone: true,
        ..StateDir::default()
    };
    let unplaced = StateDir {
        name: "p5".into(),
        used: "21d ago".into(),
        ..StateDir::default()
    };
    let remnant = StateDir {
        remnant: true,
        ..unplaced.clone()
    };
    for (d, want) in [
        (gone, "of /work/p5, which is gone or moved"),
        (
            unplaced,
            "from a project called p5, last used 21d ago; an older doze",
        ),
        (remnant, "the rest of a folder whose deletion was cut short"),
    ] {
        let m = Machine {
            dirs: vec![of(d)],
            ..Machine::default()
        };
        let items = find(&m);
        assert!(items[0].detail.contains(want), "{want}: {items:?}");
    }
    let run = w.home.join("projects/p5-1a2b3c4d/run");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::write(run.join("doze.log"), "x").unwrap();
    let m = gather_with(&routes_of(&w.home, w.resolver.path()));
    let d = m.dirs.iter().find(|d| !d.listed).unwrap();
    assert_eq!((d.name.as_str(), d.used.ends_with(" ago")), ("p5", true));
}

/// A row's button does nothing at once: what will end is said first. A route's opens the run sheet, which shows it.
#[test]
fn a_stop_and_a_deletion_ask_first_and_say_what_ends() {
    let w = world();
    let mut m = look(&w);
    m.dirs.push(StateDir {
        services: Vec::new(),
        ..daemon(103, "bare")
    });
    let asks: Vec<String> = find(&m).into_iter().map(|l| l.ask).collect();
    assert_eq!(
        asks,
        [
            "This stops the daemon of /work/gone and every service it runs (api, db). Data stays.",
            "This stops the daemon of /work/gone too and every service it runs (api, db). Data stays.",
            "This stops the daemon of /work/bare and every service it runs. Data stays.",
            "This deletes 2 KB of data for good.",
            "",
        ]
    );
    let steps = plan_clear(&cleaned_up(&find(&m)), &m);
    assert!(steps[0].what().contains("(api, db)"), "{steps:?}");
}

/// Clean up, as its button does it: all of the list but the data.
fn clean_up(m: &Machine, hands: &mut Record) -> Cleared {
    clear_these(&cleaned_up(&find(m)), m, hands)
}

fn stopped(pid: u32, folder: &str) -> String {
    format!("stop {pid} {} in /h/projects/{folder}-1", mark_of(pid))
}

#[test]
fn clean_up_leaves_data_and_asks_once_for_the_routes() {
    let w = world();
    let mut hands = Record::default();
    let done = clean_up(&look(&w), &mut hands);
    assert!(!done.bad, "{done:?}");
    assert_eq!(done.said, "cleaned up what was left behind");
    // Every route in one prompt; neither the authority nor data is part of it.
    let (admin, rest): (Vec<&String>, Vec<&String>) =
        hands.asked.iter().partition(|a| a.starts_with("admin"));
    assert_eq!(admin.len(), 1, "{:?}", hands.asked);
    assert!(!admin[0].contains("certificate"));
    assert_eq!(rest, [&stopped(101, "gone"), &stopped(102, "gone too")]);
    assert!(!recorded(&w.home, "stale.test"));
}

/// A daemon that stopped and left something running is not said to be gone with all it ran.
#[test]
fn what_still_runs_after_a_stop_is_said() {
    let w = world();
    let mut hands = Record {
        stays: vec![7, 9],
        ..Record::default()
    };
    let done = clear(&id_of(101), &look(&w), &mut hands);
    assert!(done.bad);
    assert_eq!(
        done.said,
        "pid 101 has stopped, but it left pid 7, 9 running"
    );
}

#[test]
fn one_at_a_time_and_only_while_it_is_still_left_behind() {
    let w = world();
    let m = look(&w);
    let mut hands = Record::default();
    let old = find(&m).into_iter().find(|l| l.kind == "state").unwrap();
    let done = clear(&old.id, &m, &mut hands);
    assert!(done.said.starts_with("deleted "), "{done:?}");
    // Neither a pid that is not a leftover, nor one with another mark: the system hands a dead process's number to the
    // next one.
    for old in ["pid:104:104.5", "pid:101", "pid:101:", "pid:101:4.2"] {
        let done = clear(old, &m, &mut hands);
        assert!(done.bad && done.said.contains("no longer left behind"));
    }
    assert!(!hands.asked.iter().any(|a| a.starts_with("stop")));
    // A listed stack's folder is never a leftover.
    let listed = format!("dir:{}", w.home.join("projects/shop").display());
    assert!(clear(&listed, &m, &mut hands).bad);
    // A cancelled prompt removes nothing and says so.
    let mut no = Record {
        cancel: true,
        ..Record::default()
    };
    let done = clear("route:stale.test", &m, &mut no);
    assert_eq!(done.said, "cancelled; nothing was removed");
    assert!(recorded(&w.home, "stale.test"));
}

#[test]
fn without_a_prompt_the_machine_parts_say_how() {
    let w = world();
    let mut m = look(&w);
    m.admin = false;
    let items = find(&m);
    assert_eq!(
        items.iter().find(|l| l.kind == "route").unwrap().action,
        "Remove"
    );
    let done = clear("route:stale.test", &m, &mut Record::default());
    assert!(done.bad && done.said.contains("doze doctor --fix"));
}

#[test]
fn a_shown_clean_up_touches_only_what_it_showed() {
    let w = world();
    let m = look(&w);
    let all = cleaned_up(&find(&m));
    assert_eq!(chosen(&all, &m), all);
    // One that a list had and that has gone since is not taken, nor one found since.
    let shown = [id_of(101), id_of(7)];
    assert_eq!(chosen(&shown, &m), [id_of(101)]);
    assert_eq!(plan_clear(&shown, &m).len(), 1);
    assert!(
        !all.iter().any(|id| id.starts_with("dir:")),
        "data is never in Clean up"
    );
    // Shown: the two daemons. Routes or the authority found since are not touched.
    let mut hands = Record::default();
    let done = clear_these(&[id_of(101), id_of(102)], &m, &mut hands);
    assert!(!done.bad, "{done:?}");
    assert_eq!(
        hands.asked,
        [stopped(101, "gone"), stopped(102, "gone too")]
    );
    let mut none = Record::default();
    assert_eq!(
        clear_these(&[], &m, &mut none).said,
        "nothing was left behind to clear"
    );
    assert!(none.asked.is_empty());
}

/// doze's authority is never left behind (owner, 2026-12-13: the `.doze` names are primary), with no stack declaring a
/// domain and whatever `DOZE_ZONE` says: neither the list, Clean up, its plan nor a clear by id touches it (2026-11-28:
/// Clean up deleted a working, trusted one, and https:// names failed until it was made and trusted again).
#[test]
fn the_names_authority_is_never_left_behind() {
    let w = world();
    let m = look(&w);
    assert!(
        !find(&m).iter().any(|l| l.kind == "authority"),
        "{:?}",
        find(&m)
    );
    assert!(
        !plan_clear(&cleaned_up(&find(&m)), &m)
            .iter()
            .any(|p| p.what().contains("certificate authority")),
        "Clean up plans nothing for the authority"
    );
    let mut hands = Record::default();
    let done = clean_up(&m, &mut hands);
    assert!(!done.bad, "{done:?}");
    assert!(
        !hands
            .asked
            .iter()
            .any(|a| a.contains("certificate") || a.contains("/ca")),
        "{:?}",
        hands.asked
    );
    let done = clear("ca:", &m, &mut hands);
    assert!(
        done.bad && done.said.contains("no longer left behind"),
        "{done:?}"
    );
}
