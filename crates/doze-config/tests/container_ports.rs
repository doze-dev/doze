//! `port "<name>"` blocks in a `container`: a port beside its main one, what other blocks read of it, and what clashes.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod support;
#[path = "support/world.rs"]
mod world;

use doze_config::{Answer, Config, Joined, Named, NoShares, SharedContainer, Shares, Who};
use std::collections::BTreeMap;
use world::{World, said};

const NAMES: &str = "stack = \"shop\"\ndefaults {\n  names = true\n}\n";
const NO_NAMES: &str = "stack = \"shop\"\ndefaults {\n  names = false\n}\n";

const QUEUE: &str = r#"
container "queue" {
  image = "rabbitmq:4-management"
  port  = 5672
  url   = "amqp://$HOST:$PORT"
  port "web" {
    port = 15672
  }
  port "tls" {
    port      = 5671
    host_port = 6671
    url       = "amqps://$HOST:$PORT"
  }
}
"#;

const API: &str = r#"
app "api" {
  run = "api"
  env = {
    WEB     = container.queue.ports.web.url
    AT      = container.queue.ports.web.address
    HOST    = container.queue.ports.web.host
    NUMBER  = container.queue.ports.web.port
    TLS     = container.queue.ports["tls"].url
    MAIN    = container.queue.url
  }
}
"#;

fn env(cfg: &Config, name: &str) -> BTreeMap<String, String> {
    let i = cfg.instance(name).unwrap();
    i.command().unwrap().env.clone()
}

/// `container "queue"` with `blocks` in it.
fn queue(blocks: &str) -> String {
    format!("container \"queue\" {{\n  image = \"x:1\"\n  port  = 5672\n{blocks}\n}}\n")
}

/// What both passes say of it.
fn refused(src: &str) -> String {
    let w = World::new();
    let shape = said(&w.shape(src, &NoShares).unwrap_err());
    assert_eq!(said(&w.load(src, &NoShares).unwrap_err()), shape, "{src}");
    shape
}

#[test]
fn other_blocks_read_a_port_by_its_name() {
    let w = World::new();
    let cfg = w.load(&format!("{NAMES}{QUEUE}{API}"), &NoShares).unwrap();
    let e = env(&cfg, "api");
    assert_eq!(e["WEB"], "http://queue.shop.doze:15672");
    assert_eq!(e["AT"], "queue.shop.doze:15672");
    assert_eq!(e["HOST"], "queue.shop.doze");
    assert_eq!(e["NUMBER"], "15672");
    assert_eq!(e["TLS"], "amqps://queue.shop.doze:6671");
    assert_eq!(e["MAIN"], "amqp://queue.shop.doze:5672");
    let cfg = w
        .load(&format!("{NO_NAMES}{QUEUE}{API}"), &NoShares)
        .unwrap();
    let e = env(&cfg, "api");
    assert_eq!(e["WEB"], "http://127.0.0.1:15672");
    assert_eq!(e["TLS"], "amqps://127.0.0.1:6671");
    // Reading one is needing the container.
    assert_eq!(cfg.instance("api").unwrap().deps[0].name, "queue");
}

#[test]
fn a_port_is_the_main_one_and_a_block_is_another() {
    let cfg = World::new().load(QUEUE, &NoShares).unwrap();
    let i = cfg.instance("queue").unwrap();
    assert_eq!(i.port, 5672);
    let ports: Vec<_> = i
        .ports
        .iter()
        .map(|p| (p.name.as_str(), p.port, p.inside, p.host_port))
        .collect();
    assert_eq!(
        ports,
        [("web", 15672, 15672, false), ("tls", 6671, 5671, true)]
    );
    // The one with a host_port is also held on 127.0.0.1 where there are names.
    let fixed = doze_config::ports::fixed(i, true);
    assert_eq!(fixed.len(), 1);
    assert_eq!(fixed[0].why, "host_port = 6671 in port \"tls\"");
    let all: Vec<u16> = doze_config::ports::fixed(i, false)
        .iter()
        .map(|f| f.port)
        .collect();
    assert_eq!(all, [5672, 15672, 6671]);
}

#[test]
fn what_is_written_wrong_is_said_where_it_is() {
    let twice = refused(&queue(
        "  port \"web\" { port = 1 }\n  port \"web\" { port = 2 }",
    ));
    assert!(
        twice.contains("container \"queue\": port \"web\" is declared twice"),
        "{twice}"
    );
    let same = refused(&queue("  port \"web\" { port = 5672 }"));
    assert!(same.contains("so is the container's own `port`"), "{same}");
    assert!(same.contains("protocol = \"both\""), "{same}");
    let two = refused(&queue(
        "  port \"a\" { port = 1 }\n  port \"b\" { port = 1 }",
    ));
    assert!(
        two.contains("port \"b\" is 1, and so is port \"a\""),
        "{two}"
    );
    let list = refused(&queue("  ports = [\"15672:15672\"]"));
    assert!(list.contains("port \"web\" { port = 15672 }"), "{list}");
    let none = refused("container \"x\" {\n  image = \"x:1\"\n  port \"web\" { port = 80 }\n}\n");
    assert!(none.contains("write the port as port = 80"), "{none}");
    assert!(refused(&queue("  port \"web\" { }")).contains("\"port\" is required"));
    let word = refused(&queue(
        "  port \"web\" {\n    port = 1\n    path = \"/x\"\n  }",
    ));
    assert!(word.contains("path"), "{word}");
    let big = refused(&queue("  port \"web\" { port = 70000 }"));
    assert!(big.contains("out of range"), "{big}");
    // At the container's name doze's own front door has these two.
    let https = "  port \"tls\" { port = 443 }";
    assert!(refused(&format!("{NAMES}{}", queue(https))).contains("doze itself answers"));
    let w = World::new();
    assert!(
        w.load(&format!("{NO_NAMES}{}", queue(https)), &NoShares)
            .is_ok()
    );
}

#[test]
fn two_blocks_at_one_port_without_names_are_a_mistake() {
    let page = "container \"other\" {\n  image = \"x:1\"\n  port  = 15672\n}\n";
    let w = World::new();
    let e = w
        .load(&format!("{NO_NAMES}{QUEUE}{page}"), &NoShares)
        .unwrap_err();
    assert!(e.to_string().contains("port \"web\" of \"queue\""), "{e}");
    assert!(e.to_string().contains("port conflict"), "{e}");
    let named = w.load(&format!("{NAMES}{QUEUE}{page}"), &NoShares);
    assert!(named.is_ok(), "each at a name of its own");
}

#[test]
fn an_edit_to_a_port_is_an_edit_to_the_block_and_one_to_its_url_is_not() {
    let w = World::new();
    let print = |src: &str| {
        let cfg = w.shape(src, &NoShares).unwrap();
        cfg.block_fingerprints()["queue"].clone()
    };
    let (was, moved) = (print(QUEUE), print(&QUEUE.replace("15672", "15673")));
    assert!(!was.runs_as(&moved));
    let url = print(&QUEUE.replace("amqps://$HOST", "amqps://u@$HOST"));
    assert!(was.runs_as(&url) && was.url != url.url);
}

/// It runs as it did. Which port is the page can follow from the order, and that is told as an edit to a `url` is.
#[test]
fn the_order_of_the_blocks_changes_nothing_that_runs() {
    let w = World::new();
    let print = |blocks: &str| {
        let cfg = w.shape(&queue(blocks), &NoShares).unwrap();
        cfg.block_fingerprints()["queue"].clone()
    };
    let (a, b) = (
        "  port \"a\" { port = 1111 }\n",
        "  port \"b\" { port = 2222 }\n",
    );
    let (one, other) = (print(&format!("{a}{b}")), print(&format!("{b}{a}")));
    assert!(one.runs_as(&other) && one.url != other.url);
    assert!(!one.runs_as(&print(a)));
    let web = "  port \"web\" { port = 3333 }\n";
    let (one, other) = (print(&format!("{a}{web}")), print(&format!("{web}{a}")));
    assert_eq!(one, other);
}

/// The daemon that runs it has names on, so what a name cannot have is refused in every project.
#[test]
fn a_shared_one_is_judged_as_one_with_a_name() {
    let w = World::new();
    let own = queue("  port \"tls\" { port = 443 }\n");
    let shared = own.replace("  port  = 5672", "  shared = true\n  port  = 5672");
    assert!(w.load(&format!("{NO_NAMES}{own}"), &NoShares).is_ok());
    for names in [NO_NAMES, NAMES] {
        let why = said(&w.load(&format!("{names}{shared}"), &NoShares).unwrap_err());
        assert!(why.contains("port \"tls\" cannot be at 443 here"), "{why}");
    }
    // One that came from an older doze is refused too.
    let moved = shared.replace("port = 443", "port = 444");
    let cfg = w.shape(&format!("{NO_NAMES}{moved}"), &NoShares).unwrap();
    let settings = &cfg.instance("queue").unwrap().shared().unwrap().settings;
    let mut sent = serde_json::to_value(settings).unwrap();
    assert_eq!(settings.check(), Ok(()));
    for number in ["port", "inside"] {
        sent["ports"][0][number] = 443.into();
    }
    let sent: doze_config::SharedSettings = serde_json::from_value(sent).unwrap();
    assert!(sent.check().unwrap_err().contains("cannot be at 443"));
}

/// It is there, at these addresses.
struct There;

impl Shares for There {
    fn join(&self, _: Who<'_>, _: Named<'_>, shared: &SharedContainer) -> Answer {
        assert_eq!(shared.settings.ports().len(), 2);
        Answer::Ready(Joined {
            address: "127.0.0.1:40000".into(),
            ports: BTreeMap::from([
                ("web".into(), "127.0.0.1:40001".into()),
                ("tls".into(), "127.0.0.1:40002".into()),
            ]),
            data: "d".into(),
        })
    }
}

#[test]
fn a_shared_ones_ports_are_where_its_daemon_says() {
    let shared = QUEUE.replace("  port  = 5672", "  shared = true\n  port  = 5672");
    let w = World::new();
    let src = format!("{shared}{API}");
    let e = env(&w.load(&src, &There).unwrap(), "api");
    assert_eq!(e["WEB"], "http://127.0.0.1:40001");
    assert_eq!(e["TLS"], "amqps://127.0.0.1:40002");
    assert_eq!(e["NUMBER"], "40001");
    // With nobody to ask, at its own name in the project.
    let e = env(&w.load(&format!("{NAMES}{src}"), &NoShares).unwrap(), "api");
    assert_eq!(e["WEB"], "http://queue.shop.doze:15672");
    // The url is this project's own, so it is no setting; the port is one.
    let of = |src: &str| {
        let cfg = w.shape(src, &NoShares).unwrap();
        let i = cfg.instance("queue").unwrap();
        i.shared().unwrap().settings.clone()
    };
    let was = of(&shared);
    assert_eq!(was.differs(&of(&shared.replace("amqps:", "x:"))), [""; 0]);
    assert_eq!(
        was.differs(&of(&shared.replace("15672", "15673"))),
        ["port \"web\""]
    );
    assert_eq!(was.check(), Ok(()));
}

#[test]
fn a_secret_in_the_url_of_a_port_stays_one() {
    let src = format!(
        "variable \"password\" {{\n  default   = \"hunter2x\"\n  sensitive = true\n}}\n{}output \"tls\" {{\n  value = container.queue.ports.tls.url\n}}\noutput \"web\" {{\n  value = container.queue.ports.web.address\n}}\n",
        QUEUE.replace("amqps://$HOST", "amqps://u:${var.password}@$HOST")
    );
    let cfg = World::new().load(&src, &NoShares).unwrap();
    assert!(cfg.outputs["tls"].sensitive && !cfg.outputs["web"].sensitive);
}
