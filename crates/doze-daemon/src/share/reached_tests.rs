//! Each project is told where it can reach a container, whatever the machine does with names, and the same all the while
//! it runs.
#![allow(clippy::unwrap_used)]

use super::super::fake::{Seen, Shared, daemon_of, echoes, folder};
use crate::share::Limits;
use doze_bind::Addressing;
use doze_control::{Op, ShareAsk};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;

async fn with(dir: &Path, names: Addressing, seen: &Arc<Seen>) -> Shared {
    daemon_of(dir, names, Limits::default(), seen.clone()).await
}

/// `project`, with names on, as it starts.
fn named(s: &Shared, project: &str) -> ShareAsk {
    ShareAsk {
        no_names: false,
        ..s.ask("db", project)
    }
}

/// The same while it runs.
fn running(s: &Shared, project: &str) -> ShareAsk {
    ShareAsk {
        settings: serde_json::Value::Null,
        ..named(s, project)
    }
}

async fn told(s: &Shared, ask: ShareAsk) -> String {
    let r = s.call(Op::ShareReady, ask).await;
    assert!(r.ok, "{}", r.error);
    let told = r.share.unwrap();
    // A name may have a second one, and a port none.
    assert_eq!(told.second, !told.address.starts_with("127."));
    told.address
}

/// Its container has an address of its own, and a project cannot use a name: it was told the name.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_project_with_names_off_is_told_a_port_where_containers_have_addresses() {
    let dir = folder("nameless");
    let seen = Arc::default();
    let s = with(&dir, Addressing::Own, &seen).await;
    let name = told(&s, named(&s, "blog")).await;
    assert!(name.starts_with("db.shared.doze:"), "{name}");
    assert_eq!(s.view("db").await.localhost, "");
    let at = told(&s, s.ask("db", "shop")).await;
    assert!(at.starts_with("127.0.0.1:"), "{at}");
    assert!(echoes(&at).await);
    assert_eq!(s.view("db").await.localhost, at);
    // The other is told what it was, and a daemon that starts again listens at both.
    assert_eq!(told(&s, running(&s, "blog")).await, name);
    let s = with(&s.stopped().await, Addressing::Own, &seen).await;
    assert!(echoes(&at).await);
    assert_eq!(told(&s, s.ask("db", "shop")).await, at);
    s.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_name_that_leads_nowhere_is_told_to_nobody() {
    for names in [Addressing::Own, Addressing::Shared] {
        let dir = folder(&format!("lost{names:?}"));
        let seen = Arc::<Seen>::default();
        seen.lost.store(true, Ordering::SeqCst);
        let s = with(&dir, names, &seen).await;
        let at = told(&s, named(&s, "shop")).await;
        assert!(at.starts_with("127.0.0.1:"), "{names:?}: {at}");
        assert!(echoes(&at).await, "{names:?}");
        // The machine is set up while the project runs: its apps have the port, also with the next daemon.
        seen.lost.store(false, Ordering::SeqCst);
        assert_eq!(told(&s, running(&s, "shop")).await, at);
        let s = with(&s.stopped().await, names, &seen).await;
        assert_eq!(told(&s, running(&s, "shop")).await, at);
        assert!(echoes(&at).await, "{names:?}");
        // From its next start on it has the name, and keeps that when names are lost.
        let name = told(&s, named(&s, "shop")).await;
        assert!(name.starts_with("db.shared.doze:"), "{names:?}: {name}");
        seen.lost.store(true, Ordering::SeqCst);
        assert_eq!(told(&s, running(&s, "shop")).await, name);
        s.end().await;
    }
}

/// A check says what the ask would, and nothing listens or is written for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_check_opens_no_port() {
    let s = with(&folder("lookonly"), Addressing::Own, &Arc::default()).await;
    let name = told(&s, named(&s, "blog")).await;
    let before = s.record();
    for (ask, says) in [
        (named(&s, "shop"), name.as_str()),
        (s.ask("db", "shop"), ""),
    ] {
        let ask = ShareAsk { check: true, ..ask };
        let r = s.call(Op::ShareJoin, ask).await;
        assert_eq!(r.share.unwrap().address, says);
    }
    assert_eq!(
        (s.record(), s.view("db").await.localhost),
        (before, String::new())
    );
    s.end().await;
}

/// The one who starts the daemon has names off or on, in one order and the other.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn who_starts_the_daemon_changes_no_address() {
    for first_off in [true, false] {
        let dir = folder(&format!("starter{first_off}"));
        let seen = Arc::default();
        let mut were: Option<(String, String)> = None;
        for off in [first_off, !first_off, first_off] {
            let s = with(&dir, Addressing::Own, &seen).await;
            let (mut shop, mut blog) = (String::new(), String::new());
            for starter in [off, !off] {
                match starter {
                    true => shop = told(&s, s.ask("db", "shop")).await,
                    false => blog = told(&s, named(&s, "blog")).await,
                }
            }
            assert!(shop.starts_with("127.0.0.1:") && blog.starts_with("db.shared.doze:"));
            let now = (shop, blog);
            assert_eq!(were.get_or_insert_with(|| now.clone()), &now);
            s.stopped().await;
        }
    }
}
