//! What goes on the record and off it, on a disk that is not one.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::share::parts::Limits;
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

#[tokio::test]
async fn two_of_one_port_get_two_and_keep_them() {
    let fs = disk();
    let p = parts(&fs);
    let own = doze_engine::ports::free_port().unwrap();
    for (image, stack) in [("postgres:17", "shop"), ("postgres:18", "blog")] {
        p.enter(&read(image), None, who(stack)).await.unwrap();
    }
    let first = p.port("postgres-17", own).await.unwrap();
    let second = p.port("postgres-18", own).await.unwrap();
    assert_eq!(first, own);
    assert_ne!(second, own);
    // The next daemon gives each the same, whichever comes first.
    let p = parts(&fs);
    assert_eq!(p.port("postgres-18", own).await.unwrap(), second);
    assert_eq!(p.port("postgres-17", own).await.unwrap(), first);
    // Something else has it by now.
    let held = std::net::TcpListener::bind(("127.0.0.1", second)).unwrap();
    assert_eq!(p.port("postgres-18", own).await.unwrap(), second);
    assert_eq!(p.listed("postgres-18").await.unwrap().told, Some(second));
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
    let third = p.port("postgres-18", own).await.unwrap();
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
