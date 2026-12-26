//! Two blocks of one doze.hcl at one port: both are named, and the port that is offered in its place is no other block's.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod support;
#[path = "support/world.rs"]
mod world;

use doze_config::{NoModules, NoShares, clash};
use world::{World, said};

const NO_NAMES: &str = "stack = \"shop\"\ndefaults {\n  names = false\n}\n";
const NAMES: &str = "stack = \"shop\"\ndefaults {\n  names = true\n}\n";

fn container(name: &str, lines: &str) -> String {
    format!("container \"{name}\" {{\n  image = \"x:1\"\n{lines}\n}}\n")
}

fn app(name: &str, port: u16) -> String {
    format!("app \"{name}\" {{\n  run = \"x\"\n  port = {port}\n}}\n")
}

/// What `doze lint` and `doze up` say of `blocks` without names.
fn refused(blocks: &[String]) -> String {
    let src = format!("{NO_NAMES}{}", blocks.concat());
    let w = World::new();
    // `doze lint` reads the shape, then asks for the ports.
    let shape = w.shape(&src, &NoShares).unwrap();
    let shape = said(&clash::ports(&shape, &NoModules).unwrap_err());
    assert_eq!(said(&w.load(&src, &NoShares).unwrap_err()), shape, "{src}");
    shape
}

#[test]
fn both_are_named_and_the_line_to_write_is_said() {
    let main = "  port = 6379";
    for (blocks, want) in [
        (
            vec![app("web", 3000), app("admin", 3000)],
            "\"web\" and \"admin\" both use 127.0.0.1:3000 — give \"admin\" port = 3001, which no other block has",
        ),
        // Inside the container the port stays as it is.
        (
            vec![container("cache", main), container("jobs", main)],
            "\"cache\" and \"jobs\" both use 127.0.0.1:6379 — give \"jobs\" host_port = 6380, which no other block has",
        ),
        (
            vec![
                app("web", 9000),
                container(
                    "queue",
                    "  port = 5672\n  port \"page\" {\n    port = 9000\n  }",
                ),
            ],
            "write host_port = 9001 in port \"page\" of \"queue\", which no other block has",
        ),
        // Past what another block has, turned off or not, and past what a system keeps from its users.
        (
            vec![app("web", 3000), app("admin", 3000), app("docs", 3001)],
            "give \"admin\" port = 3002,",
        ),
        (
            vec![container("a", "  port = 80"), container("b", "  port = 80")],
            "give \"b\" host_port = 8080,",
        ),
    ] {
        let e = refused(&blocks);
        assert!(e.contains(want), "{want}\n{e}");
        assert!(e.contains("or take `names = false` out"), "{e}");
    }
}

#[test]
fn three_at_one_port_are_offered_two() {
    let e = refused(&[app("a", 3000), app("b", 3000), app("c", 3000)]);
    for want in ["give \"b\" port = 3001", "give \"c\" port = 3002"] {
        assert!(e.contains(want), "{want}\n{e}");
    }
}

/// With names each has an address of its own: only a `host_port` asks for 127.0.0.1, and the stack runs all the same.
#[test]
fn with_names_a_host_port_that_another_block_has_is_a_warning() {
    let fixed = "  port = 80\n  host_port = 3000";
    for (blocks, want) in [
        (vec![app("web", 3000), app("admin", 3000)], None),
        (
            vec![
                container("a", "  port = 5432"),
                container("b", "  port = 5432"),
            ],
            None,
        ),
        (
            vec![container("page", fixed), app("web", 3000)],
            Some(
                "web and page both ask for 127.0.0.1:3000, which only one of them can have: give page another host_port, such as 3001, which no block has",
            ),
        ),
    ] {
        let cfg = World::new()
            .load(&format!("{NAMES}{}", blocks.concat()), &NoShares)
            .unwrap();
        let both = |all: &[String]| -> Vec<String> {
            all.iter()
                .filter(|w| w.contains("both ask for"))
                .cloned()
                .collect()
        };
        let want: Vec<String> = want.map(str::to_owned).into_iter().collect();
        assert_eq!(both(&cfg.warnings), want);
        assert_eq!(both(&cfg.start_warnings), want);
    }
}
