//! A container with more ports than one: each is published by itself, read back from what was made.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::engine::ensure;
use super::first_start::FirstStart;
use super::request::{Private, Want};
use doze_containers_client::fake::FakeEngine;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const HELLO: &str = r#"{"hello": {"proto": 1, "version": "0.1.10"}}"#;
pub(super) const PLAIN: &str = "  image = \"rabbitmq:4-management\"\n  port = 5672\n";
pub(super) const WEB: &str = "  port \"web\" { port = 15672 }\n  port \"dns\" {\n    port = 53\n    host_port = 5353\n    protocol = \"both\"\n  }\n";

pub(super) fn of(dir: &Path, body: &str) -> (Want, FirstStart) {
    let src = format!("stack = \"shop\"\ncontainer \"queue\" {{\n{body}}}\n");
    let path = dir.join("doze.hcl").to_string_lossy().into_owned();
    let env = BTreeMap::from([(
        "DOZE_HOME".to_owned(),
        dir.join("home").to_string_lossy().into_owned(),
    )]);
    let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
        doze_config::parse(&src, &path, o, false)
    })
    .unwrap();
    let i = cfg.instance("queue").unwrap();
    (
        Want::new(&cfg, i, i.container().unwrap()),
        FirstStart::of(&cfg, "queue"),
    )
}

pub(super) fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dzd-ports-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn private() -> Private {
    Private {
        main: Some(41000),
        beside: BTreeMap::from([("web".to_owned(), 41001), ("dns".to_owned(), 41002)]),
    }
}

#[test]
fn each_port_is_published_by_itself_and_read_back() {
    let dir = folder("published");
    let (w, first) = of(&dir, &format!("{PLAIN}{WEB}"));
    let request = w.request(&private(), &[]);
    let all: Vec<String> = request
        .ports
        .iter()
        .map(|p| format!("{:?} {} {:?}", p.host_port, p.container_port, p.protocol))
        .collect();
    assert_eq!(
        all,
        [
            "Fixed(41000) 5672 Tcp",
            "Fixed(41001) 15672 Tcp",
            "Fixed(41002) 53 Tcp",
            "Fixed(41002) 53 Udp"
        ]
    );
    let view = serde_json::json!({"on": "container.inspect", "frames": [{"ok": {"container": {
        "id": "5e".repeat(32), "name": "shop-queue", "image": "rabbitmq:4-management",
        "image_digest": format!("sha256:{}", "b".repeat(64)), "phase": "exited", "created_ms": 1,
        "request": serde_json::to_value(&request).unwrap(), "sleep": {"rule": "never"}}}}]});
    let fake = FakeEngine::start(&dir.join("run"), &format!("{HELLO}\n{view}\n")).unwrap();
    let made = ensure(
        fake.socket(),
        &w,
        &first,
        &Default::default(),
        &Default::default(),
    )
    .unwrap();
    assert_eq!(made.private, private());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A port more is another container; a block without one is what it was before there were any.
#[test]
fn a_port_more_makes_the_container_anew() {
    let dir = folder("anew");
    let (plain, with) = (of(&dir, PLAIN).0, of(&dir, &format!("{PLAIN}{WEB}")).0);
    let moved = of(&dir, &format!("{PLAIN}{WEB}").replace("5353", "5354")).0;
    assert_ne!(plain.fingerprint(), with.fingerprint());
    // Where it is reached is doze's own, not the container's.
    assert_eq!(moved.fingerprint(), with.fingerprint());
}

/// The same blocks in another order are the same container.
#[test]
fn the_order_of_the_port_blocks_makes_nothing_anew() {
    let dir = folder("order");
    let (a, b) = (
        "  port \"a\" { port = 1111 }\n",
        "  port \"b\" { port = 2222 }\n",
    );
    let print = |body: String| of(&dir, &body).0.fingerprint();
    assert_eq!(
        print(format!("{PLAIN}{a}{b}")),
        print(format!("{PLAIN}{b}{a}"))
    );
    assert_ne!(
        print(format!("{PLAIN}{a}{b}")),
        print(format!("{PLAIN}{a}"))
    );
}

/// Which of its ports decides is not the engine's to know (`main_port.rs`): it is asked as of a container that has one.
#[test]
fn the_engine_is_asked_for_no_port_beside_the_main_one() {
    let dir = folder("ready");
    for (body, want) in [
        (PLAIN.to_owned(), None),
        (format!("{PLAIN}{WEB}"), None),
        (format!("{PLAIN}{WEB}  ready = tcp()\n"), None),
        (format!("{PLAIN}  ready = tcp()\n"), Some("Port")),
        (
            format!("{PLAIN}{WEB}  ready = http(\"/up\")\n"),
            Some("Http { port: Some(5672), path: \"/up\" }"),
        ),
    ] {
        let probe = of(&dir, &body).0.judged().probe;
        let probe = probe.map(|p| {
            let read = doze_containers_proto::control::ReadyProbe::parse(&p).unwrap();
            format!("{read:?}")
        });
        assert_eq!(probe.as_deref(), want, "{body}");
    }
}
