#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use super::*;
use crate::manifest::{Block, FORMAT, Manifest, Part};
use crate::written::Written;
use crate::{Place, copy};
use serde_json::json;

struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn engine() -> Engine {
    Engine {
        socket: "/nonexistent".into(),
        docker: "/nonexistent".into(),
    }
}

/// A home where the folder of `app` holds `old`, a backup of that, and the note of a restore that begins.
fn begun(name: &str) -> (Home, PathBuf, Note) {
    let home = std::env::temp_dir().join(format!("dz-note-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let data = home.join("clusters/app");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("f"), "old").unwrap();
    let spots = vec![Spot {
        block: "app".into(),
        part: "data".into(),
        place: Place::Folder(data.clone()),
    }];
    let kept = home.join("kept.tar");
    let mut w = Written::begin(&kept).unwrap();
    let mut block = Block {
        name: "app".into(),
        parts: vec![Part {
            name: "data".into(),
            ..Part::default()
        }],
        ..Block::default()
    };
    copy::block(&engine(), &mut w, &mut block, &spots, &|| false).unwrap();
    w.finish(&Manifest {
        format: FORMAT,
        blocks: vec![block],
        ..Manifest::default()
    })
    .unwrap();
    let note = Note {
        project: "/p".into(),
        stack: "shop".into(),
        kept,
        spots,
        ..Note::default()
    };
    (Home(home), data, note)
}

fn its(s: &Spot) -> bool {
    s.block == "app"
}

#[test]
fn one_cut_short_is_put_back_by_whoever_comes_first() {
    let (home, data, note) = begun("cut");
    let home = &home.0;
    assert_eq!(barring(home, its), None);
    let held = Held::begin(home, "1", note.clone()).unwrap();
    assert!(barring(home, its).unwrap().contains("right now"));
    assert!(barring(home, |s| s.block == "db").is_none());
    std::fs::write(data.join("f"), "half new").unwrap();
    // While the one who restores lives, nobody touches it.
    assert!(finish(home, &engine(), |_| true, &mut |_| {}).is_empty());
    assert_eq!(std::fs::read_to_string(data.join("f")).unwrap(), "half new");
    // Killed: the lock goes, the note stays.
    drop(held);
    assert!(barring(home, its).unwrap().contains("stopped halfway"));
    assert!(finish(home, &engine(), |_| false, &mut |_| {}).is_empty());
    let mut said = Vec::new();
    let done = finish(home, &engine(), |_| true, &mut |s| said.push(s));
    assert_eq!(done, [Ok(note.clone())]);
    assert_eq!(said.len(), 1);
    assert_eq!(std::fs::read_to_string(data.join("f")).unwrap(), "old");
    assert_eq!((barring(home, its), note.kept.exists()), (None, false));
}

#[test]
fn what_cannot_be_put_back_stays_barred() {
    let (home, _, note) = begun("lost");
    let home = &home.0;
    drop(Held::begin(home, "1", note.clone()).unwrap());
    std::fs::remove_file(&note.kept).unwrap();
    let done = finish(home, &engine(), |_| true, &mut |_| {});
    assert!(
        done[0]
            .as_ref()
            .unwrap_err()
            .contains("could not be put back")
    );
    assert!(barring(home, its).is_some());
}

#[test]
fn once_placed_the_new_data_stays_and_the_project_hears() {
    let (home, data, note) = begun("placed");
    let home = &home.0;
    let mut held = Held::begin(home, "1", note).unwrap();
    std::fs::write(data.join("f"), "new").unwrap();
    let tasks = BTreeMap::from([("migrate".to_owned(), json!({"result": "done"}))]);
    held.placed(tasks.clone()).unwrap();
    assert_eq!(barring(home, its), None);
    assert!(finish(home, &engine(), |_| true, &mut |_| {}).is_empty());
    assert_eq!(std::fs::read_to_string(data.join("f")).unwrap(), "new");
    take_placed(home, Path::new("/other"), |_| panic!("not its"));
    take_placed(home, Path::new("/p"), |_| false);
    let mut heard = Vec::new();
    for _ in 0..2 {
        take_placed(home, Path::new("/p"), |n| {
            heard.push(n.tasks.clone());
            true
        });
    }
    assert_eq!(heard, [tasks]);
}
