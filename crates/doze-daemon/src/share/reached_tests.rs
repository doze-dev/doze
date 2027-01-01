//! Each project is told where it can reach a container, whatever the machine does with names, and the same all the while
//! it runs.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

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

/// `ask`, for a container that has a port "web" beside its main one.
fn with_page(ask: ShareAsk, port: u16) -> ShareAsk {
    let mut settings = ask.settings.clone();
    settings["ports"] = serde_json::json!([{"name": "web", "port": port, "inside": port}]);
    ShareAsk { settings, ..ask }
}

/// Each of its ports is told as its main one is: at the name, or on 127.0.0.1, and there it stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_port_is_told_where_the_first_one_is() {
    for names in [Addressing::Own, Addressing::Off] {
        let page = doze_engine::ports::free_port().unwrap();
        let seen = Arc::default();
        let s = with(&folder(&format!("page{names:?}")), names, &seen).await;
        let web = |r: doze_control::Response| {
            assert!(r.ok, "{}", r.error);
            r.share.unwrap().ports["web"].clone()
        };
        let named = with_page(named(&s, "blog"), page);
        let by_name = web(s.call(Op::ShareReady, named).await);
        let nameless = || with_page(s.ask("db", "shop"), page);
        let by_port = web(s.call(Op::ShareReady, nameless()).await);
        match names {
            Addressing::Own => assert_eq!(by_name, format!("db.shared.doze:{page}")),
            _ => assert_eq!(by_name, by_port),
        }
        assert_eq!(by_port, format!("127.0.0.1:{page}"));
        let at = by_port.parse::<std::net::SocketAddr>().unwrap();
        assert!(std::net::TcpStream::connect(at).is_ok());
        let v = s.view("db").await;
        assert_eq!((v.ports.len(), &v.ports[0].localhost), (1, &by_port));
        // The next daemon listens there too.
        let ask = nameless();
        let s = with(&s.stopped().await, names, &seen).await;
        assert!(std::net::TcpStream::connect(at).is_ok());
        assert_eq!(web(s.call(Op::ShareReady, ask).await), by_port);
        s.end().await;
    }
}

/// One that no project dials, a database that is used from inside alone, say: it has no address, and starts all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_without_a_port_starts_and_is_told_no_address() {
    for names in [Addressing::Own, Addressing::Shared, Addressing::Off] {
        let s = with(
            &folder(&format!("portless{names:?}")),
            names,
            &Arc::default(),
        )
        .await;
        // The second one too: no port is taken for the first.
        let both = ["db", "cache"];
        for (name, no_names) in both.into_iter().flat_map(|n| [(n, true), (n, false)]) {
            let ask = ShareAsk {
                no_names,
                settings: crate::share::fake::settings("echo:1", 0),
                ..s.ask(name, "shop")
            };
            let check = ShareAsk {
                check: true,
                ..ask.clone()
            };
            for ask in [
                ask.clone(),
                ShareAsk {
                    settings: serde_json::Value::Null,
                    ..ask
                },
            ] {
                let r = s.call(Op::ShareReady, ask).await;
                assert!(r.ok, "{names:?}, no names {no_names}: {}", r.error);
                assert_eq!(r.share.unwrap().address, "");
            }
            assert!(s.running(name));
            let v = s.view(name).await;
            assert_eq!((v.endpoint, v.localhost), (String::new(), String::new()));
            let r = s.call(Op::ShareJoin, check).await;
            assert!(r.ok && !r.share.unwrap().new_port, "{}", r.error);
        }
        s.end().await;
    }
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

/// The record is gone while a project runs, and names came or went since it started: it is told what it was, which its apps
/// were wired with.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_project_that_is_not_on_the_record_any_more_is_told_what_it_was() {
    for by_name in [false, true] {
        let seen = Arc::<Seen>::default();
        seen.lost.store(!by_name, Ordering::SeqCst);
        let s = with(&folder(&format!("told{by_name}")), Addressing::Own, &seen).await;
        let was = told(&s, named(&s, "shop")).await;
        assert_eq!(was.starts_with("127."), !by_name, "{was}");
        let dir = s.stopped().await;
        std::fs::remove_file(dir.join("shares.json")).unwrap();
        seen.lost.store(by_name, Ordering::SeqCst);
        let s = with(&dir, Addressing::Own, &seen).await;
        let again = ShareAsk {
            was: was.clone(),
            ..named(&s, "shop")
        };
        assert_eq!(told(&s, again).await, was);
        assert_eq!(told(&s, running(&s, "shop")).await, was);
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
