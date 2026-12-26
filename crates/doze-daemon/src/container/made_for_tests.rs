//! What the labels say of whose a container is, and that one without a word of doze's is left alone.
#![allow(clippy::unwrap_used)]

use super::super::engine::ensure;
use super::super::first_start::FirstStart;
use super::*;
use doze_containers_client::fake::FakeEngine;
use serde_json::json;
use std::path::Path;
use std::sync::Mutex;

/// The block `db` of the stack `shop`, in the folder `dir`.
fn want(dir: &Path) -> (Want, FirstStart) {
    let src = "stack = \"shop\"\ncontainer \"db\" {\n  image = \"db:1\"\n}\n";
    let path = dir.join("doze.hcl").to_string_lossy().into_owned();
    let home = dir.join("h").to_string_lossy().into_owned();
    let env = BTreeMap::from([("DOZE_HOME".to_owned(), home)]);
    let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
        doze_config::parse(src, &path, o, true)
    })
    .unwrap();
    let i = cfg.instance("db").unwrap();
    (
        Want::new(&cfg, i, i.container().unwrap()),
        FirstStart::of(&cfg, "db"),
    )
}

fn labels(all: &[(&str, &str)]) -> BTreeMap<String, String> {
    let owned = |(k, v): &(&str, &str)| ((*k).to_owned(), (*v).to_owned());
    all.iter().map(owned).collect()
}

#[test]
fn a_container_is_the_blocks_only_when_it_says_so() {
    let (mut want, _) = want(Path::new("/p"));
    let not_dozes = |shared| Some(Elses::NotDozes { shared });
    for (its, whose) in [
        (labels(&[]), not_dozes(false)),
        (
            labels(&[("com.docker.compose.project", "shop")]),
            not_dozes(false),
        ),
        (labels(&[(STACK_LABEL, "shop"), (BLOCK_LABEL, "db")]), None),
        (labels(&[(STACK_LABEL, "shop")]), None),
        (
            labels(&[(STACK_LABEL, "shop"), (BLOCK_LABEL, "x")]),
            Some(Elses::Block("x".into())),
        ),
        (
            labels(&[(STACK_LABEL, "blog"), (BLOCK_LABEL, "db")]),
            Some(Elses::Stack("blog".into(), Some("db".into()))),
        ),
    ] {
        assert_eq!(want.container_elses(&its), whose, "{its:?}");
    }
    assert_eq!(want.elses(&labels(&[])), None, "a volume may be a person's");
    want.stack = doze_projects::shared::NAME.to_owned();
    assert_eq!(want.container_elses(&labels(&[])), not_dozes(true));
}

/// It has the name of the block's container, and somebody's work in it.
#[test]
fn a_container_that_doze_did_not_make_is_not_replaced() {
    let dir = std::env::temp_dir().join(format!("dzmf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let id = format!("{:0<64}", "a1");
    let digest = format!("sha256:{:0<64}", "bb");
    let script = [
        json!({"hello": {"proto": 1, "version": "0.1.0"}}),
        json!({"on": "container.inspect", "repeat": true, "frames": [{"ok": {"container": {
            "id": id, "name": "shop-db", "image": "db:1", "image_digest": digest, "phase": "running",
            "created_ms": 1, "request": {}, "sleep": {"rule": "never"}}}}]}),
    ];
    let lines = script.map(|l| l.to_string()).join("\n");
    let fake = FakeEngine::start(&dir.join("r"), &lines).unwrap();
    let (want, first) = want(&dir);
    let why = ensure(
        fake.socket(),
        &want,
        &first,
        &Mutex::default(),
        &Default::default(),
    )
    .unwrap_err();
    assert_eq!(
        why,
        "the container shop-db has the name that this block's gets, and doze did not make it, so it stays as it is. \
         Rename it, or remove it (`doze containers rm shop-db`), or give the block another name in doze.hcl"
    );
    let ops = fake.ops();
    assert!(ops.iter().all(|o| o == "container.inspect"), "{ops:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
