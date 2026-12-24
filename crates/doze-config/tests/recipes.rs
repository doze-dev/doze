//! Recipes (`src/recipes.rs`) and the `per_stack` block only they have (`src/per_stack.rs`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod support;
#[path = "support/world.rs"]
mod world;

use doze_config::model::{Container, PerStack};
use doze_config::per_stack::Part;
use doze_config::recipes::{self, Recipes};
use doze_config::shared_image::SharedImage;
use doze_config::{Error, Instance};
use world::said;

fn image(s: &str) -> SharedImage {
    SharedImage::read(s).unwrap()
}

/// doze's own container for `of`.
fn doze(of: &str) -> (Instance, Container, PerStack) {
    let inst = recipes::doze()
        .unwrap()
        .container("db", &image(of))
        .unwrap();
    let c = inst.container().unwrap().clone();
    let p = c.per_stack.clone().unwrap();
    (inst, c, p)
}

const PART: Part<'_> = Part {
    stack: "market",
    password: "0f3c",
    number: 3,
};

/// Each of doze's own is a whole container, for each side of what differs between versions. How its parts are made is
/// proved against the real image.
#[test]
fn each_of_dozes_recipes_is_a_container() {
    for (of, port, scheme) in [
        ("postgres:16", 5432, "postgres://"),
        ("postgres:17.6-alpine", 5432, "postgres://"),
        ("docker.io/library/postgres:18.3", 5432, "postgres://"),
        ("valkey/valkey:9", 6379, "redis://"),
    ] {
        let (inst, c, p) = doze(of);
        assert_eq!(
            (inst.name.as_str(), inst.port, inst.enabled),
            ("db", port, true)
        );
        assert_eq!(c.image, image(of).to_string());
        assert!(!c.volumes.is_empty(), "{of} keeps its data");
        let url = p.url_at("x.shared.doze:1", &PART);
        assert!(url.starts_with(scheme), "{url}");
        assert!(url.contains("x.shared.doze:1/"), "{url}");
    }
}

/// A host written out would send every project there, whether or not doze's container is.
#[test]
fn each_of_dozes_urls_goes_where_the_container_is() {
    for of in ["postgres:16", "valkey/valkey:7"] {
        let (_, _, p) = doze(of);
        assert!(doze_config::url::names_the_host(&p.url), "{of}: {}", p.url);
    }
}

/// A recipe for `db` with `inner` in its `per_stack`, which starts on line 4.
fn with(inner: &str) -> String {
    format!(
        "recipe \"db\" {{\n  image = asked.image\n  port  = 5432\n  per_stack {{\n{inner}  }}\n}}\n"
    )
}

fn read(text: &str) -> Result<Instance, Error> {
    let r = Recipes::read(&[("db.hcl", text)])?;
    Ok(r.container("db", &image("db:1")).unwrap())
}

/// One recipe says what differs between versions, by the image a project named.
#[test]
fn a_recipe_reads_the_image_it_is_used_for() {
    let text = with("    url = \"db://$HOST\"\n").replace(
        "  port ",
        "  env = { DATA = asked.version < 18 ? \"old\" : \"new\" }\n  port ",
    );
    let r = Recipes::read(&[("db.hcl", &text)]).unwrap();
    for (of, data) in [
        ("db:17.6-alpine", "old"),
        ("db:18", "new"),
        ("db:19beta1", "new"),
    ] {
        let inst = r.container("db", &image(of)).unwrap();
        let c = inst.container().unwrap();
        assert_eq!((c.image.as_str(), c.env["DATA"].as_str()), (of, data));
    }
}

#[test]
fn setup_and_remove_may_be_left_out() {
    let inst = read(&with("    url = \"db://$HOST:$PORT\"\n")).unwrap();
    let p = inst.container().unwrap().per_stack.clone().unwrap();
    assert_eq!((p.setup, p.remove), (None, None));
    assert_eq!(p.url, "db://$HOST:$PORT");
}

/// What is wrong inside one is found when it is used: what it says may differ between versions.
#[test]
fn what_a_recipe_refuses() {
    let url = "    url = \"db://$HOST\"\n";
    for (text, want) in [
        (with("    url = \"db://$HOST/$USER\"\n"), "url reads $USER"),
        (with("    url = \"$HOST:$PORT\"\n"), "url needs a scheme"),
        (
            with("    setup = \"x\"\n"),
            "The argument \"url\" is required",
        ),
        (
            with(&format!("{url}    remove = \" \"\n")),
            "per_stack: remove is empty",
        ),
        (
            with(&format!("{url}    image = \"x\"\n")),
            "Unsupported argument",
        ),
        (
            with(url).replace("  port  = 5432\n", ""),
            "url needs a `port`",
        ),
        (
            with(&format!("{url}  }}\n  per_stack {{\n{url}")),
            "per_stack is declared twice",
        ),
        (
            "recipe \"db\" {\n  image = asked.image\n}\n".into(),
            "a recipe needs a per_stack",
        ),
        (
            with(url).replace("asked.image", "env(\"HOME\")"),
            "image = \"\"",
        ),
    ] {
        let r = Recipes::read(&[("db.hcl", &text)]).unwrap();
        let e = r.container("db", &image("db:1")).unwrap_err();
        assert!(e.contains(want), "{text}\n{e}");
    }
}

#[test]
fn what_a_recipe_says_of_itself_is_read_at_once() {
    let head = |line: &str| {
        let text =
            with("    url = \"db://$HOST\"\n").replace("{\n  image", &format!("{{\n{line}  image"));
        Recipes::read(&[("db.hcl", &text)])
    };
    head("  from = 2\n  before = \"it is old\"\n").unwrap();
    for alone in ["  from = 2\n", "  before = \"it is old\"\n"] {
        let e = said(&head(alone).unwrap_err());
        assert_eq!(e, "1:1 | a recipe's from and before go together | ");
    }
    let e = Recipes::read(&[("db.hcl", "container \"db\" {}\n")]).unwrap_err();
    assert!(said(&e).contains("Unsupported block type"), "{e}");
}

#[test]
fn which_images_there_is_a_recipe_for() {
    let text = "recipe \"db\" {\n  from = 2\n  before = \"it is old\"\n}\nrecipe \"ghcr.io/org/kv\" {\n}\n";
    let r = Recipes::read(&[("a.hcl", text)]).unwrap();
    let there = "db (2 and later) and ghcr.io/org/kv";
    r.has(&image("db:2.1")).unwrap();
    r.has(&image("ghcr.io/org/kv:0")).unwrap();
    assert_eq!(
        r.has(&image("db:1.9")).unwrap_err(),
        format!("db:1.9 cannot be shared: before 2, it is old. doze shares {there}")
    );
    assert_eq!(
        r.has(&image("kv:1")).unwrap_err(),
        format!("doze has no recipe for sharing kv:1. It shares {there}")
    );
}
