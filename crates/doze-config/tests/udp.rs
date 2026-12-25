//! What doze.hcl says about UDP and about addresses handed back (docs/port/names/reachability.md): `protocol` beside
//! `port`, and the warning for a container that reads an instance which hands its address back.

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
use support::{Fixtures, OracleHost};

/// A throwaway project and home, removed when dropped.
struct Project {
    root: PathBuf,
}

impl Project {
    fn new(name: &str, files: &[(&str, &str)]) -> Project {
        let root =
            std::env::temp_dir().join(format!("doze-config-udp-{}-{name}", std::process::id()));
        std::fs::create_dir_all(root.join("stack")).unwrap();
        std::fs::create_dir_all(root.join("home")).unwrap();
        for (n, text) in files {
            std::fs::write(root.join("stack").join(n), text).unwrap();
        }
        Project { root }
    }

    fn load(&self, shape: bool) -> Result<Config, Error> {
        let host = OracleHost {
            home: self.root.join("home"),
            cwd: self.root.join("stack"),
            zone: None,
        };
        let opts = Options {
            host: &host,
            modules: &Fixtures,
            vars: BTreeMap::new(),
            version: "dev".into(),
            shares: &doze_config::NoShares,
        };
        if shape {
            load_shape("doze.hcl", &opts)
        } else {
            load("doze.hcl", &opts)
        }
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn load_src(name: &str, src: &str) -> Result<Config, Error> {
    Project::new(name, &[("doze.hcl", src)]).load(false)
}

/// The first diagnostic's summary and detail, or the text.
fn said(e: &Error) -> String {
    e.diags.iter().next().map_or_else(
        || e.text.clone(),
        |d| format!("{} | {}", d.summary, d.detail),
    )
}

/// docs/port/names/reachability.md, row 2.6: a broker hands clients its address back. With names off that is
/// 127.0.0.1, which a container cannot use even where the engine carries its first connection; with names on it is
/// the name, which it can. Said for whatever module declares it, not for one module by name.
#[test]
fn a_container_reading_an_instance_that_hands_its_address_back_is_told_to_turn_names_on() {
    use doze_config::container_vm::{EngineHost, warnings_on};
    let src = |names: bool| {
        format!(
            "stack = \"shop\"\ndefaults {{\n  names = {names}\n}}\nmodule kafka \"events\" {{\n  version = \"3\"\n}}\nmodule recorddb \"db\" {{\n  version = 16\n}}\ncontainer \"worker\" {{\n  image = \"w:1\"\n  env = {{ K = module.events.address, D = module.db.url }}\n}}\ncontainer \"other\" {{\n  image = \"w:1\"\n  env = {{ D = module.db.url }}\n}}\n"
        )
    };
    let off = load_src("hands-back-off", &src(false)).unwrap();
    assert!(off.instance("events").unwrap().hands_back);
    assert!(!off.instance("db").unwrap().hands_back);
    let said = warnings_on(&off, EngineHost::Mac);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].starts_with("container \"worker\" reads module kafka \"events\"'s address")
            && said[0].contains("take `names = false` out"),
        "{said:?}"
    );
    let on = load_src("hands-back-on", &src(true)).unwrap();
    assert!(warnings_on(&on, EngineHost::Mac).is_empty());
}

/// `protocol` beside `port` (reachability.md, "Declaring a UDP port"): kept on the instance, and a UDP port has no
/// `url`, as any port that is not http; a module refuses it (its listeners say their own).
#[test]
fn protocol_says_what_a_port_carries_and_a_udp_port_has_no_url() {
    use doze_config::model::Transport;
    let src = "stack = \"shop\"\napp \"api\" {\n  run = \"api\"\n  port = 8080\n}\napp \"dns\" {\n  run = \"dns\"\n  port = 5353\n  protocol = \"both\"\n}\nservice \"statsd\" {\n  run = \"sink\"\n  port = 8125\n  protocol = \"udp\"\n}\ncontainer \"syslog\" {\n  image = \"s:1\"\n  port = 514\n  protocol = \"udp\"\n}\noutput \"api\" {\n  value = app.api.url\n}\noutput \"dns\" {\n  value = app.dns.url\n}\noutput \"syslog\" {\n  value = container.syslog.url\n}\noutput \"syslog_at\" {\n  value = container.syslog.address\n}\n";
    let cfg = load_src("protocol", src).unwrap();
    let p = |n: &str| cfg.instance(n).unwrap().protocol;
    assert_eq!(
        [p("api"), p("dns"), p("statsd"), p("syslog")],
        [
            Transport::Tcp,
            Transport::Both,
            Transport::Udp,
            Transport::Udp
        ]
    );
    assert_eq!(cfg.outputs["api"].value, "http://127.0.0.1:8080");
    assert_eq!(cfg.outputs["dns"].value, "");
    assert_eq!(cfg.outputs["syslog"].value, "");
    assert_eq!(cfg.outputs["syslog_at"].value, "127.0.0.1:514");
    for (src, want) in [
        (
            "app \"a\" {\n  run = \"a\"\n  port = 1\n  protocol = \"quic\"\n}\n",
            "want \"tcp\", \"udp\" or \"both\"",
        ),
        (
            "service \"s\" {\n  run = \"s\"\n  port = 1\n  protocol = \"sctp\"\n}\n",
            "protocol = \"sctp\"",
        ),
        (
            "container \"c\" {\n  image = \"c:1\"\n  port = 1\n  protocol = \"x\"\n}\n",
            "protocol = \"x\"",
        ),
        (
            "module recorddb \"db\" {\n  version = 16\n  protocol = \"udp\"\n}\n",
            "a module says",
        ),
    ] {
        let e = load_src("protocol-bad", src).unwrap_err();
        assert!(said(&e).contains(want), "{src}: {}", said(&e));
    }
}
