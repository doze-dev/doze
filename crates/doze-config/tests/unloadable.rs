//! What is said of a doze.hcl that does not load, for the mistakes Go's oracle does not hold us to: a block that is another
//! tool's word, a download doze cannot unpack, and where a mistake found after the whole file was read is drawn.

#![allow(clippy::unwrap_used, clippy::panic)]

mod support;

use doze_config::{Error, Options, parse, validate};
use std::collections::BTreeMap;
use std::path::PathBuf;
use support::{Fixtures, OracleHost};

fn read(src: &str, shape: bool) -> Result<doze_config::Config, Error> {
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
    parse(src, "doze.hcl", &opts, shape)
}

/// The summary and the detail of the refusal of `src`.
fn refused(src: &str) -> (String, String) {
    let e = read(src, true).unwrap_err();
    let d = e.diags.iter().next();
    let d = d.unwrap_or_else(|| panic!("{}", e.text));
    (d.summary.clone(), d.detail.clone())
}

#[test]
fn a_block_of_another_tool_is_told_how_a_stack_does_it() {
    for (src, summary, detail) in [
        (
            "include \"db\" {}\n",
            "doze has no `include` block",
            "every *.doze.hcl file",
        ),
        ("import {}\n", "doze has no `import` block", "*.doze.hcl"),
        (
            "profile \"dev\" {}\n",
            "doze has no `profile` block",
            "`enabled`",
        ),
        (
            "network \"back\" {}\n",
            "doze has no `network` block",
            "container.db.address",
        ),
        (
            "volume \"data\" {}\n",
            "doze has no `volume` block",
            "inside the container",
        ),
        (
            "resource \"aws_s3_bucket\" \"b\" {}\n",
            "doze has no `resource` block",
            "inside its module's block",
        ),
    ] {
        let (s, d) = refused(src);
        assert_eq!(s, summary, "{src}");
        assert!(d.contains(detail), "{src}: {d}");
        assert!(!d.contains("write: module"), "{src}: {d}");
    }
}

/// Every form of the attribute, and before anything is fetched.
#[test]
fn a_download_that_doze_does_not_unpack_is_refused_at_its_block() {
    for (url, ending) in [
        ("https://x.dev/tool_darwin.zip", ".zip"),
        ("https://x.dev/tool.ZIP?token=1", ".zip"),
        ("https://x.dev/tool.tar.xz#sha", ".tar.xz"),
        ("https://x.dev/tool.dmg", ".dmg"),
    ] {
        let forms = [
            format!("\"{url}\""),
            format!("{{ mac = \"{url}\" }}"),
        ];
        for form in forms {
            let src = format!("service \"s\" {{\n  run = \"./tool\"\n  download = {form}\n}}\n");
            let (s, _) = refused(&src);
            assert!(
                s.contains(&format!("does not unpack a {ending},")),
                "{src}: {s}"
            );
        }
    }
    for url in [
        "https://x.dev/tool.tar.gz",
        "https://x.dev/tool.tgz?x=a.zip",
        "https://x.dev/zip/tool",
    ] {
        let src = format!("service \"s\" {{\n  run = \"./tool\"\n  download = \"{url}\"\n}}\n");
        read(&src, true).unwrap_or_else(|e| panic!("{url}: {}", e.text));
    }
}

/// `file:line:column` of what `e` is about.
fn at(e: &Error) -> String {
    e.at.as_ref().map(ToString::to_string).unwrap_or_default()
}

#[test]
fn a_mistake_across_blocks_is_drawn_at_the_block_it_is_about() {
    let cfg = read("stack = \"shared\"\n", false).unwrap();
    assert_eq!(at(&validate::stack_name(&cfg).unwrap_err()), "doze.hcl:1:1");
    // By its folder's name, there is no line to draw.
    let cfg = read("app \"web\" { run = \"x\" }\n", false).unwrap();
    assert_eq!(cfg.place("web").unwrap().to_string(), "doze.hcl:1:1");
    assert_eq!(cfg.places.stack, None);

    let twice = "defaults {\n  names = false\n}\ncontainer \"a\" {\n  image = \"x:1\"\n  port = 5432\n}\ncontainer \"b\" {\n  image = \"x:1\"\n  port = 5432\n}\n";
    let e = validate::ports(&read(twice, false).unwrap(), &Fixtures).unwrap_err();
    assert_eq!(at(&e), "doze.hcl:8:1", "{}", e.text);

    let dots = "defaults {\n  names = true\n}\napp \"a-b\" {\n  run = \"x\"\n  port = 1\n}\napp \"a_b\" {\n  run = \"x\"\n  port = 2\n}\n";
    let e = validate::domains(&read(dots, false).unwrap()).unwrap_err();
    assert_eq!(at(&e), "doze.hcl:8:1", "{}", e.text);
}
