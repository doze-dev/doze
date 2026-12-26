//! A reset deletes nothing but what the person agreed to lose, by the list they were shown.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::reset_tests::*;
use crate::{admin, resets_owed as owed};
use serde_json::json;

/// The person said yes to a list; what the engine has by then is another. Nothing that was not on it is deleted, and
/// nothing is stopped to find that out.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_is_deleted_that_was_not_agreed_to() {
    let s = Scratch::new("agreed");
    let (d, e, _p) = daemon(&s.0, DB);
    let had = [data(&[OURS]), volume("shop-db-old", ours(), &[])];
    let fake = willing(&s.0, true, &had, &[]);
    let r = admin::reset(&d, "db", agreed(&["shop-db", "shop-db-data"])).await;
    assert_eq!(
        r.error,
        "nothing of db was removed: it would also delete volume shop-db-old (doze.hcl no longer names it), which was not in what you agreed to: ask for the reset again to see what it deletes now"
    );
    let ops = fake.ops();
    assert!(
        !ops.iter()
            .any(|o| o.ends_with("remove") || o.ends_with("stop")),
        "{ops:?}"
    );
    assert!(!e.get("db").unwrap().off && !note(&e).exists());
    drop(fake);
    let _fake = willing(&s.0, true, &had, &[]);
    let names = agreed(&["shop-db", "shop-db-data", "shop-db-old", "long-gone"]);
    let r = admin::reset(&d, "db", names).await;
    assert!(r.ok, "{}", r.error);
}

/// The same when it changes in the moment the instance is being stopped: the last look decides.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_appears_while_the_instance_stops_is_not_deleted_either() {
    let s = Scratch::new("agreedlate");
    let (d, e, _p) = daemon(&s.0, DB);
    let late = [data(&[OURS]), volume(DRAWN, json!({}), &[OURS])];
    let fake = start(
        &s.0,
        &[
            always("container.inspect", &made(OURS, "shop-db", &ours())),
            on("volume.list", &volumes(&[data(&[OURS])])),
            always("volume.list", &volumes(&late)),
            always("container.stop", &done()),
        ],
    );
    let r = admin::reset(&d, "db", agreed(&["shop-db", "shop-db-data"])).await;
    assert!(
        r.error.contains("nothing of db was removed")
            && r.error.contains("unnamed volume a11a00000000"),
        "{}",
        r.error
    );
    assert!(removed(&fake).is_empty());
    assert!(!e.get("db").unwrap().off && !note(&e).exists());
}

/// doze made the container again between the question and the yes (its block had changed), which leaves the old one's
/// unnamed volume with no container to know it by. It was agreed to, so it goes; one somebody mounts by now is left.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agreed_unnamed_volume_goes_though_its_container_was_made_again() {
    for (used, goes) in [(&[][..], true), (&[OTHER][..], false)] {
        let s = Scratch::new("orphan");
        let (d, _e, _p) = daemon(&s.0, DB);
        let had = [data(&[OURS]), volume(DRAWN, json!({}), used)];
        let after = if goes { &[][..] } else { &had[1..] };
        let fake = willing(&s.0, true, &had, after);
        let r = admin::reset(&d, "db", agreed(&["shop-db", "shop-db-data", DRAWN])).await;
        assert!(r.ok, "{}", r.error);
        assert_eq!(removed(&fake).contains(&DRAWN.to_owned()), goes);
        assert_eq!(r.reset.unwrap().leaves.is_empty(), goes);
    }
}

/// The new container has an unnamed volume of its own, which was not agreed to: the reset is refused, and the list it
/// says to ask for again names both, so the old one is not forgotten.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agreed_unnamed_volume_is_in_the_list_asked_for_again() {
    let s = Scratch::new("orphanagain");
    let (d, _e, _p) = daemon(&s.0, DB);
    let new = "b22b".repeat(16);
    let mut its = volume(&new, json!({}), &[OURS]);
    its["anonymous"] = true.into();
    let had = [data(&[OURS]), volume(DRAWN, json!({}), &[]), its];
    let _fake = start(
        &s.0,
        &[
            always("container.inspect", &made(OURS, "shop-db", &ours())),
            always("volume.list", &volumes(&had)),
        ],
    );
    let r = admin::reset(&d, "db", agreed(&["shop-db", "shop-db-data", DRAWN])).await;
    assert!(
        r.error.contains("unnamed volume b22bb22bb22b"),
        "{}",
        r.error
    );
    let plan = crate::reset_plan::answer(&d, "db").await.reset.unwrap();
    let names: Vec<&str> = plan.deletes.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["shop-db", "shop-db-data", DRAWN, &new]);
}

/// A yes is for one reset: an unnamed volume it named, that has come to be somebody else's, is in no later list.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_was_agreed_to_is_forgotten_once_the_reset_is_done() {
    let s = Scratch::new("agreedonce");
    let (d, _e, _p) = daemon(&s.0, DB);
    let fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let r = admin::reset(&d, "db", listed()).await;
    assert!(r.ok, "{}", r.error);
    drop(fake);
    let _fake = willing(&s.0, true, &[volume(DRAWN, json!({}), &[])], &[]);
    let plan = crate::reset_plan::answer(&d, "db").await.reset.unwrap();
    let names: Vec<&str> = plan.deletes.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["shop-db"]);
}

/// What a person agreed to is written down, and the daemon that finishes the reset deletes nothing else either: here the
/// container that shared the unnamed volume went in between, so nothing holds it now, but the person was told it is left.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_finished_later_deletes_only_what_its_record_names() {
    let s = Scratch::new("laterlist");
    let (_d, e, p) = daemon(&s.0, DB);
    half_done(&e, &owes(&e));
    let had = [data(&[OURS]), volume(DRAWN, json!({}), &[OURS])];
    let fake = willing(&s.0, true, &had, &[]);
    let mut said = Vec::new();
    owed::finish(&e, std::slice::from_ref(&p), owed::START, &mut |l| {
        said.push(l)
    })
    .await;
    let last = said.last().unwrap();
    assert!(
        last.contains("could not be finished")
            && last.contains("it would also delete")
            && last.contains("unnamed volume a11a00000000"),
        "{said:?}"
    );
    assert!(removed(&fake).is_empty(), "{:?}", removed(&fake));
    assert_eq!(still_owed(&e), Some(owes(&e)));
    assert!(e.get("db").unwrap().off);
}

/// An older doze sends no list: it showed the person none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_that_names_nothing_is_told_to_update() {
    let s = Scratch::new("nolist");
    let (d, e, _p) = daemon(&s.0, DB);
    let fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let r = admin::reset(&d, "db", None).await;
    assert!(
        r.error.starts_with("nothing of db was removed") && r.error.contains("update doze"),
        "{}",
        r.error
    );
    assert!(fake.ops().is_empty() && !e.get("db").unwrap().off);
}

/// The volume that this daemon made is not one that nothing ran on any more, though its container is to be made again.
#[test]
fn after_a_copy_or_a_restore_its_data_is_there() {
    let s = Scratch::new("held");
    let full = || {
        let mut v = data(&[]);
        v["bytes"] = 5000.into();
        v
    };
    for replaces in [false, true] {
        let p = planner(&s.0, DB);
        let made = [
            always("volume.list", &volumes(&[])),
            always("volume.create", &done()),
        ];
        let fake = start(&s.0, &made);
        p.provide_volumes().unwrap();
        drop(fake);
        let fake = willing(&s.0, false, &[data(&[])], &[data(&[])]);
        assert!(!p.data().volumes[0].there, "nothing ran on it yet");
        drop(fake);
        // It ran, and has rows.
        let fake = willing(&s.0, true, &[full()], &[full()]);
        assert!(p.data().volumes[0].there);
        p.hold();
        if replaces {
            p.remove_there().unwrap();
        }
        drop(fake);
        let fake = willing(&s.0, false, &[full()], &[full()]);
        if replaces {
            assert!(p.data().volumes[0].there, "while it is held");
        }
        p.let_go();
        assert!(p.data().volumes[0].there);
        drop(fake);
    }
}
