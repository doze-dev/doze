//! `per_stack` on a container (`src/per_stack.rs`), and the one name the shared stack may have.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/shared_home.rs"]
mod shared_home;
mod support;

use doze_config::per_stack::Part;
use shared_home::{World, said};

/// The two containers doze has recipes for, as the shared stack's file has them.
const RECIPES: &str = include_str!("../testdata/shared/doze.hcl");

/// A container of the shared stack with `inner` in its `per_stack`, which starts on line 5.
fn shared(inner: &str) -> String {
    format!(
        "stack = \"shared\"\ncontainer \"db\" {{\n  image = \"db\"\n  port  = 5432\n  per_stack {{\n{inner}  }}\n}}\n"
    )
}

#[test]
fn the_recipes_load_as_written() {
    let cfg = World::new().load_shared(RECIPES).unwrap();
    assert!(cfg.shared);
    assert_eq!(cfg.stack(), "shared");
    let pg = cfg.instance("postgres").unwrap().container().unwrap();
    assert_eq!(pg.ready.as_ref().unwrap().kind.to_string(), "exec");
    let p = pg.per_stack.as_ref().unwrap();
    for command in [p.setup.as_ref().unwrap(), p.remove.as_ref().unwrap()] {
        // The shell ends its own heredoc only at a line that is `SQL` alone.
        assert!(command.lines().any(|l| l == "SQL"), "{command}");
        assert!(command.contains("stack=\"$STACK\" <<'SQL'"), "{command}");
    }
    assert!(
        p.setup
            .as_ref()
            .unwrap()
            .contains("\n\\getenv password PASSWORD\n")
    );
    let part = Part {
        stack: "market",
        password: "0f3c",
        number: 3,
    };
    assert_eq!(
        p.url_at("postgres.shared.doze:5432", &part),
        "postgres://market:0f3c@postgres.shared.doze:5432/market?sslmode=disable"
    );
    let valkey = cfg.instance("valkey").unwrap().container().unwrap();
    let v = valkey.per_stack.as_ref().unwrap();
    assert_eq!(v.setup.as_deref(), Some("valkey-cli -e -n $NUMBER ping"));
    assert_eq!(
        v.url_at("valkey.shared.doze:6379", &part),
        "redis://valkey.shared.doze:6379/3"
    );
}

#[test]
fn setup_and_remove_may_be_left_out() {
    let cfg = World::new()
        .load_shared(&shared("    url = \"db://$HOST:$PORT\"\n"))
        .unwrap();
    let p = cfg
        .instance("db")
        .unwrap()
        .container()
        .unwrap()
        .per_stack
        .clone()
        .unwrap();
    assert_eq!((p.setup, p.remove), (None, None));
    assert_eq!(p.url, "db://$HOST:$PORT");
}

#[test]
fn what_it_refuses_and_where() {
    let w = World::new();
    for (src, want) in [
        (
            shared("    url = \"db://$HOST/$USER\"\n"),
            "6:5 | container \"db\": per_stack: ",
        ),
        (shared("    url = \"$HOST:$PORT\"\n"), "6:5 | container \"db\": per_stack: "),
        (shared("    setup = \"x\"\n"), "5:13 | Missing required argument | The argument \"url\" is required, but no definition was found."),
        (
            shared("    url = \"db://$HOST\"\n    remove = \" \"\n"),
            "5:3 | container \"db\": per_stack: remove is empty | write the command remove runs in the container, or leave remove out",
        ),
        (shared("    url = \"db://$HOST\"\n    image = \"x\"\n"), "7:5 | Unsupported argument | "),
        (
            shared("    url = \"db://$HOST\"\n").replace("  port  = 5432\n", ""),
            "5:5 | container \"db\": per_stack: url needs a `port`: there is no address to reach it at | give container \"db\" a port = …",
        ),
        (
            "stack = \"shared\"\ncontainer \"db\" {\n  image = \"db\"\n  port = 1\n  per_stack {\n    url = \"a://$HOST\"\n  }\n  per_stack {\n    url = \"a://$HOST\"\n  }\n}\n".into(),
            "8:3 | container \"db\": per_stack is declared twice | ",
        ),
    ] {
        let got = said(&w.load_shared(&src).unwrap_err());
        assert!(got.starts_with(want), "{src}\n got {got}\nwant {want}");
    }
    let unknown = said(
        &w.load_shared(&shared("    url = \"db://$HOST/$USER\"\n"))
            .unwrap_err(),
    );
    assert!(unknown.contains("$USER"), "{unknown}");
    assert!(
        unknown.contains("$HOST, $PORT, $STACK, $PASSWORD and $NUMBER"),
        "{unknown}"
    );
}

/// As a block's own `url` is: every stack would be sent to the host that is written.
#[test]
fn a_host_written_out_in_its_url_is_a_warning() {
    let warned = |url: &str| {
        let hcl = shared(&format!("    url = \"{url}\"\n"));
        World::new().load_shared(&hcl).unwrap().warnings
    };
    let said = warned(
        "db://${STACK}_app@localhost:5432/x"
            .replace("${", "$${")
            .as_str(),
    );
    assert!(
        said.iter()
            .any(|w| w.contains("per_stack: url writes its host out")),
        "{said:?}"
    );
    for url in ["db://$HOST:$PORT", "db://$${HOST}:$${PORT}/$${STACK}_app"] {
        assert_eq!(warned(url), Vec::<String>::new(), "{url}");
    }
}

#[test]
fn a_container_outside_the_shared_stack_has_none() {
    let w = World::new();
    // What is in the block does not matter: it is the block that is out of place.
    for inner in ["    url = \"db://$HOST\"\n", ""] {
        let src = shared(inner).replace("stack = \"shared\"", "stack = \"market\"");
        assert_eq!(
            said(&w.load(&src, &doze_config::NoShares).unwrap_err()),
            format!(
                "5:3 | container \"db\": per_stack is for a container in the shared stack ({}); this one belongs to market alone | remove the block, or move the container there",
                w.shared_file()
            )
        );
    }
}

#[test]
fn the_shared_stack_has_one_name() {
    let w = World::new();
    let e = w.load_shared("defaults {}\nstack = \"foo\"\n").unwrap_err();
    assert_eq!(
        said(&e),
        format!(
            "2:1 | the stack in {} is the shared stack, and must be called \"shared\", not \"foo\" | every project reaches its containers as <name>.shared.doze: write stack = \"shared\"",
            w.shared().display()
        )
    );
    // The folder's own name will do.
    assert_eq!(w.load_shared("").unwrap().stack(), "shared");
}

/// Reached by a link of another name, with no `stack` to say it: refused with no line to point at.
#[cfg(unix)]
#[test]
fn the_shared_folder_by_another_name_is_refused_too() {
    let w = World::new();
    std::fs::remove_dir(w.project()).unwrap();
    std::os::unix::fs::symlink(w.shared(), w.project()).unwrap();
    let e = w.load("", &doze_config::NoShares).unwrap_err().to_string();
    assert!(
        e.contains("must be called \"shared\", not \"market\""),
        "{e}"
    );
    assert!(e.contains("write stack = \"shared\""), "{e}");
    w.load("stack = \"shared\"\n", &doze_config::NoShares)
        .unwrap();
}
