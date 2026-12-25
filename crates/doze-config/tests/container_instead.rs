//! A block of a module doze does not have, whose program runs as a container: refused at the block, with the container
//! block to write in its place. In both passes, and in the older forms of a module block.

#![allow(clippy::unwrap_used, clippy::panic)]

mod support;

use doze_config::kinds::CONTAINER_INSTEAD;
use doze_config::{Options, parse};
use std::collections::BTreeMap;
use std::path::PathBuf;
use support::{Fixtures, OracleHost};

/// The summary and the detail of the refusal of `src`.
fn refused(src: &str, shape: bool) -> (String, String) {
    let host = OracleHost {
        home: PathBuf::from("/h"),
        cwd: PathBuf::from("/h/shop"),
        zone: None,
    };
    let opts = Options {
        host: &host,
        modules: &Fixtures,
        vars: BTreeMap::new(),
        version: "dev".into(),
        shares: &doze_config::NoShares,
    };
    let e = parse(src, "doze.hcl", &opts, shape).unwrap_err();
    let d = e
        .diags
        .iter()
        .next()
        .unwrap_or_else(|| panic!("{}", e.text));
    (d.summary.clone(), d.detail.clone())
}

#[test]
fn a_module_block_of_a_program_that_runs_as_a_container_says_what_to_write() {
    let src = "module postgres \"db\" {\n  version = 17\n}\napp \"api\" {\n  run = \"x\"\n  env = { DATABASE_URL = module.db.url }\n}\n";
    for shape in [false, true] {
        let (summary, detail) = refused(src, shape);
        assert_eq!(
            summary,
            "doze has no postgres module: postgres runs as a container"
        );
        assert_eq!(
            detail,
            "write: container \"db\" { image = \"postgres:18\" … }, and container.db where other blocks say module.db; or delete this block and run `doze add postgres db`, which writes the whole block"
        );
    }
}

#[test]
fn every_one_of_them_names_its_image() {
    for (module, image) in CONTAINER_INSTEAD {
        let (summary, detail) = refused(&format!("module {module} \"x\" {{}}\n"), true);
        assert!(
            summary.starts_with(&format!("doze has no {module} module")),
            "{summary}"
        );
        assert!(detail.contains(&format!("image = \"{image}\"")), "{detail}");
    }
    // MongoDB is what `doze add` knows it as.
    let (_, detail) = refused("module ferret \"docs\" {}\n", true);
    assert!(detail.contains("`doze add mongo docs`"), "{detail}");
}

#[test]
fn an_older_form_of_the_block_is_not_told_to_become_a_module() {
    for src in ["postgres \"db\" {}\n", "use \"postgres\" \"db\" {}\n"] {
        let (summary, _) = refused(src, false);
        assert!(
            summary.starts_with("doze has no postgres module"),
            "{src}: {summary}"
        );
    }
}

#[test]
fn dozes_own_modules_and_a_word_that_is_no_module_are_said_as_before() {
    let (summary, _) = refused("module postgress \"db\" {}\n", false);
    assert!(summary.starts_with("no module called"), "{summary}");
    let (summary, detail) = refused("kafka \"events\" {}\n", false);
    assert_eq!(summary, "a module block starts with `module`");
    assert_eq!(detail, "write: module kafka \"events\" { … }");
}
