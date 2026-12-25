//! A daemon that may not open the engine's socket, asked by a project that may, and by one that may not.
#![allow(clippy::unwrap_used)]

use crate::share::fake::{daemon, folder};
use doze_control::{Op, ShareAsk, fault};
use std::os::unix::fs::PermissionsExt as _;

#[tokio::test]
async fn shut_out_of_the_engine_it_ends_only_for_a_project_that_is_not() {
    let s = daemon(&folder("login")).await;
    let socket = crate::container::engine_socket(&s.dir.join("home"));
    std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
    let mode = |m| {
        std::fs::write(&socket, "").unwrap();
        std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(m)).unwrap();
    };
    let ask = |opens_engine| ShareAsk {
        opens_engine,
        ..s.ask("db", "shop")
    };
    mode(0o600);
    assert!(s.call(Op::ShareJoin, ask(true)).await.ok, "it may open it");
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o000)).unwrap();
    s.call(Op::ShareJoin, ask(false)).await;
    let looks = ShareAsk {
        check: true,
        ..ask(true)
    };
    s.call(Op::ShareJoin, looks).await;
    assert!(!s.d.inner.door.is_shut(), "nobody else could do better");
    let r = s.call(Op::ShareJoin, ask(true)).await;
    assert_eq!(r.code, fault::LEAVING, "{}", r.error);
    assert!(s.d.inner.door.is_shut());
    s.end().await;
}
