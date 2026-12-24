//! An edit to a shared container's `per_stack` does not make the container again, though it is an edit doze.hcl's
//! readers see (`crates/doze-config/tests/prints.rs`).

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use doze_config::{Config, Host};
use doze_daemon::container::Want;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A machine whose doze home is this folder.
struct Machine(PathBuf);

impl Host for Machine {
    fn env_lookup(&self) -> doze_hcl::funcs::EnvLookup {
        let home = self.0.to_string_lossy().into_owned();
        Arc::new(move |name: &str| (name == "DOZE_HOME").then(|| home.clone()))
    }
    fn cwd(&self) -> PathBuf {
        self.0.clone()
    }
    fn home_dir(&self) -> Option<PathBuf> {
        Some(self.0.clone())
    }
    fn valid_domain(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn route_domain(&self, host: &str) -> String {
        host.to_owned()
    }
    fn check_certificate(&self, _: &Path, _: &Path, _: &str) -> Result<(), String> {
        Ok(())
    }
}

fn load(home: &Path, image: &str, per_stack: &str) -> Config {
    let shared = home.join("shared");
    std::fs::create_dir_all(&shared).unwrap();
    let file = shared.join("doze.hcl");
    let hcl = format!("container \"db\" {{\n  image = \"{image}\"\n  port = 5432\n{per_stack}}}\n");
    std::fs::write(&file, hcl).unwrap();
    let opts = doze_config::Options {
        host: &Machine(home.to_owned()),
        modules: &doze_config::NoModules,
        vars: std::collections::BTreeMap::new(),
        version: "dev".into(),
        shares: &doze_config::NoShares,
    };
    doze_config::load(&file.to_string_lossy(), &opts).unwrap()
}

#[test]
fn an_edit_to_per_stack_does_not_remake_the_container() {
    let home = std::env::temp_dir().join(format!("doze-daemon-per-stack-{}", std::process::id()));
    let made_from = |image: &str, per_stack: &str| {
        let cfg = load(&home, image, per_stack);
        let db = cfg.instance("db").unwrap();
        let print = Want::new(&cfg, db, db.container().unwrap()).fingerprint();
        (print, cfg.block_fingerprints()["db"].clone())
    };
    let (none, _) = made_from("a", "");
    let (one, block_one) = made_from("a", "  per_stack {\n    url = \"db://$HOST\"\n  }\n");
    let (two, block_two) = made_from(
        "a",
        "  per_stack {\n    setup = \"x\"\n    url = \"db://$HOST/$STACK\"\n  }\n",
    );
    assert_eq!([&one, &two], [&none, &none]);
    assert!(!block_one.runs_as(&block_two));
    assert_ne!(made_from("b", "").0, none);
    let _ = std::fs::remove_dir_all(&home);
}
