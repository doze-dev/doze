//! What goes on the record and off it, on a disk that is not one.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::share::parts::Limits;
use crate::share::store::{Shared, Users};
use doze_fs::sim::SimFs;
use std::path::Path;

fn parts(fs: &SimFs) -> Parts<SimFs> {
    Parts::new(fs.clone(), Path::new("/s"), Limits::default())
}

fn disk() -> SimFs {
    let fs = SimFs::new();
    fs.create_dir(Path::new("/s")).unwrap();
    fs
}

fn who(stack: &str) -> (String, String) {
    (stack.into(), format!("/no/such/{stack}"))
}

fn read(image: &str) -> SharedImage {
    SharedImage::read(image).unwrap()
}

#[tokio::test]
async fn an_ask_that_is_taken_back_leaves_what_was_there_before() {
    let fs = disk();
    let p = parts(&fs);
    let pg = read("postgres:18");
    let one = p.enter(&pg, None, who("shop")).await.unwrap();
    // Asked again: it was there, so nothing of it goes.
    let again = p.enter(&pg, None, who("shop")).await.unwrap();
    p.take_back(&again, "shop").await.unwrap();
    assert_eq!(p.keys().await.unwrap(), ["postgres-18"]);
    // Another project's goes alone.
    let two = p.enter(&pg, None, who("blog")).await.unwrap();
    p.take_back(&two, "blog").await.unwrap();
    assert!(!p.listed("postgres-18").await.unwrap().empty);
    p.take_back(&one, "shop").await.unwrap();
    assert!(p.keys().await.unwrap().is_empty());
    assert_eq!(
        p.key_of(&pg).await.unwrap_err(),
        "no project uses a shared postgres:18"
    );
}

#[tokio::test]
async fn an_ask_that_is_refused_puts_no_container_on_the_record() {
    let p = parts(&disk());
    let bad = ("a b".to_owned(), "/x".to_owned());
    p.enter(&read("postgres:18"), None, bad).await.unwrap_err();
    assert!(p.keys().await.unwrap().is_empty());
}

/// `key`'s port with names off, or the one that is taken.
async fn off(p: &Parts<SimFs>, key: &str, own: u16) -> Result<u16, u16> {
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
        let part = crate::share::store::Record {
            stack: "shop".into(),
            dir: "/x".into(),
            number: 1,
            password: "p".into(),
            phase: crate::share::state::Phase::Wanted,
            why: String::new(),
        };
        let s = Shared {
            image: "db:1".into(),
            parts: vec![part],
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

#[tokio::test]
async fn two_of_one_port_get_two_and_keep_them() {
    let fs = disk();
    let p = parts(&fs);
    let own = doze_engine::ports::free_port().unwrap();
    for (image, stack) in [("postgres:17", "shop"), ("postgres:18", "blog")] {
        p.enter(&read(image), None, who(stack)).await.unwrap();
    }
    let first = off(&p, "postgres-17", own).await.unwrap();
    let second = off(&p, "postgres-18", own).await.unwrap();
    assert_eq!(first, own);
    assert_ne!(second, own);
    // The next daemon gives each the same, whichever comes first.
    let p = parts(&fs);
    assert_eq!(off(&p, "postgres-18", own).await.unwrap(), second);
    assert_eq!(off(&p, "postgres-17", own).await.unwrap(), first);
    // Something else has it by now.
    let held = std::net::TcpListener::bind(("127.0.0.1", second)).unwrap();
    assert_eq!(off(&p, "postgres-18", own).await, Err(second));
    // Nobody has a part of it: nobody was told.
    let blog = p
        .enter(&read("postgres:18"), None, who("blog"))
        .await
        .unwrap();
    assert!(blog.key == "postgres-18");
    p.0.store
        .change(|users| {
            users.get_mut("postgres-18").unwrap().parts.clear();
            Ok(())
        })
        .unwrap();
    let third = off(&p, "postgres-18", own).await.unwrap();
    assert!(third != second && third != first);
    drop(held);
}

#[tokio::test]
async fn off_is_kept_and_only_an_unused_one_is_dropped() {
    let fs = disk();
    let p = parts(&fs);
    p.enter(&read("postgres:18"), None, who("shop"))
        .await
        .unwrap();
    p.keep_off("postgres-18", true).await.unwrap();
    p.drop_unused("postgres-18").await.unwrap();
    assert!(parts(&fs).listed("postgres-18").await.unwrap().off);
}
