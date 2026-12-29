use super::super::blocks::merged;
use super::*;
use doze_control::{DataView, ShareProject};
use doze_daemon::container::VOLUME_LABEL;

fn folder(tag: &str) -> PathBuf {
    let at = std::env::temp_dir().join(format!("dz-copied-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&at);
    std::fs::create_dir_all(&at).unwrap();
    at
}

fn app(data: &Path) -> Vec<Block> {
    let view = DataView {
        name: "notes".into(),
        kind: "app".into(),
        folder: data.to_string_lossy().into_owned(),
        ..DataView::default()
    };
    merged(vec![view], |_| Ok(Vec::new())).unwrap()
}

/// Nobody was asked about data that came after the question.
#[test]
fn data_that_appears_once_it_is_held_is_not_replaced() {
    let dir = folder("appears");
    let data = dir.join("notes");
    let mut was = app(&data);
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("note"), "new").unwrap();
    let not = still(&mut was, app(&data), &dir, true).unwrap_err();
    let why = not.notes.join(" ");
    assert!(
        why.contains("there is data in data now, and there was none"),
        "{why}"
    );
    // A backup takes it along.
    still(&mut was, app(&data), &dir, false).unwrap();
    assert_eq!(was[0].bytes(), 3);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_project_that_joins_once_it_is_held_is_not_overrun() {
    let of = |projects: &[&str]| {
        let own = DataView {
            name: "db".into(),
            kind: "shared".into(),
            container: "postgres-18".into(),
            ..DataView::default()
        };
        let used_by = projects.iter().map(|p| ShareProject {
            name: (*p).into(),
            dir: format!("/{p}"),
        });
        let theirs = DataView {
            name: "postgres-18".into(),
            kind: "container".into(),
            used_by: used_by.collect(),
            ..DataView::default()
        };
        merged(vec![own], |_| Ok(vec![theirs])).unwrap()
    };
    let project = Path::new("/market");
    let mut was = of(&["shop"]);
    still(&mut was, of(&["shop", "market"]), project, true).unwrap();
    let not = still(&mut was, of(&["shop", "market", "post"]), project, true).unwrap_err();
    let why = not.notes.join(" ");
    assert!(why.contains("the project post uses it now too"), "{why}");
}

/// doze.hcl went back to 16 after 17 wrote the data, and nothing started since.
#[test]
fn a_copy_names_the_image_that_wrote_the_data() {
    let dir = folder("writer");
    let mut b = Block::for_tests("db", "container", "postgres:16");
    b.data.folder = dir.to_string_lossy().into_owned();
    b.data.digest = "sha256:of16".into();
    b.data.volumes = vec![doze_control::DataVolume {
        name: "data".into(),
        volume: "shop-db-data".into(),
        there: true,
        labels: [(VOLUME_LABEL.to_owned(), "v1".to_owned())].into(),
        ..Default::default()
    }];
    let said = entry(&b, true);
    assert_eq!((said.image.as_str(), said.digest.as_str()), ("", ""));
    assert!(b.unknown_writer().is_some());
    let record = r#"{"shop-db-data": {"id": "v1", "settled": true, "image": "postgres:17", "digest": "sha256:of17"}}"#;
    std::fs::write(dir.join("first-start.json"), record).unwrap();
    let said = entry(&b, true);
    assert_eq!(said.image, "postgres:17");
    assert_eq!(said.digest, "sha256:of17");
    assert!(b.unknown_writer().is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Against a daemon, whose control socket Windows does not have yet.
#[cfg(unix)]
mod against_a_daemon {
    use super::*;
    use crate::Terminals;
    use crate::cmd::ask::Asker;
    use doze_control::fixture::{Answer, Entry, FixtureDaemon, Script, temp_socket};
    use doze_control::{Request, Subscription, Topic};
    use std::time::SystemTime;

    /// A command that was stopped where it stands may go on before it hears that its hold is over: its connection is whole, and
    /// nothing has come on it yet.
    #[test]
    fn a_file_is_only_finished_when_the_daemon_says_that_it_still_holds() {
        let dir = folder("held");
        let data = dir.join("notes");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("note"), "one").unwrap();
        let copied = |holds: bool| {
            let mut script = Script {
                hold: true,
                ..Script::default()
            };
            if holds {
                let op = Request::holding("w").op;
                script.add(Entry::Answer(Answer {
                    op,
                    ..Answer::default()
                }));
            }
            let daemon = FixtureDaemon::start(&temp_socket("held"), script).unwrap();
            let conn = daemon.client().dial().unwrap();
            let stream = conn.subscribe(&Subscription::to(&[Topic::Stats])).unwrap();
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let mut ctx = Ctx {
                host: &crate::process::Process,
                out: &mut out,
                err: &mut err,
                term: Terminals::default(),
                home: dir.clone(),
                cwd: dir.clone(),
                registry: crate::registry::Config::new(
                    Vec::new(),
                    crate::registry::signed::builtin_key().unwrap(),
                ),
                now: SystemTime::now(),
            };
            let mode = Mode::fallback(&ctx, false);
            let blocks = Blocks {
                ask: Asker::unwatched(conn.clone(), std::path::Path::new(""), &mode),
                shared: None,
                stack: "shop".into(),
                project: dir.clone(),
                all: app(&data),
                unfinished: Vec::new(),
            };
            let to = To::File(dir.join(format!("{holds}.tar")));
            let copy = Copy {
                to,
                before: false,
                undid: String::new(),
            };
            let held = Held::by(conn, stream, "w");
            let made = into(&mut ctx, &mode, &blocks, &held, &copy);
            assert!(!held.lost(), "the stream says it, so this shows nothing");
            made.map(|(_, file)| file)
        };
        assert!(copied(true).unwrap().exists());
        let not = copied(false).unwrap_err();
        assert!(
            not.message.contains("keeps it still no longer"),
            "{}",
            not.message
        );
        let left: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left.len(), 2, "{left:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// What a copy of the whole project does with one whose first start (runs, was cut off, neither), and one that is refused
/// for another reason stays: that reason is said.
#[test]
fn a_first_start_that_is_not_finished_is_left_out_of_a_whole_copy_and_said() {
    const HOW: &str = "the first start of db was not finished: it was stopped before it was ready";
    // It can hold a person's data.
    const WHOLE: &str =
        "the first start of db was not seen to finish: its ready check did not pass in time";
    let table = [
        (false, "", "", None),
        (false, WHOLE, "", None),
        (true, "", "", Some("once it is, back it up again")),
        (
            false,
            HOW,
            "",
            Some("`doze backup db` copies what is there"),
        ),
        (true, HOW, "", Some("once it is, back it up again")),
        (true, "", "the engine says nothing", None),
        (false, HOW, "the engine says nothing", None),
    ];
    for (sets_up, unfinished, refused, left) in table {
        let mut b = Block::for_tests("db", "container", "postgres:18");
        b.data.sets_up = sets_up;
        b.data.unfinished = unfinished.into();
        b.data.refused = refused.into();
        let other = Block::for_tests("cache", "container", "valkey:9");
        let (all, out) = super::super::blocks::finished(vec![b, other]);
        let case = format!("{sets_up} {unfinished:?} {refused:?}");
        assert_eq!(all.len(), if left.is_some() { 1 } else { 2 }, "{case}");
        assert_eq!(!out.is_empty(), left.is_some(), "{case}");
        if let (Some(l), Some(words)) = (out.first(), left) {
            assert_eq!(l.block, "db");
            assert!(l.why.contains(words), "{case}: {}", l.why);
        }
    }
}

/// The copy says of itself that it is no whole database, for who restores it later.
#[test]
fn a_copy_of_a_half_made_one_says_so_in_its_own_record() {
    let mut b = Block::for_tests("db", "container", "postgres:18");
    assert_eq!(entry(&b, false).unfinished, "");
    b.data.unfinished = "the first start of db was not finished: it was killed".into();
    assert_eq!(entry(&b, false).unfinished, b.data.unfinished);
}
