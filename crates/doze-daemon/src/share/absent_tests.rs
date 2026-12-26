#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::super::fake::{SECRET, Shared, daemon, daemon_with, echoes, folder, let_go};
use super::super::host::AGAIN;
use doze_bind::Addressing;
use doze_control::{Op, ShareAsk, fault};
use std::net::TcpListener;
use std::path::Path;
use std::time::Duration;

/// `db` of shop and `other` of blog on the record, and the daemon ended.
async fn left(tag: &str) -> (std::path::PathBuf, String, String) {
    let s = daemon(&folder(tag)).await;
    let at = s.ready("db", "shop").await;
    let other = s.ready("other", "blog").await;
    (s.stopped().await, at, other)
}

/// The settings of `db` on the record are none that this doze knows.
fn spoil(dir: &Path) {
    let file = dir.join("shares.json");
    let mut all: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let db = all.pointer_mut("/db/settings").unwrap();
    db["container"]["env"] = serde_json::json!([SECRET]);
    std::fs::write(&file, all.to_string()).unwrap();
}

/// `db` is an ordinary one, by itself.
async fn heals(s: &Shared) {
    for _ in 0..200 {
        if s.names().iter().any(|n| n == "db") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let v = s.view("db").await;
    assert_ne!(v.state, "failed");
    assert_eq!(v.last_error, "");
}

#[tokio::test(flavor = "multi_thread")]
async fn one_whose_port_is_held_is_seen_with_why_and_heals() {
    let (dir, at, other) = left("absent-port").await;
    let stranger = TcpListener::bind(&at).unwrap();
    let s = daemon(&dir).await;
    let v = s.view("db").await;
    assert_eq!((v.kind.as_str(), v.state.as_str()), ("container", "failed"));
    assert_eq!((v.run.as_str(), v.declared), ("echo:1", true));
    assert_eq!((v.address.as_str(), v.endpoint.as_str()), (&*at, &*at));
    assert_eq!(v.used_by, [s.project("shop")]);
    assert!(!v.data.is_empty());
    let port = at.rsplit_once(':').unwrap().1;
    for said in ["shared container db", port, "held by"] {
        assert!(v.last_error.contains(said), "{}", v.last_error);
    }
    // Asked for, it is tried, and the same is said.
    for op in [Op::Restart, Op::Wake, Op::Up] {
        let r = s.act(op, "db").await;
        assert!(!r.ok && r.error == v.last_error, "{op:?}: {}", r.error);
    }
    // The other is as ever.
    assert!(echoes(&other).await);
    assert_eq!(s.view("other").await.last_error, "");
    let_go(stranger);
    heals(&s).await;
    assert_eq!(s.ready("db", "shop").await, at);
    assert_eq!(s.view("db").await.address, at);
    s.end().await;
}

/// Between two tries of its own a restart does not wait for the next. The first of them fails here, so the next is twice
/// [`AGAIN`] away, and a slow machine is not taken for one that waits.
#[tokio::test(flavor = "multi_thread")]
async fn a_restart_tries_at_once() {
    let (dir, at, _) = left("absent-restart").await;
    let stranger = TcpListener::bind(&at).unwrap();
    let s = daemon(&dir).await;
    tokio::time::sleep(AGAIN + Duration::from_millis(500)).await;
    let_go(stranger);
    let r = tokio::time::timeout(Duration::from_secs(3), s.act(Op::Restart, "db")).await;
    let r = r.unwrap();
    assert!(r.ok, "{}", r.error);
    assert!(echoes(&at).await);
    heals(&s).await;
    s.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn off_is_kept_for_when_it_is_back() {
    let (dir, at, _) = left("absent-off").await;
    let stranger = TcpListener::bind(&at).unwrap();
    let s = daemon(&dir).await;
    assert!(s.act(Op::Off, "db").await.ok);
    let v = s.view("db").await;
    assert!(v.disabled && !v.last_error.is_empty());
    let_go(stranger);
    heals(&s).await;
    assert!(s.view("db").await.disabled);
    assert!(!s.running("db"));
    assert!(s.act(Op::On, "db").await.ok);
    assert!(echoes(&at).await);
    s.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn it_is_deleted_when_nobody_uses_it() {
    let (dir, at, _) = left("absent-rm").await;
    let _stranger = TcpListener::bind(&at).unwrap();
    let s = daemon(&dir).await;
    let r = s.act(Op::Remove, "db").await;
    assert_eq!((r.ok, r.code.as_str()), (false, fault::IN_USE));
    s.keeps("shop", &[]).await;
    let r = s.act(Op::Remove, "db").await;
    assert!(r.ok, "{}", r.error);
    assert!(!s.record().contains("\"db\""));
    let status = s.act(Op::Status, "").await;
    assert_eq!(status.instances.len(), 1);
    assert_eq!(s.act(Op::Restart, "db").await.code, fault::NOT_FOUND);
    s.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_whose_settings_cannot_be_read_is_seen_and_put_right_by_its_project() {
    let (dir, at, other) = left("absent-settings").await;
    spoil(&dir);
    let s = daemon(&dir).await;
    let record = s.record();
    let v = s.view("db").await;
    assert_eq!((v.state.as_str(), v.run.as_str()), ("failed", "echo:1"));
    assert_eq!(v.address, at);
    assert_eq!(v.used_by, [s.project("shop")]);
    assert!(v.last_error.contains("cannot be read"), "{}", v.last_error);
    assert!(echoes(&other).await);
    // Neither a restart nor another project changes them.
    let r = s.act(Op::Restart, "db").await;
    assert!(!r.ok && r.error == v.last_error, "{}", r.error);
    let r = s.call(Op::ShareReady, s.ask("db", "wiki")).await;
    assert!(!r.ok && r.error == v.last_error, "{}", r.error);
    for said in [&r.error, &format!("{v:?}")] {
        assert!(!said.contains(SECRET), "{said}");
    }
    assert_eq!(s.record(), record);
    // Its own project says them, and has its port and its data as before.
    let told = s.told(Op::ShareReady, "db", "shop").await;
    assert_eq!((&told.address, &told.data), (&at, &v.data));
    assert!(echoes(&at).await);
    heals(&s).await;
    s.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_whose_settings_cannot_be_read_is_deleted_when_nobody_uses_it() {
    let (dir, _, _) = left("absent-settings-rm").await;
    spoil(&dir);
    let s = daemon(&dir).await;
    assert_eq!(s.act(Op::Remove, "db").await.code, fault::IN_USE);
    s.keeps("shop", &[]).await;
    let r = s.act(Op::Remove, "db").await;
    assert!(r.ok, "{}", r.error);
    assert!(!s.record().contains("\"db\""));
    s.end().await;
}

/// With names on it is said at its name, where it was told.
#[tokio::test(flavor = "multi_thread")]
async fn it_is_seen_at_its_name() {
    let dir = folder("absent-named");
    let s = daemon_with(&dir, Addressing::Shared).await;
    let by_name = |s: &Shared| ShareAsk {
        no_names: false,
        ..s.ask("db", "shop")
    };
    let told = s.call(Op::ShareReady, by_name(&s)).await.share.unwrap();
    let (host, port) = told.address.rsplit_once(':').unwrap();
    assert_eq!(host, "db.shared.doze");
    s.stopped().await;
    let _stranger = TcpListener::bind(format!("127.0.0.1:{port}")).unwrap();
    let s = daemon_with(&dir, Addressing::Shared).await;
    assert!(s.names().is_empty());
    let seen = s.shares().absent_views(true);
    assert_eq!(seen[0].address, told.address);
    assert_eq!(seen[0].domain, host);
    s.end().await;
}
