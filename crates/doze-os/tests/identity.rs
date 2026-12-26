//! Proof of a process against real children: the token in a tree's environment, the mark that does not move, the
//! members of a group, and what is said of a process that has gone.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![cfg(any(target_os = "linux", target_os = "macos"))]

mod common;

use common::helper;
use doze_os::identity::{self, Presence};
use doze_os::tree::Tree;
use std::time::Duration;

/// A tree's leader carries its tree's token and no other's, keeps one mark for as long as it lives, and is the
/// member of the group it leads; once killed, nothing is there and nothing is read.
#[tokio::test(flavor = "current_thread")]
async fn a_tree_is_proven_by_its_token_and_its_mark() {
    let mut tree = Tree::spawn(helper("ignore-stop")).unwrap();
    let pid = tree.pid().unwrap();
    let token = tree.token().to_owned();
    // The environment is the new program's only once it has been exec'd.
    let mut seen = false;
    for _ in 0..100 {
        if identity::carries(pid, &token) == Some(true) {
            seen = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(seen, "the tree's leader does not show its token");
    assert_eq!(identity::carries(pid, &identity::new_token()), Some(false));
    // This test's own process is no part of that tree.
    assert_eq!(identity::carries(std::process::id(), &token), Some(false));
    let tree_var = |pid| identity::var(pid, identity::TREE_VAR);
    assert_eq!(tree_var(pid).as_deref(), Some(token.as_str()));
    assert_eq!(identity::var(pid, "DOZE_NOBODY_SETS_THIS"), None);
    let first = identity::mark(pid);
    assert!(first.is_some());
    assert_eq!(identity::mark(pid), first, "a mark does not move");
    assert_eq!(identity::presence(pid), Presence::Here);
    assert_eq!(identity::group_presence(pid), Presence::Here);
    assert_eq!(identity::group_members(pid).unwrap(), vec![pid]);
    assert!(identity::boot_secs().is_some_and(|b| b > 0));
    identity::kill_one(pid).unwrap();
    let _ = tree.wait().await;
    assert_eq!(identity::presence(pid), Presence::Gone);
    assert_eq!(identity::group_presence(pid), Presence::Gone);
    assert_eq!(identity::mark(pid), None);
    assert_ne!(identity::carries(pid, &token), Some(true));
}
