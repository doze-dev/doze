//! An edit to a shared container's `per_stack` does not make the container again, though it is an edit doze.hcl's
//! readers see (`crates/doze-config/tests/prints.rs`).

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use doze_config::{Config, host::OsHost};
use doze_daemon::container::Want;
use std::path::Path;

struct Domains;

impl doze_config::DomainChecks for Domains {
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
    // Forward slashes: a Windows path's backslashes would be read as escapes.
    let home = home.to_string_lossy().replace('\\', "/");
    let hcl = format!(
        "home = \"{home}\"\ncontainer \"db\" {{\n  image = \"{image}\"\n  port = 5432\n{per_stack}}}\n"
    );
    std::fs::write(&file, hcl).unwrap();
    let opts = doze_config::Options {
        host: &OsHost { domains: &Domains },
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
