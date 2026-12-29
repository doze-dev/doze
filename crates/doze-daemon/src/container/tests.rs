//! A container block against the scripted engine (`doze-containers-client`'s fake): what is asked for at `up`, in
//! what order, and what is left alone. The real engine is `just shared-proof`'s.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::engine::{Prepared, ensure};
use super::first_start::{FirstStart, VOLUME_LABEL};
use super::request::Private;
use super::{ContainerPlanner, Want};
use doze_containers_client::fake::FakeEngine;
use std::collections::BTreeMap;
use std::path::PathBuf;

const HELLO: &str = r#"{"hello": {"proto": 1, "version": "0.1.0"}}"#;
const NOT_THERE: &str = r#"{"on": "container.inspect", "frames": [{"err": {"code": "not-found", "message": "no such container: shop-search"}}]}"#;
const NO_IMAGES: &str =
    r#"{"on": "image.list", "repeat": true, "frames": [{"ok": {"images": []}}]}"#;
const PULLED: &str = r#"{"on": "image.pull", "frames": [{"ok": {"done": {}}}, {"event": {"seq": 1, "at_ms": 1, "event": "pull", "step": "ready", "digest": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "references": ["getmeili/meilisearch:v1.11"], "platform": {"os": "linux", "architecture": "arm64"}, "unique_bytes": 1, "shared_bytes": 0, "pulled_ms": 1}}, {"end": {}}]}"#;
const NO_VOLUMES: &str = r#"{"on": "volume.list", "frames": [{"ok": {"volumes": []}}]}"#;
const VOLUME_MADE: &str = r#"{"on": "volume.create", "frames": [{"ok": {"volume": {"name": "shop-search-data", "bytes": 0, "used_by": [], "anonymous": false}}}]}"#;
const CREATED: &str = r#"{"on": "container.create", "frames": [{"ok": {"container": {"id": "5ea7000000000000000000000000000000000000000000000000000000000000", "name": "shop-search", "image": "getmeili/meilisearch:v1.11", "image_digest": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "phase": "created", "created_ms": 1, "request": {}, "sleep": {"rule": "never"}}}}]}"#;

const BLOCK: &str = r#"
stack = "shop"
container "search" {
  image = "getmeili/meilisearch:v1.11"
  port  = 7700
  env   = { MEILI_ENV = "development" }
  volume "data" { path = "/meili_data" }
}
"#;

/// A scratch folder, removed when dropped (short: the engine's socket path is held to 103 bytes on macOS).
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("dzs1-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn want(dir: &std::path::Path, src: &str) -> Want {
    planner(dir, src).want().clone()
}

fn config(dir: &std::path::Path, src: &str) -> doze_config::Config {
    let path = dir.join("doze.hcl").to_string_lossy().into_owned();
    let env = BTreeMap::from([(
        "DOZE_HOME".to_owned(),
        dir.join("home").to_string_lossy().into_owned(),
    )]);
    crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
        doze_config::parse(src, &path, o, false)
    })
    .unwrap()
}

/// What is asked of the containers before a start opens no `env_file` that is a pipe: that waits for who writes to it.
#[cfg(unix)]
#[test]
fn a_look_opens_no_pipe() {
    let d = Scratch::new("pipe");
    let pipe = d.0.join("search.env");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    let block = BLOCK.replace("port ", "env_file = \"search.env\"\n  port ");
    let cfg = config(&d.0, &block);
    let i = cfg.instance("search").unwrap();
    let file = &i.container().unwrap().env_file;
    assert_eq!(std::path::Path::new(file), pipe);
    let (sent, done) = std::sync::mpsc::channel();
    let old = d.0.join("old");
    let looks = cfg.clone();
    std::thread::spawn(move || {
        let names = ["search".to_owned()];
        let _ = super::inherited_by(&looks);
        let _ = super::holder(&looks, &old, true);
        let _ = super::holder(&looks, &old, false);
        let _ = super::unseen_by(&looks);
        let held = super::let_go::held(&looks, &names, super::let_go::Asked::Reset);
        let _ = super::let_go::take(&looks, &held, super::let_go::Asked::Reset);
        let _ = sent.send(());
    });
    // One that opened it waits for ever, in its thread, which ends with the test's process.
    let within = std::time::Duration::from_secs(30);
    assert!(done.recv_timeout(within).is_ok(), "one opened the pipe");
}

fn record(dir: &std::path::Path) -> FirstStart {
    FirstStart::of(&config(dir, BLOCK), "search")
}

fn planner(dir: &std::path::Path, src: &str) -> ContainerPlanner {
    let cfg = config(dir, src);
    let i = cfg.instance("search").unwrap().clone();
    ContainerPlanner::new(&cfg, &i, "doze".into()).unwrap()
}

fn script(lines: &[&str]) -> String {
    let mut all = vec![HELLO];
    all.extend_from_slice(lines);
    all.join("\n")
}

#[test]
fn up_pulls_the_missing_image_makes_the_volume_and_creates_without_starting() {
    let s = Scratch::new("new");
    let w = want(&s.0, BLOCK);
    assert_eq!(w.container, "shop-search");
    assert_eq!(w.volumes, ["shop-search-data"]);
    let fake = FakeEngine::start(
        &s.0.join("run"),
        &script(&[
            NOT_THERE,
            NO_IMAGES,
            PULLED,
            NO_VOLUMES,
            VOLUME_MADE,
            NO_VOLUMES,
            CREATED,
            NO_VOLUMES,
        ]),
    )
    .unwrap();
    let p: Prepared = ensure(
        fake.socket(),
        &w,
        &record(&s.0),
        &Default::default(),
        &Default::default(),
    )
    .unwrap();
    assert_eq!(
        fake.ops(),
        [
            "container.inspect",
            "image.list",
            "image.pull",
            "volume.list",
            "volume.create",
            "volume.list",
            "container.create",
            "image.list",
            "volume.list"
        ]
    );
    assert!(p.private.main.is_some_and(|p| p > 0));
    let create = fake
        .seen()
        .into_iter()
        .find(|l| l.contains("container.create"))
        .unwrap();
    for part in [
        r#""name":"shop-search""#,
        r#""stack":"shop""#,
        r#""dev.doze.stack":"shop""#,
        r#""dev.doze.block":"search""#,
        r#""dev.doze.ca":"true""#,
        r#""MEILI_ENV=development""#,
        r#""container_port":7700"#,
        r#""host_ip":"127.0.0.1""#,
        r#""rule":"never""#,
        r#""init":true"#,
    ] {
        assert!(create.contains(part), "{part} not in {create}");
    }
    assert!(
        !fake.ops().contains(&"container.start".to_owned()),
        "up starts nothing"
    );
    volume_noted(&s.0, &fake.seen());
}

/// The volume has an id, and what it is about to be filled with is noted under it.
fn volume_noted(dir: &std::path::Path, sent: &[String]) {
    let volume = sent.iter().find(|l| l.contains("volume.create")).unwrap();
    let volume: serde_json::Value = serde_json::from_str(volume).unwrap();
    let id = volume["labels"][VOLUME_LABEL].as_str().unwrap();
    assert_eq!(id.len(), 32);
    let noted = config(dir, BLOCK).cluster_dir("search");
    let noted = std::path::Path::new(&noted).join("first-start.json");
    let noted: serde_json::Value = serde_json::from_slice(&std::fs::read(noted).unwrap()).unwrap();
    assert_eq!(noted["shop-search-data"]["id"], id);
    assert!(noted["shop-search-data"]["values"]["MEILI_ENV"].is_string());
}

/// `docker rm` while the daemon runs: its next start makes it again, and one that is there is not looked for twice.
#[test]
fn one_that_a_person_deleted_is_made_again() {
    let s = Scratch::new("deleted");
    let p = planner(&s.0, BLOCK);
    let there = CREATED.replace("container.create", "container.inspect");
    let made = [
        // Whose the names are.
        NOT_THERE,
        NO_VOLUMES,
        NOT_THERE,
        NO_IMAGES,
        PULLED,
        NO_VOLUMES,
        VOLUME_MADE,
        // For unnamed ones that a container before it left.
        NO_VOLUMES,
        CREATED,
        NO_VOLUMES,
    ];
    let mut lines = made.to_vec();
    lines.extend([there.as_str(), NOT_THERE]);
    lines.extend(made);
    let fake = FakeEngine::start(p.socket().parent().unwrap(), &script(&lines)).unwrap();
    let first = p.prepare().unwrap();
    assert_eq!(p.prepare().unwrap(), first);
    // Its image is looked at once more when it is made.
    assert_eq!(fake.ops().len(), made.len() + 2);
    p.prepare().unwrap();
    let created = |o: &&String| *o == "container.create";
    assert_eq!(fake.ops().iter().filter(created).count(), 2);
    // An engine that is away says nothing of it.
    drop(fake);
    p.prepare().unwrap();
}

#[test]
fn a_container_made_from_the_same_block_is_kept_and_its_port_read_back() {
    let s = Scratch::new("same");
    let w = want(&s.0, BLOCK);
    let request = serde_json::to_value(w.request(&Private::at(41234), &[])).unwrap();
    let view = serde_json::json!({"on": "container.inspect", "frames": [{"ok": {"container": {
        "id": "5ea7000000000000000000000000000000000000000000000000000000000000", "name": "shop-search",
        "image": "getmeili/meilisearch:v1.11",
        "image_digest": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        "phase": "exited", "created_ms": 1, "request": request, "sleep": {"rule": "never"}}}}]});
    let fake = FakeEngine::start(&s.0.join("run"), &script(&[&view.to_string()])).unwrap();
    let p = ensure(
        fake.socket(),
        &w,
        &record(&s.0),
        &Default::default(),
        &Default::default(),
    )
    .unwrap();
    assert_eq!(p.private.main, Some(41234));
    assert_eq!(
        fake.ops(),
        ["container.inspect"],
        "nothing pulled, made or removed"
    );
}

/// The container as it was made from other settings, with `mounts` in it.
fn older(w: &Want, mounts: &[doze_runspec::Mount]) -> String {
    let mut request = serde_json::to_value(w.request(&Private::at(41234), &[])).unwrap();
    request["labels"]["dev.doze.spec"] = "other".into();
    let mut all: Vec<doze_runspec::Mount> = w.request.mounts.clone();
    all.extend(mounts.iter().cloned());
    request["mounts"] = serde_json::to_value(all).unwrap();
    serde_json::json!({"on": "container.inspect", "frames": [{"ok": {"container": {
        "id": "01d0".to_owned() + &"0".repeat(60), "name": w.container, "image": w.image,
        "image_digest": format!("sha256:{}", "b".repeat(64)),
        "phase": "running", "created_ms": 1, "request": request, "sleep": {"rule": "never"}}}}]})
    .to_string()
}

#[test]
fn a_container_from_an_older_block_is_made_again_and_its_volume_kept() {
    let s = Scratch::new("older");
    let w = want(&s.0, BLOCK);
    let older = want(&s.0, &BLOCK.replace("development", "production"));
    assert_ne!(w.fingerprint(), older.fingerprint());
    let request = serde_json::to_value(older.request(&Private::at(41234), &[])).unwrap();
    let view = serde_json::json!({"on": "container.inspect", "frames": [{"ok": {"container": {
        "id": "01d0000000000000000000000000000000000000000000000000000000000000", "name": "shop-search",
        "image": "getmeili/meilisearch:v1.11",
        "image_digest": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        "phase": "exited", "created_ms": 1, "request": request, "sleep": {"rule": "never"}}}}]});
    let have_image = r#"{"on": "image.list", "repeat": true, "frames": [{"ok": {"images": [{"digest": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "references": ["docker.io/getmeili/meilisearch:v1.11"], "platform": {"os": "linux", "architecture": "arm64"}, "unique_bytes": 1, "shared_bytes": 0, "pulled_ms": 1}]}}]}"#;
    let have_volume = r#"{"on": "volume.list", "repeat": true, "frames": [{"ok": {"volumes": [{"name": "shop-search-data", "bytes": 9, "used_by": [], "anonymous": false}]}}]}"#;
    let stopped = r#"{"on": "container.stop", "frames": [{"err": {"code": "unchanged", "message": "not running"}}]}"#;
    let removed = r#"{"on": "container.remove", "frames": [{"ok": {"done": {}}}]}"#;
    let fake = FakeEngine::start(
        &s.0.join("run"),
        &script(&[
            &view.to_string(),
            stopped,
            removed,
            &have_image.replace("arm64", super::reset_tests::HERE),
            have_volume,
            CREATED,
        ]),
    )
    .unwrap();
    ensure(
        fake.socket(),
        &w,
        &record(&s.0),
        &Default::default(),
        &Default::default(),
    )
    .unwrap();
    assert_eq!(
        fake.ops(),
        [
            "container.inspect",
            "image.list",
            "volume.list",
            "volume.list",
            "container.stop",
            "container.remove",
            "volume.list",
            "container.create",
            "image.list",
            "volume.list"
        ]
    );
    super::settle_tests::names_no_limit(&fake);
    let remove = fake
        .seen()
        .into_iter()
        .find(|l| l.contains("container.remove"))
        .unwrap();
    assert!(remove.contains(r#""volumes":false"#), "{remove}");
}

#[test]
fn no_engine_is_said_with_how_to_have_one() {
    let s = Scratch::new("none");
    let w = want(&s.0, BLOCK);
    let at = s.0.join("run").join("engine.sock");
    let e = ensure(
        &at,
        &w,
        &record(&s.0),
        &Default::default(),
        &Default::default(),
    )
    .unwrap_err();
    assert!(
        e.contains("which isn't installed yet") && e.contains("doze containers install"),
        "{e}"
    );
}

#[test]
fn a_container_without_a_port_stays_on_and_one_with_a_port_sleeps_behind_doze() {
    let s = Scratch::new("plan");
    let w = want(&s.0, BLOCK);
    let p = ContainerPlanner {
        want: w,
        socket: "/x/engine.sock".into(),
        home: s.0.join("home"),
        dir: PathBuf::new(),
        place: Default::default(),
        agreed: Default::default(),
        any_image: Default::default(),
        held: Default::default(),
        image: Default::default(),
        making: Default::default(),
        ends: Default::default(),
        replaced: Default::default(),
        work: Default::default(),
        volumes: Default::default(),
        says_within: std::time::Duration::from_secs(1),
        program: "/bin/doze".into(),
        first: record(&s.0),
        ready: Default::default(),
        seen: Default::default(),
        uses_ended: Default::default(),
        unopened: Default::default(),
        looks: Default::default(),
        began: Default::default(),
        eyes: Default::default(),
    };
    let fronted = p.planned(&Prepared {
        id: "i".into(),
        private: Private::at(40001),
    });
    assert!(!fronted.supervised);
    assert_eq!(fronted.endpoint.backend, "127.0.0.1:40001");
    let proc = &fronted.plan.processes[0];
    assert_eq!(proc.program, "/bin/doze");
    assert_eq!(
        proc.args[..3],
        ["__container", "--socket", "/x/engine.sock"]
    );
    assert!(
        matches!(&proc.ready, Some(doze_module_proto::msg::run::Ready::Tcp(a)) if a == "127.0.0.1:40001")
    );
    let alone = p.planned(&Prepared {
        id: "i".into(),
        private: Private::default(),
    });
    assert!(alone.supervised && alone.plan.processes[0].ready.is_none());
}

/// The containers engine uninstalled on purpose (its note in the install record) blocks a container block: the reason
/// and the fix, and the engine is not asked (there is none). A fresh machine and an installed engine block nothing.
#[test]
fn an_engine_uninstalled_on_purpose_blocks_the_block_and_asks_nothing() {
    use doze_engine::Planner;
    let s = Scratch::new("gone");
    let home = s.0.join("home");
    let planner = |port: Option<u16>| {
        let mut w = want(&s.0, BLOCK);
        w.port = port;
        ContainerPlanner {
            want: w,
            socket: s.0.join("run").join("engine.sock"),
            home: home.clone(),
            dir: PathBuf::new(),
            place: Default::default(),
            agreed: Default::default(),
            any_image: Default::default(),
            held: Default::default(),
            image: Default::default(),
            making: Default::default(),
            ends: Default::default(),
            replaced: Default::default(),
            work: Default::default(),
            volumes: Default::default(),
            says_within: std::time::Duration::from_secs(1),
            program: "/bin/doze".into(),
            first: record(&s.0),
            ready: Default::default(),
            seen: Default::default(),
            uses_ended: Default::default(),
            unopened: Default::default(),
            looks: Default::default(),
            began: Default::default(),
            eyes: Default::default(),
        }
    };
    let install = home.join("containers/engine/state.json");
    assert_eq!(planner(Some(7700)).blocked(), None, "a fresh machine");
    std::fs::create_dir_all(install.parent().unwrap()).unwrap();
    std::fs::write(&install, r#"{"in_use": "0.3.0-aaaaaaaaaaaa"}"#).unwrap();
    assert_eq!(planner(Some(7700)).blocked(), None, "installed");
    std::fs::write(
        &install,
        r#"{"uninstalled": {"at_ms": 1796947200000, "by": "doze"}}"#,
    )
    .unwrap();
    let fronted = planner(Some(7700));
    let why = fronted.blocked().unwrap();
    assert_eq!(
        why,
        "the containers engine is uninstalled (removed on 2026-12-11): `doze containers install` puts it back"
    );
    assert_eq!(fronted.prepare().unwrap_err(), why, "nothing dialled");
    assert!(
        planner(None)
            .blocked()
            .unwrap()
            .ends_with("puts it back, then `doze restart search`")
    );
}

/// The engine is told how to judge it ready, in the block's words, and only what the block says. It is told apart from
/// what the container is made from: an edit of `ready` or `ready_timeout` makes no container again (one with no named
/// volume would lose its data), and neither does an upgrade to a doze that says it.
#[test]
fn how_it_is_judged_ready_is_no_part_of_what_it_is_made_from() {
    use doze_containers_proto::control::ReadyProbe;
    use doze_containers_proto::labels::{READY, READY_WITHIN};
    let s = Scratch::new("judged");
    let with = |line: &str| {
        want(
            &s.0,
            &BLOCK.replace("port  = 7700", &format!("port  = 7700\n  {line}")),
        )
    };
    let plain = want(&s.0, BLOCK);
    assert_eq!(
        (plain.judged().probe, plain.judged().within_ms),
        (None, None)
    );
    let same = |w: &Want, line: &str| {
        let labels = &w.request(&Private::at(40002), &[]).labels;
        assert!(!labels.contains_key(READY) && !labels.contains_key(READY_WITHIN));
        assert_eq!(w.fingerprint(), plain.fingerprint(), "{line}");
    };
    same(&plain, "nothing said");
    let sh = |c: &str| ReadyProbe::Exec(vec!["/bin/sh".into(), "-c".into(), c.into()]);
    for (line, want) in [
        ("ready = tcp()", ReadyProbe::Port),
        (
            "ready = http(\"/health\")",
            ReadyProbe::Http {
                port: None,
                path: "/health".into(),
            },
        ),
        (
            "ready = log(\"up: [ok]\")",
            ReadyProbe::Log("up: [ok]".into()),
        ),
        (
            "ready = exec(\"pg_isready -U 'my app'\")",
            sh("pg_isready -U 'my app'"),
        ),
        ("ready = exec(\"[ -f /up ]\")", sh("[ -f /up ]")),
    ] {
        let w = with(line);
        let probe = w.judged().probe.map(|p| ReadyProbe::parse(&p).unwrap());
        assert_eq!(probe, Some(want), "{line}");
        same(&w, line);
    }
    for (line, within) in [
        ("ready_timeout = \"60s\"", 60_000),
        ("ready_timeout = \"5m\"", 300_000),
        ("ready_timeout = \"5h\"", 3_600_000),
    ] {
        let w = with(line);
        assert_eq!(w.judged().within_ms, Some(within), "{line}");
        same(&w, line);
    }
}

/// What a doze from before readiness made this block's container from: the same, so its container is kept.
/// How long it gets to stop is the containers engine's to keep, which takes it when the container is made; without one the
/// request says nothing, and a container from before stays as it is.
#[test]
fn its_stop_timeout_goes_with_the_request() {
    let s = Scratch::new("stop-timeout");
    let plain = want(&s.0, BLOCK);
    assert_eq!(plain.request.stop_timeout, None);
    let said = BLOCK.replace("port  = 7700", "port  = 7700\n  stop_timeout = \"45s\"");
    let said = want(&s.0, &said);
    assert_eq!(said.request.stop_timeout, Some(45));
    assert_ne!(said.fingerprint(), plain.fingerprint());
}

#[test]
fn a_container_made_before_is_not_made_again() {
    let s = Scratch::new("before");
    assert_eq!(want(&s.0, BLOCK).fingerprint(), "1a9781797a134073");
}

/// What the hash is of is written out by the names doze gave it once, not by those that a type has in this version: a new
/// field of a request is no change of anybody's block. When this fails because a field came: leave the writing as it is, and
/// add a line of its own to the print for a block that sets it.
#[test]
fn what_the_fingerprint_is_of_is_written_out_as_it_always_was() {
    let s = Scratch::new("written");
    std::fs::create_dir_all(s.0.join("conf")).unwrap();
    let all = r#"
stack = "shop"
container "search" {
  image      = "getmeili/meilisearch:v1.11"
  port       = 7700
  command    = ["a", "it's \"b\""]
  entrypoint = ["/bin/sh"]
  user       = "1:2"
  workdir    = "/w"
  platform   = "linux/arm64"
  init       = false
  env = { A = "1", B = "tab\t" }
  volume "data" { path = "/meili_data" }
  mount { 
    source = "./conf"
    path   = "/conf"
    read_only = true
  }
}
"#;
    for src in [BLOCK, all] {
        let mut r = want(&s.0, src).request;
        r.labels.remove(super::request::SPEC_LABEL);
        r.labels.remove(super::request::PORT_LABEL);
        assert_eq!(super::request::written_out(&r), format!("{r:?}"));
    }
}

#[test]
fn host_port_moves_doze_and_leaves_the_containers_own_port() {
    let s = Scratch::new("host");
    let src = BLOCK.replace("port  = 7700", "port  = 80\n  host_port = 8088");
    let w = want(&s.0, &src);
    assert_eq!(
        w.port,
        Some(80),
        "the engine publishes the image's own port"
    );
    let r = serde_json::to_string(&w.request(&Private::at(40002), &[])).unwrap();
    assert!(r.contains(r#""container_port":80"#), "{r}");
}

/// A stack fronts a container block's port as http by its name (`search.shop.doze`), except a known database or
/// cache's: that is served as TCP at `pg.shop.doze:5432`, and never becomes `http://pg.shop.doze`.
#[test]
fn a_database_block_is_never_fronted_as_http() {
    let s = Scratch::new("tcp");
    let src = r#"
stack = "shop"
container "pg" {
  image = "postgres:17"
  port  = 5432
}
container "search" {
  image = "getmeili/meilisearch:v1.11"
  port  = 7700
}
"#;
    let path = s.0.join("doze.hcl").to_string_lossy().into_owned();
    let env = BTreeMap::from([(
        "DOZE_HOME".to_owned(),
        s.0.join("home").to_string_lossy().into_owned(),
    )]);
    let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
        doze_config::parse(src, &path, o, false)
    })
    .unwrap();
    assert!(!crate::entry::speaks_http(cfg.instance("pg").unwrap()));
    assert!(crate::entry::speaks_http(cfg.instance("search").unwrap()));
}

/// `protocol` publishes the port for what it carries, and a block whose port carries UDP is made again when that
/// changes (a TCP block hashes as it did before UDP, so the upgrade makes nothing again).
#[test]
fn a_udp_port_is_published_as_udp_and_a_tcp_fingerprint_is_unchanged() {
    use doze_runspec::Protocol;
    let s = Scratch::new("udp");
    let tcp = want(&s.0, BLOCK);
    let both = want(
        &s.0,
        &BLOCK.replace("port  = 7700", "port  = 7700\n  protocol = \"both\""),
    );
    let udp = want(
        &s.0,
        &BLOCK.replace("port  = 7700", "port  = 7700\n  protocol = \"udp\""),
    );
    let carried = |w: &Want| -> Vec<Protocol> {
        w.request(&Private::at(45000), &[])
            .ports
            .iter()
            .map(|p| p.protocol)
            .collect()
    };
    assert_eq!(carried(&tcp), [Protocol::Tcp]);
    assert_eq!(carried(&both), [Protocol::Tcp, Protocol::Udp]);
    assert_eq!(carried(&udp), [Protocol::Udp]);
    assert_ne!(tcp.fingerprint(), udp.fingerprint());
    assert_ne!(both.fingerprint(), udp.fingerprint());
}

/// Other settings whose image cannot be had (a mistyped tag, no network): what is there stays, and runs on.
#[test]
fn a_container_is_not_removed_before_its_new_image_is_there() {
    let s = Scratch::new("nopull");
    let w = want(&s.0, BLOCK);
    let there = older(&w, &[]);
    let bad = r#"{"on": "image.pull", "frames": [{"err": {"code": "not-found", "message": "no such image"}}]}"#;
    let fake = FakeEngine::start(&s.0.join("run"), &script(&[&there, NO_IMAGES, bad])).unwrap();
    let e = ensure(
        fake.socket(),
        &w,
        &record(&s.0),
        &Default::default(),
        &Default::default(),
    )
    .unwrap_err();
    assert!(e.contains("no such image"), "{e}");
    assert_eq!(
        fake.ops(),
        ["container.inspect", "image.list", "image.pull"]
    );
}
