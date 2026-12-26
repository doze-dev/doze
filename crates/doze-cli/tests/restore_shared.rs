//! `doze restore` into a shared container that another project uses too, whose doze.hcl has the image of the data and not
//! the one that runs: `--change-shared` changes it for both before the data goes in, and only while nobody runs. Real
//! daemons and a scripted containers engine; `restore_steps_by_hand.rs` does the same with a real database.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;
#[allow(dead_code)]
#[path = "support/setup.rs"]
mod setup;
#[allow(dead_code)]
#[path = "support/two.rs"]
mod two;

use doze_backup::manifest::{Block, FORMAT, Manifest, Part};
use doze_backup::written::Written;
use std::path::PathBuf;
use two::{ENGINE, Said, Two};

/// A backup of `db` that `image` wrote.
fn backup(two: &Two, image: &str) -> PathBuf {
    let at = two.0.root.join("old.tar");
    let mut w = Written::begin(&at).unwrap();
    let mut part = Part {
        name: "data".into(),
        kind: "volume".into(),
        path: "/data".into(),
        ..Part::default()
    };
    w.part("db/data.tar.gz", &mut part, |to| to.write_all(&[0; 1024]))
        .unwrap();
    let block = Block {
        name: "db".into(),
        kind: "container".into(),
        image: image.into(),
        parts: vec![part],
        ..Block::default()
    };
    w.finish(&Manifest {
        format: FORMAT,
        blocks: vec![block],
        ..Manifest::default()
    })
    .unwrap();
    at
}

#[test]
fn a_shared_container_is_changed_for_all_before_the_data_goes_in() {
    if !setup::sockets() {
        return;
    }
    let image = r#""docker.io/library/postgres:18""#;
    let both = format!("{image}, \"docker.io/library/postgres:19\"");
    let two = Two::on(&ENGINE.replace(image, &both));
    let more = "  shared_name = \"pg\"\n  volume \"data\" { path = \"/data\" }\n";
    two.write_with("market", "one-secret", more);
    two.write_with("shop", "one-secret", more);
    two.ok("market", &["up", "web"]);
    two.ok("shop", &["up", "web"]);
    let hcl = std::fs::read_to_string(two.config("shop")).unwrap();
    std::fs::write(
        two.config("shop"),
        hcl.replace("postgres:18", "postgres:19"),
    )
    .unwrap();
    let from = backup(&two, "postgres:19").display().to_string();
    let restore = ["restore", "-y", "--shared", "--from", from.as_str(), "db"];
    let with = [&restore[..], &["--change-shared"]].concat();
    let refused = |args: &[&str], words: &[&str]| {
        let Said(code, said) = two.doze("shop", args);
        assert_ne!(code, Some(0), "{args:?}: {said}");
        let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
        for w in words {
            assert!(said.contains(w), "{args:?}: {w:?} in {said}");
        }
        said
    };
    // What to do, and nothing in it that deletes.
    let steps = [
        "image = \"postgres:19\" for pg in doze.hcl, here and in market",
        "doze down here and in market",
        "--change-shared",
    ];
    let said = refused(&restore, &steps);
    assert!(!said.contains("reset"), "{said}");
    // Whoever runs could wake the new program on the old data.
    two.ok("shop", &["down"]);
    refused(&with, &["running: market", "doze down in market, then"]);
    two.ok("market", &["down"]);
    let plan = two.ok("shop", &[&with[..], &["--dry-run"]].concat());
    assert!(
        plan.contains("pg becomes postgres:19 for market too"),
        "{plan}"
    );
    // Nothing is changed so far: it is market's still.
    two.ok("market", &["lint", "--to-start"]);
    // This engine copies nothing, so the data does not follow, and that is said with what is so now.
    refused(
        &with,
        &[
            "pg is now postgres:19 for market too",
            "run the same command again",
        ],
    );
    let Said(code, said) = two.doze("market", &["lint", "--to-start"]);
    assert!(code != Some(0) && said.contains("image"), "{said}");
}
