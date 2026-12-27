//! What goes on the record and off it, on a disk that is not one.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::share::fake::settings;
use crate::share::judge::Agreed;
use crate::share::shares::Limits;
use crate::share::store::Shared;
use doze_fs::sim::SimFs;
use std::path::Path;

fn shares(fs: &SimFs) -> Shares<SimFs> {
    Shares::new(fs.clone(), Path::new("/s"), Limits::default())
}

fn disk() -> SimFs {
    let fs = SimFs::new();
    fs.create_dir(Path::new("/s")).unwrap();
    fs
}

fn wants(name: &str, project: &str) -> Wanted {
    Wanted {
        name: name.into(),
        settings: Some(serde_json::from_value(settings("db:1", 5000)).unwrap()),
        project: who(project),
        change: Agreed::No,
        unseen: Vec::new(),
        recalled: crate::share::recalled::Recalled::default(),
    }
}

/// A project in a folder that is there: this one, by another way to it for each.
fn who(name: &str) -> ShareProject {
    let same = "./".repeat(usize::from(name.as_bytes()[0]));
    ShareProject {
        name: name.into(),
        dir: format!("{}/{same}", std::env::temp_dir().display()),
    }
}

async fn enter(s: &Shares<SimFs>, name: &str, project: &str) -> Verdict {
    s.enter(&wants(name, project)).await.unwrap().unwrap()
}

async fn users(s: &Shares<SimFs>, name: &str) -> Vec<String> {
    let l = s.listed(name).await.unwrap().unwrap();
    l.projects.into_iter().map(|p| p.name).collect()
}

/// A project says every name it has, at each start. What it says no more is let go, and nobody else's is; what nobody
/// uses stays, until it is deleted.
#[tokio::test]
async fn keep_lets_go_of_what_is_not_named_and_deletes_nothing() {
    let fs = disk();
    let s = shares(&fs);
    for name in ["a", "b"] {
        enter(&s, name, "shop").await;
        enter(&s, name, "blog").await;
    }
    for _ in 0..2 {
        let names = vec!["b".into(), "c".into()];
        s.keep(who("shop"), names).await.unwrap();
        assert_eq!(users(&s, "a").await, ["blog"]);
        assert_eq!(users(&s, "b").await, ["shop", "blog"]);
    }
    let why = s.drop_unused("a", &[]).await.unwrap_err();
    assert!(why.starts_with("blog uses the shared container a"), "{why}");
    s.keep(who("blog"), Vec::new()).await.unwrap();
    // The next daemon has the one that nobody uses.
    let s = shares(&fs);
    assert_eq!(s.names().await.unwrap(), ["a", "b"]);
    assert!(users(&s, "a").await.is_empty());
    s.drop_unused("a", &[]).await.unwrap();
    assert_eq!(s.names().await.unwrap(), ["b"]);
}

/// It says what an ask would be told, and the file is as it was, to the byte.
#[tokio::test]
async fn a_check_writes_nothing() {
    let fs = disk();
    let s = shares(&fs);
    let file = Path::new("/s/shares.json");
    let new = s.would(&wants("a", "shop")).await.unwrap().unwrap();
    assert_eq!(new, Verdict::New);
    assert!(fs.contents(file).is_none() && s.names().await.unwrap().is_empty());
    enter(&s, "a", "shop").await;
    let bytes = fs.contents(file).unwrap();
    let other = Wanted {
        settings: Some(serde_json::from_value(settings("db:2", 5000)).unwrap()),
        ..wants("a", "blog")
    };
    let agreed = Wanted {
        change: Agreed::Any,
        ..other.clone()
    };
    for w in [wants("a", "blog"), other, agreed, wants("b", "shop")] {
        let would = s.would(&w).await.unwrap();
        assert_eq!(fs.contents(file).unwrap(), bytes);
        let another = shares(&fs.process_restart());
        assert_eq!(would, another.enter(&w).await.unwrap());
    }
}

/// `key`'s port with names off, or the one that is taken.
async fn off(p: &Shares<SimFs>, key: &str, own: u16) -> Result<u16, u16> {
    let place = p.place(key, own, Addressing::Off).await.unwrap();
    place.map(|p| p.port)
}

/// Whatever the machine does with names from one daemon to the next, each address a project was told is listened on, or
/// it is one that leads nowhere: a name with names off.
#[test]
fn what_was_told_stays_through_every_change_of_names() {
    use Addressing::{Off, Own, Shared as Lead};
    let ways = [Own, Lead, Off];
    let own = 1; // Nobody can have it, so `choose` gives a free one.
    for way in 0..81usize {
        let mut users = Users::new();
        let s = Shared {
            projects: vec![who("shop")],
            ..Shared::default()
        };
        users.insert("db-1".into(), s);
        let (mut there, mut name) = (None, None);
        for step in 0..4u32 {
            let names = ways[way / 3usize.pow(step) % 3];
            let p = place(&users, "db-1", own, names).unwrap();
            let on_loopback =
                |port: u16| (names != Own && p.port == port) || p.beside == Some(port);
            assert!(there.is_none_or(on_loopback), "{way} {step}: {p:?}");
            if names != Off {
                assert!(name.is_none_or(|n| n == p.port), "{way} {step}: {p:?}");
                name = Some(p.port);
            }
            // Told a loopback address: the one beside, or its own.
            if names != Own {
                there = there.or(p.beside).or(Some(p.port));
            }
            let mine = users.get_mut("db-1").unwrap();
            (mine.port, mine.named) = p.record;
        }
    }
}

/// A check says which port something else has, the main one or another, and writes nothing.
#[tokio::test]
async fn a_check_finds_any_port_that_was_told_and_is_taken() {
    let held = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let busy = held.local_addr().unwrap().port();
    let free = crate::share::fake::own_port();
    for (main, web, want) in [(free, busy, Some(busy)), (busy, free, Some(busy))] {
        let fs = disk();
        let s = shares(&fs);
        let mut said = settings("db:1", 5000);
        said["ports"] = serde_json::json!([{"name": "web", "port": 5001, "inside": 5001}]);
        let w = Wanted {
            settings: Some(serde_json::from_value(said).unwrap()),
            ..wants("a", "shop")
        };
        s.enter(&w).await.unwrap().unwrap();
        // As they were told once.
        let told = |users: &mut Users| {
            let a = users.get_mut("a").unwrap();
            a.port = Some(main);
            a.ports.insert("web".into(), web);
            Ok(())
        };
        s.0.store.change(told).unwrap();
        let bytes = fs.contents(Path::new("/s/shares.json")).unwrap();
        assert_eq!(s.would_be_taken("a", Addressing::Off).await.unwrap(), want);
        assert_eq!(fs.contents(Path::new("/s/shares.json")).unwrap(), bytes);
    }
}

#[tokio::test]
async fn two_of_one_port_get_two_and_keep_them() {
    let fs = disk();
    let s = shares(&fs);
    let own = crate::share::fake::own_port();
    enter(&s, "postgres-18", "shop").await;
    enter(&s, "analytics", "blog").await;
    let first = off(&s, "postgres-18", own).await.unwrap();
    let second = off(&s, "analytics", own).await.unwrap();
    assert_eq!(first, own);
    assert_ne!(second, own);
    // The next daemon gives each the same, whichever comes first.
    let s = shares(&fs);
    assert_eq!(off(&s, "analytics", own).await.unwrap(), second);
    assert_eq!(off(&s, "postgres-18", own).await.unwrap(), first);
    // Something else has it by now.
    let held = std::net::TcpListener::bind(("127.0.0.1", second)).unwrap();
    assert_eq!(off(&s, "analytics", own).await, Err(second));
    // Nobody uses it, so nobody goes on asking there.
    s.keep(who("blog"), Vec::new()).await.unwrap();
    let third = off(&s, "analytics", own).await.unwrap();
    assert!(third != second && third != first);
    drop(held);
}

#[tokio::test]
async fn off_is_kept() {
    let fs = disk();
    enter(&shares(&fs), "db", "shop").await;
    shares(&fs).keep_off("db", true).await.unwrap();
    assert!(shares(&fs).listed("db").await.unwrap().unwrap().off);
}

/// What a person is told and what a deletion asks is one list: with the folder of a project gone, neither has it, and
/// it is said that it was there. One whose disk is away is on both, and holds the data.
#[tokio::test]
async fn a_project_whose_folder_is_gone_is_on_no_list_of_users() {
    let here = std::env::temp_dir().join(format!("dzd-listed-gone-{}", std::process::id()));
    let folder = |name: &str| {
        let dir = here.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        ShareProject {
            name: name.into(),
            dir: dir.to_string_lossy().into_owned(),
        }
    };
    let away = ShareProject {
        name: "away".into(),
        dir: match std::env::consts::OS {
            "macos" => "/Volumes/dzd-no-such-disk/away".into(),
            "windows" => {
                let drive = ('D'..='Z').rev().map(|d| format!("{d}:\\"));
                let no_disk = drive
                    .into_iter()
                    .find(|d| !std::path::Path::new(d).exists());
                no_disk.unwrap() + "away"
            }
            _ => "/mnt/dzd-no-such-disk/away".into(),
        },
    };
    let fs = disk();
    let s = shares(&fs);
    for project in [folder("shop"), folder("blog"), away.clone()] {
        let w = Wanted {
            project,
            ..wants("db", "x")
        };
        s.enter(&w).await.unwrap().unwrap();
    }
    std::fs::remove_dir_all(here.join("shop")).unwrap();
    let names =
        |all: Vec<ShareProject>| -> Vec<String> { all.into_iter().map(|p| p.name).collect() };
    let view = s
        .of("db", |shared| {
            super::super::absent::row("db", shared, false)
        })
        .unwrap();
    assert_eq!(names(s.used_by("db")), ["blog", "away"]);
    assert_eq!(users(&s, "db").await, ["blog", "away"]);
    assert_eq!(names(view.used_by), ["blog", "away"]);
    assert_eq!(names(view.once_used_by), ["shop"]);
    s.drop_unused("db", &[]).await.unwrap_err();
    std::fs::remove_dir_all(&here).unwrap();
    assert_eq!(names(s.used_by("db")), ["away"]);
    s.drop_unused("db", &[]).await.unwrap_err();
    s.keep(away, Vec::new()).await.unwrap();
    s.drop_unused("db", &[]).await.unwrap();
}
