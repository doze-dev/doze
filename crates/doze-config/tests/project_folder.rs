//! One project, one folder: a config named as a file, as its folder (`-c <folder>`) or found from inside it keeps its
//! state in the same place. Named as a folder it used to keep `state.json` one folder too high, where a sibling
//! project's daemon wrote the same file.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use doze_config::stack::{Wiring, to_stack};
use doze_config::{Options, load};
use doze_engine::stack::Planner;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use support::{Fixtures, OracleHost};

fn state_file(root: &Path, cwd: &Path, path: &str) -> PathBuf {
    let host = OracleHost {
        home: root.join("home"),
        cwd: cwd.to_owned(),
        zone: None,
    };
    let opts = Options {
        host: &host,
        modules: &Fixtures,
        vars: BTreeMap::new(),
        version: "dev".into(),
        shares: &doze_config::NoShares,
    };
    let cfg = load(path, &opts).unwrap();
    let planner = |_: &doze_config::model::Instance| -> Arc<dyn Planner> { panic!("no module") };
    let w = Wiring {
        planner: &planner,
        outside: &|_| None,
        extra_env: BTreeMap::new(),
        fetch: None,
    };
    assert_eq!(to_stack(&cfg, &w).state_file, cfg.state_file());
    cfg.state_file()
}

#[test]
fn a_config_named_as_a_folder_keeps_its_state_in_that_folder() {
    let root = std::env::temp_dir().join(format!("doze-config-folder-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let shop = root.join("work/shop");
    std::fs::create_dir_all(&shop).unwrap();
    std::fs::create_dir_all(root.join("home")).unwrap();
    std::fs::write(
        shop.join("doze.hcl"),
        "stack = \"s\"\napp \"a\" {\n  run = \"a\"\n}\n",
    )
    .unwrap();
    let want = shop.join(".doze/state.json");
    let abs = shop.to_string_lossy().into_owned();
    assert_eq!(state_file(&root, &root, &abs), want, "-c <folder>");
    assert_eq!(
        state_file(&root, &root, &format!("{abs}/doze.hcl")),
        want,
        "-c <file>"
    );
    assert_eq!(
        state_file(&root, &shop, "doze.hcl"),
        want,
        "from inside the folder"
    );
    assert_eq!(
        state_file(&root, &root.join("work"), "shop"),
        want,
        "-c <relative folder>"
    );
    let _ = std::fs::remove_dir_all(&root);
}
