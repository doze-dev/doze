//! `url` on a `container` and a `service` (`src/url.rs`): what it decodes to, what its references read with names on
//! and off, what it refuses and where, and that a block without it reads as it did.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod support;

use doze_config::{Config, Error, Options, load, load_shape};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use support::{Fixtures, OracleHost};

/// One doze.hcl loaded from a throwaway project and home.
fn load_src(name: &str, src: &str, shape: bool) -> Result<Config, Error> {
    // A number of its own: tests run side by side, and two may use one name.
    static LOADS: AtomicUsize = AtomicUsize::new(0);
    let n = LOADS.fetch_add(1, Ordering::Relaxed);
    let root: PathBuf =
        std::env::temp_dir().join(format!("doze-config-url-{}-{n}-{name}", std::process::id()));
    std::fs::create_dir_all(root.join("stack")).unwrap();
    std::fs::create_dir_all(root.join("home")).unwrap();
    std::fs::write(root.join("stack").join("doze.hcl"), src).unwrap();
    let host = OracleHost {
        home: root.join("home"),
        cwd: root.join("stack"),
        zone: None,
    };
    let opts = Options {
        host: &host,
        modules: &Fixtures,
        vars: BTreeMap::new(),
        version: "dev".into(),
    };
    let out = if shape {
        load_shape("doze.hcl", &opts)
    } else {
        load("doze.hcl", &opts)
    };
    let _ = std::fs::remove_dir_all(&root);
    out
}

/// The first diagnostic: `line:column | summary | detail`.
fn said(e: &Error) -> String {
    e.diags.iter().next().map_or_else(
        || e.text.clone(),
        |d| {
            let at = d.subject.unwrap_or_default().start;
            format!("{}:{} | {} | {}", at.line, at.column, d.summary, d.detail)
        },
    )
}

const NAMES: &str = "stack = \"shop\"\ndefaults {\n  names = true\n}\n";

const BLOCKS: &str = r#"container "db" {
  image = "postgres:17"
  port  = 5432
  env   = { POSTGRES_PASSWORD = "shop" }
  url   = "postgres://shop:shop@$HOST:$PORT/shop"
}
service "cache" {
  run  = "valkey-server --port $PORT"
  port = 6379
  url  = "redis://$HOST:$PORT/0"
}
app "api" {
  run = "api"
  env = { DATABASE_URL = container.db.url, CACHE_URL = service.cache.url }
}
"#;

#[test]
fn the_template_is_kept_and_its_references_read_the_address_filled_in() {
    for shape in [false, true] {
        let cfg = load_src("off", BLOCKS, shape).unwrap();
        assert_eq!(
            cfg.instance("db").unwrap().url,
            "postgres://shop:shop@$HOST:$PORT/shop",
            "the instance keeps the template: whoever knows its address fills it in"
        );
        assert_eq!(cfg.instance("cache").unwrap().url, "redis://$HOST:$PORT/0");
        assert_eq!(cfg.instance("api").unwrap().url, "", "an app has none");
        let env = &cfg.instance("api").unwrap().command().unwrap().env;
        assert_eq!(
            env["DATABASE_URL"],
            "postgres://shop:shop@127.0.0.1:5432/shop"
        );
        assert_eq!(env["CACHE_URL"], "redis://127.0.0.1:6379/0");
    }
}

#[test]
fn with_names_the_host_is_the_doze_name() {
    let cfg = load_src("on", &format!("{NAMES}{BLOCKS}"), false).unwrap();
    let env = &cfg.instance("api").unwrap().command().unwrap().env;
    assert_eq!(
        env["DATABASE_URL"],
        "postgres://shop:shop@db.shop.doze:5432/shop"
    );
    assert_eq!(env["CACHE_URL"], "redis://cache.shop.doze:6379/0");
}

#[test]
fn host_port_is_the_port_a_client_dials() {
    let src = "container \"db\" {\n  image = \"postgres:17\"\n  port = 5432\n  host_port = 15432\n  url = \"postgres://$HOST:$PORT\"\n}\noutput \"u\" {\n  value = container.db.url\n}\n";
    let cfg = load_src("host-port", src, false).unwrap();
    assert_eq!(cfg.outputs["u"].value, "postgres://127.0.0.1:15432");
}

#[test]
fn another_container_reads_it_as_the_engines_vm_reaches_it() {
    let src = "container \"db\" {\n  image = \"postgres:17\"\n  port = 5432\n  url = \"postgres://$HOST:$PORT/shop\"\n}\ncontainer \"job\" {\n  image = \"m\"\n  env = { DB = container.db.url }\n}\n";
    let cfg = load_src("vm", src, false).unwrap();
    assert_eq!(
        cfg.instance("job").unwrap().container().unwrap().env["DB"],
        "postgres://host.docker.internal:5432/shop"
    );
}

#[test]
fn a_block_without_url_reads_as_it_did() {
    let src = "container \"web\" {\n  image = \"nginx:1\"\n  port = 8081\n}\ncontainer \"dns\" {\n  image = \"m\"\n  port = 5353\n  protocol = \"udp\"\n}\nservice \"mail\" {\n  run = \"mailpit\"\n  port = 8025\n}\noutput \"web\" {\n  value = container.web.url\n}\noutput \"dns\" {\n  value = container.dns.url\n}\noutput \"mail\" {\n  value = service.mail.address\n}\n";
    let cfg = load_src("none", src, false).unwrap();
    assert_eq!(cfg.outputs["web"].value, "http://127.0.0.1:8081");
    assert_eq!(cfg.outputs["dns"].value, "");
    assert_eq!(cfg.outputs["mail"].value, "127.0.0.1:8025");
    for name in ["web", "dns", "mail"] {
        assert_eq!(cfg.instance(name).unwrap().url, "", "{name}");
    }
}

#[test]
fn a_url_does_not_change_what_the_block_runs_with() {
    let with = |url: &str| {
        let src =
            format!("container \"db\" {{\n  image = \"postgres:17\"\n  port = 5432\n{url}}}\n");
        load_src("print", &src, false)
            .unwrap()
            .instance("db")
            .unwrap()
            .fingerprint()
    };
    let none = with("");
    assert_eq!(none, with("  url = \"postgres://$HOST:$PORT/a\"\n"));
    assert_ne!(none, with("  workdir = \"/x\"\n"));
}

fn container(url: &str) -> String {
    format!("container \"db\" {{\n  image = \"postgres:17\"\n  port  = 5432\n  url   = {url}\n}}\n")
}

/// A doze.hcl, where its refusal points (the `url` argument's line and column) and what it says.
type Refusal = (String, &'static str, &'static [&'static str]);

fn refused(cases: impl IntoIterator<Item = Refusal>) {
    for (src, at, wants) in cases {
        for shape in [false, true] {
            let e = load_src("bad", &src, shape).unwrap_err();
            let got = said(&e);
            assert!(got.starts_with(&format!("{at} | ")), "{src}: {got}");
            for want in wants {
                assert!(got.contains(want), "{src}: want {want:?} in {got}");
            }
            assert!(
                !got.contains("Secret"),
                "a value from a variable is not quoted: {got}"
            );
        }
    }
}

#[test]
fn a_template_that_cannot_be_filled_is_refused_at_the_argument() {
    let cases: [Refusal; 5] = [
        (
            container("\"\""),
            "4:3",
            &[
                "container \"db\": url must not be empty",
                "postgres://user:password@$HOST:$PORT/name",
            ],
        ),
        (
            container("\"$HOST:$PORT\""),
            "4:3",
            &["container \"db\": url needs a scheme", "redis://"],
        ),
        (
            container("\"postgres://$USER@$HOST:$PORT/$DATA\""),
            "4:3",
            &[
                "container \"db\": url reads $USER, $DATA, which url does not have",
                "the variables of url are $HOST and $PORT",
            ],
        ),
        (
            "container \"db\" {\n  image = \"postgres:17\"\n  url = \"postgres://$HOST:$PORT\"\n}\n"
                .to_owned(),
            "3:3",
            &[
                "container \"db\": url needs a `port`",
                "give container \"db\" a port",
            ],
        ),
        (
            "service \"cache\" {\n  run = \"valkey-server\"\n  port = 6379\n  url = \"cache:$PORT\"\n}\n"
                .to_owned(),
            "4:3",
            &["service \"cache\": url needs a scheme"],
        ),
    ];
    refused(cases);
}

#[test]
fn a_url_with_no_address_or_another_blocks_is_refused_at_the_argument() {
    let cases: [Refusal; 3] = [
        (
            "service \"cache\" {\n  run = \"valkey-server\"\n  url = \"redis://$HOST:$PORT\"\n}\n"
                .to_owned(),
            "3:3",
            &["service \"cache\": url needs a `port`"],
        ),
        (
            "app \"api\" {\n  run = \"api\"\n  port = 8080\n}\ncontainer \"db\" {\n  image = \"m\"\n  port = 5432\n  url = \"postgres://${app.api.host}:$PORT\"\n}\n"
                .to_owned(),
            "8:3",
            &[
                "container \"db\": url cannot read another block",
                "$HOST and $PORT",
            ],
        ),
        (
            "variable \"pw\" {\n  default = \"a$Secret\"\n}\ncontainer \"db\" {\n  image = \"m\"\n  port = 5432\n  url = \"postgres://u:${var.pw}@$HOST:$PORT\"\n}\n"
                .to_owned(),
            "7:3",
            &[
                "container \"db\": url reads a name after a dollar, which url does not have",
                "write $$ for a dollar",
            ],
        ),
    ];
    refused(cases);
}

#[test]
fn a_variable_may_make_the_template() {
    let src = "variable \"pw\" {\n  default = \"s3cret\"\n}\ncontainer \"db\" {\n  image = \"m\"\n  port = 5432\n  url = \"postgres://u:${var.pw}@$HOST:$PORT/x\"\n}\noutput \"u\" {\n  value = container.db.url\n}\n";
    let cfg = load_src("var", src, false).unwrap();
    assert_eq!(
        cfg.outputs["u"].value,
        "postgres://u:s3cret@127.0.0.1:5432/x"
    );
}

#[test]
fn a_service_that_writes_no_url_has_none_to_read() {
    let src = "service \"mail\" {\n  run = \"mailpit\"\n  port = 8025\n}\napp \"api\" {\n  run = \"api\"\n  env = { MAIL = service.mail.url }\n}\n";
    let e = load_src("unwritten", src, false).unwrap_err();
    let got = said(&e);
    assert!(
        got.contains("service \"mail\" writes no url, so it has none"),
        "{got}"
    );
    assert!(got.starts_with("7:"), "{got}");
    assert!(got.contains("service.mail.address"), "{got}");
}

#[test]
fn url_is_not_an_argument_of_an_app_or_a_task() {
    for src in [
        "app \"api\" {\n  run = \"api\"\n  port = 8080\n  url = \"http://$HOST:$PORT\"\n}\n",
        "task \"seed\" {\n  run = \"seed\"\n  url = \"x://$HOST\"\n}\n",
    ] {
        let e = load_src("elsewhere", src, false).unwrap_err();
        assert!(said(&e).contains("url"), "{src}: {}", said(&e));
    }
}
