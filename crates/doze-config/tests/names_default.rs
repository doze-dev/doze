//! Whether a stack has `.doze` names (difference 21), row by row of docs/names.md: what doze.hcl says, what
//! `DOZE_ZONE` says, whether the machine was set up, and what each block is reached at then.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod support;

use doze_config::host::PortsHere;
use doze_config::model::Unnamed;
use doze_config::{Config, Host, NoShares, Options, load, load_shape};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use support::{Fixtures, OracleHost};

/// A machine that was set up for names or not, with a `DOZE_ZONE` or none.
struct Machine {
    os: OracleHost,
    set_up: bool,
    ports: PortsHere,
    /// What other programs listen at.
    others: Vec<u16>,
}

impl Host for Machine {
    fn env_lookup(&self) -> doze_hcl::funcs::EnvLookup {
        let of: doze_hcl::funcs::EnvLookup = self.os.env_lookup();
        Arc::new(move |name: &str| of(name))
    }
    fn cwd(&self) -> PathBuf {
        self.os.cwd()
    }
    fn home_dir(&self) -> Option<PathBuf> {
        self.os.home_dir()
    }
    fn valid_domain(&self, host: &str) -> Result<(), String> {
        self.os.valid_domain(host)
    }
    fn route_domain(&self, host: &str) -> String {
        self.os.route_domain(host)
    }
    fn check_certificate(&self, cert: &Path, key: &Path, domain: &str) -> Result<(), String> {
        self.os.check_certificate(cert, key, domain)
    }
    fn unnamed(&self, _home: &Path, zone: Option<&str>) -> Option<Unnamed> {
        support::unnamed(zone, self.set_up)
    }
    fn ports_here(&self, _data_dir: &Path) -> PortsHere {
        self.ports.clone()
    }
    fn someone_has(&self, port: u16, _: doze_config::model::Transport) -> bool {
        self.others.contains(&port)
    }
}

const SET_UP: (bool, Option<&str>) = (true, None);
const NOT_SET_UP: (bool, Option<&str>) = (false, None);

fn read(
    tag: &str,
    src: &str,
    (set_up, zone): (bool, Option<&str>),
    shape: bool,
) -> Result<Config, doze_config::Error> {
    let nobody = (PortsHere::default(), Vec::new());
    read_beside(tag, src, (set_up, zone), shape, nobody)
}

fn read_beside(
    tag: &str,
    src: &str,
    (set_up, zone): (bool, Option<&str>),
    shape: bool,
    (ports, others): (PortsHere, Vec<u16>),
) -> Result<Config, doze_config::Error> {
    let dir = std::env::temp_dir().join(format!("doze-names-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("doze.hcl");
    std::fs::write(&file, src).unwrap();
    let host = Machine {
        os: OracleHost {
            home: dir.join("home"),
            cwd: dir.clone(),
            zone: zone.map(str::to_owned),
        },
        set_up,
        ports,
        others,
    };
    let opts = Options {
        host: &host,
        modules: &Fixtures,
        vars: Default::default(),
        version: "dev".into(),
        shares: &NoShares,
    };
    let path = file.to_string_lossy().into_owned();
    let c = match shape {
        true => load_shape(&path, &opts),
        false => load(&path, &opts),
    };
    let _ = std::fs::remove_dir_all(&dir);
    c
}

/// Two databases at their usual port and an app that is told both.
const SHOP: &str = r#"
stack = "shop"

container "db" {
  image = "postgres:18"
  port  = 5432
  url   = "postgres://u:p@$HOST:$PORT/a"
}

container "reports" {
  image = "postgres:18"
  port  = 5432
  url   = "postgres://u:p@$HOST:$PORT/b"
}

app "api" {
  run  = "x"
  port = 8080
  env = {
    DB      = container.db.url
    REPORTS = container.reports.url
  }
}
"#;

fn env(c: &Config, name: &str) -> String {
    let api = c.instances.iter().find(|i| i.name == "api").unwrap();
    let doze_config::Spec::Command(cmd) = &api.spec else {
        panic!("not an app")
    };
    cmd.env[name].clone()
}

#[test]
fn a_stack_has_names_unless_it_or_the_machine_says_otherwise() {
    let with = |line: &str| format!("defaults {{\n  {line}\n}}\n{SHOP}");
    let unwritten = SHOP.to_owned();
    let no_word = with("sleep = \"2m\"");
    let on = with("names = true");
    let off = with("names = false");
    let not = Some(Unnamed::NotSetUp);
    let switched = Some(Unnamed::SwitchedOff);
    let rows = [
        ("unwritten", &unwritten, SET_UP, (true, None)),
        (
            "a defaults block without it",
            &no_word,
            SET_UP,
            (true, None),
        ),
        ("true is the same", &on, SET_UP, (true, None)),
        ("false", &off, SET_UP, (false, None)),
        ("not set up", &unwritten, NOT_SET_UP, (false, not)),
        ("true, not set up", &on, NOT_SET_UP, (false, not)),
        ("false, not set up", &off, NOT_SET_UP, (false, None)),
        (
            "zone off",
            &unwritten,
            (true, Some("off")),
            (false, switched),
        ),
        ("zone off, false", &off, (true, Some("0")), (false, None)),
        (
            "zone on, not looked at",
            &unwritten,
            (false, Some("on")),
            (true, None),
        ),
        ("zone on, false", &off, (false, Some("on")), (false, None)),
        ("zone empty", &unwritten, (false, Some("")), (false, not)),
    ];
    for (what, src, machine, (names, unnamed)) in rows {
        for shape in [false, true] {
            let c = match read("rows", src, machine, shape) {
                Ok(c) => c,
                // Its two databases are at one port, and it said it wants no names.
                Err(e) if !names && unnamed.is_none() && !shape => {
                    assert!(e.text.contains("port conflict"), "{what}: {}", e.text);
                    assert!(e.text.contains("names = false"), "{what}: {}", e.text);
                    assert!(!e.text.contains("names = true"), "{what}: {}", e.text);
                    continue;
                }
                Err(e) => panic!("{what}: {}", e.text),
            };
            assert_eq!(
                (c.defaults.names, c.defaults.unnamed),
                (names, unnamed),
                "{what}"
            );
            assert_eq!(
                c.defaults.wants_names(),
                names || unnamed.is_some(),
                "{what}"
            );
        }
    }
}

#[test]
fn apps_are_told_names_where_they_open_and_127_0_0_1_where_they_do_not() {
    let named = read("told", SHOP, SET_UP, false).unwrap();
    assert_eq!(env(&named, "DB"), "postgres://u:p@db.shop.doze:5432/a");
    assert_eq!(
        env(&named, "REPORTS"),
        "postgres://u:p@reports.shop.doze:5432/b"
    );
    assert!(
        named.start_warnings.is_empty(),
        "{:?}",
        named.start_warnings
    );
    for machine in [NOT_SET_UP, (true, Some("off"))] {
        for shape in [false, true] {
            let c = read("told-not", SHOP, machine, shape).unwrap();
            assert_eq!(env(&c, "DB"), "postgres://u:p@127.0.0.1:5432/a");
            // The second at a port of its own, and what reads its address is told that one.
            assert_eq!(env(&c, "REPORTS"), "postgres://u:p@127.0.0.1:5433/b");
            let moved = "reports is at port 5433 here, not 5432";
            assert_eq!(c.start_warnings.len(), 1, "{:?}", c.start_warnings);
            assert!(
                c.start_warnings[0].starts_with(moved),
                "{:?}",
                c.start_warnings
            );
            // Of the machine and not of the file: `doze lint` has nothing to say.
            assert!(
                !c.warnings.iter().any(|w| w.contains(moved)),
                "{:?}",
                c.warnings
            );
        }
    }
}

#[test]
fn what_a_person_fixed_keeps_its_port_and_the_rest_make_way() {
    let src = r#"
container "db" {
  image = "x:1"
  port  = 3000
}
container "mail" {
  image     = "x:1"
  port      = 80
  host_port = 3001
}
container "site" {
  image = "nginx"
  port  = 80
}
module "recorddb" "a" {
  version = "1"
}
module "recorddb" "b" {
  version = "1"
}
app "off" {
  run     = "x"
  port    = 3000
  enabled = false
}
app "web" {
  run  = "x"
  port = 3000
}
"#;
    let c = read("fixed", src, NOT_SET_UP, false).unwrap();
    let port = |name: &str| c.instances.iter().find(|i| i.name == name).unwrap().port;
    assert_eq!(port("web"), 3000, "an app's own port");
    assert_eq!(port("mail"), 3001, "a host_port");
    assert_eq!(port("db"), 3002, "the next that no block has or wants");
    assert_eq!((port("a"), port("b")), (5432, 5433), "two modules");
    // At its name the front door leads to it; 127.0.0.1:80 is the front door's, or the system's.
    assert_eq!(port("site"), 8080);
    let named = read("fixed-named", src, SET_UP, false).unwrap();
    assert_eq!(
        named
            .instances
            .iter()
            .find(|i| i.name == "db")
            .unwrap()
            .port,
        3000
    );
}

#[test]
fn a_port_beside_a_container_makes_way_for_every_main_one() {
    let src = r#"
container "queue" {
  image = "rabbitmq:4-management"
  port  = 5672
  port "web" {
    port = 8080
  }
}
container "db" {
  image = "x:1"
  port  = 8080
}
app "api" {
  run = "x"
  env = { WEB = container.queue.ports.web.url }
}
"#;
    let c = read("beside", src, NOT_SET_UP, false).unwrap();
    assert_eq!(c.instance("db").unwrap().port, 8080);
    let queue = c.instance("queue").unwrap();
    assert_eq!((queue.port, queue.ports[0].port), (5672, 8081));
    assert_eq!(queue.ports[0].inside, 8080);
    assert_eq!(env(&c, "WEB"), "http://127.0.0.1:8081");
    let said = c.start_warnings.join("\n");
    assert!(
        said.contains("port \"web\" of queue is at port 8081 here, not 8080, which is db's"),
        "{said}"
    );
    let c = read("beside-named", src, SET_UP, false).unwrap();
    assert_eq!(c.instance("queue").unwrap().ports[0].port, 8080);
}

/// A web server's image at 80 is given the next port that no other program has, and keeps it while the stack runs, whose own
/// listener is at it then.
#[test]
fn a_port_that_another_program_has_is_given_to_no_block() {
    let src = r#"
container "site" {
  image = "nginx"
  port  = 80
}
container "admin" {
  image = "nginx"
  port  = 80
}
container "api" {
  image = "x:1"
  port  = 8082
}
"#;
    let read = |given: &[(&str, u16)], look: bool, others: &[u16]| {
        let given = given.iter().map(|(k, p)| ((*k).to_owned(), *p)).collect();
        let ports = PortsHere {
            given,
            runs: true,
            look,
        };
        read_beside("others", src, NOT_SET_UP, true, (ports, others.to_vec())).unwrap()
    };
    let at = |c: &Config| ["site", "admin", "api"].map(|n| c.instance(n).unwrap().port);

    let free = read(&[], true, &[]);
    assert_eq!(at(&free), [8080, 8081, 8082]);
    assert!(
        !free.start_warnings.join("\n").contains("other program"),
        "{:?}",
        free.start_warnings
    );
    // 8082 is what the file has `api` at, taken or not: its start says who has it.
    let c = read(&[], true, &[8080, 8082, 8083]);
    assert_eq!(at(&c), [8081, 8084, 8082]);
    let said = c.start_warnings.join("\n");
    assert!(
        said.contains("site is at port 8081 here, not 80")
            && said.contains("another program has 8080")
            && said.contains("admin is at port 8084 here, not 80"),
        "{said}"
    );
    // The stack runs, and what it listens at is its own.
    let given = c.moved_ports.iter().map(|(k, p)| (k.as_str(), *p));
    let given: Vec<(&str, u16)> = given.collect();
    let again = read(&given, true, &[8080, 8081, 8082, 8084]);
    assert_eq!(at(&again), at(&c));
    assert_eq!(again.block_fingerprints(), c.block_fingerprints());
    // Only what was looked for and found is said of others: 8083 is free again.
    let said = read(&given, true, &[8080, 8081, 8082, 8084]);
    let said = said.start_warnings.join("\n");
    assert!(
        said.contains("another program has 8080") && !said.contains("8083"),
        "{said}"
    );
    // It runs, and wrote nothing down.
    assert_eq!(at(&read(&[], false, &[8080, 8081])), [8080, 8081, 8082]);
}

/// A block that leaves the file takes its port with it, and the others stay where they are: with the daemon that runs, which
/// has that port still, and with the next one.
#[test]
fn a_block_that_leaves_the_file_moves_no_other() {
    let block = |n: &str| format!("container \"{n}\" {{\n  image = \"x\"\n  port  = 5000\n}}\n");
    let read = |names: &[&str], given: &BTreeMap<String, u16>, runs, others: &[u16]| {
        let ports = PortsHere {
            given: given.clone(),
            runs,
            look: true,
        };
        let src: String = names.iter().map(|n| block(n)).collect();
        read_beside("leaves", &src, NOT_SET_UP, true, (ports, others.to_vec())).unwrap()
    };
    let at = |c: &Config, n: &str| c.instance(n).unwrap().port;
    let first = read(&["db", "a", "b", "c"], &BTreeMap::new(), false, &[]);
    assert_eq!(["a", "b", "c"].map(|n| at(&first, n)), [5001, 5002, 5003]);
    let given = &first.moved_ports;
    let its = [5000, 5001, 5002, 5003];
    for (runs, others) in [(true, &its[..]), (false, &[])] {
        let c = read(&["db", "b", "c"], given, runs, others);
        assert_eq!(["b", "c"].map(|n| at(&c, n)), [5002, 5003], "{runs}");
        let said = c.start_warnings.join("\n");
        assert!(!said.contains("other program"), "{said}");
        // One that comes gets what was left, and nobody else's.
        let c = read(&["db", "new", "b", "c"], given, runs, others);
        assert_eq!(["new", "b", "c"].map(|n| at(&c, n)), [5001, 5002, 5003]);
        let c = read(&["db", "new", "a", "b", "c"], given, runs, others);
        assert_eq!(["new", "a"].map(|n| at(&c, n)), [5004, 5001], "{runs}");
    }
    // Another program took one meanwhile.
    let c = read(&["db", "b", "c"], given, false, &[5002]);
    assert_eq!(["b", "c"].map(|n| at(&c, n)), [5001, 5003]);
}

/// The one that had the port they all ask for leaves: who used it there does not find another in its place unsaid.
#[test]
fn a_port_that_was_anothers_is_taken_by_nobody_unsaid() {
    let read = |src: &str, given: &[(&str, u16)], runs, others: &[u16]| {
        let given = given.iter().map(|(k, p)| ((*k).to_owned(), *p)).collect();
        let look = true;
        let ports = PortsHere { given, runs, look };
        let c = read_beside("was", src, NOT_SET_UP, true, (ports, others.to_vec())).unwrap();
        let of = |n: &str| c.instance(n).unwrap().port;
        ([of("a"), of("b")], c.start_warnings.join("\n"), c)
    };
    let block = |n: &str, more: &str| {
        format!("container \"{n}\" {{\n  image = \"x\"\n  port  = 5000\n{more}}}\n")
    };
    let two = [block("a", ""), block("b", "")].concat();
    let given = [("5000 a", 5001), ("5000 b", 5002)];
    for (runs, others) in [(true, &[5000, 5001, 5002][..]), (false, &[])] {
        let (at, said, c) = read(&two, &given, runs, others);
        assert_eq!(at, [5001, 5002], "{runs}: {said}");
        for says in ["a stays at port 5001 here, not 5000", "host_port = 5000"] {
            assert!(said.contains(says), "{says}: {said}");
        }
        // And at the next start.
        assert_eq!(c.moved_ports.values().collect::<Vec<_>>(), [&5001, &5002]);
    }
    // As it was told to.
    let fixed = [block("a", "  host_port = 5000\n"), block("b", "")].concat();
    let (at, said, _) = read(&fixed, &given, false, &[]);
    assert_eq!(at, [5000, 5002]);
    let again = "a is at port 5000 here again, and no longer at 5001";
    assert!(said.contains(again), "{said}");
    // Another program has it by now.
    let (at, said, _) = read(&two, &given, false, &[5001]);
    assert_eq!(at, [5000, 5002]);
    assert!(said.contains(again), "{said}");
    // No port that is given to anybody.
    for bad in [0, 22, 5000] {
        let (at, _, _) = read(&two, &[("5000 b", bad)], false, &[]);
        assert_eq!(at, [5000, 5001], "{bad}");
    }
    // A module has no host_port.
    let module = |n: &str, more: &str| {
        format!("module \"recorddb\" \"{n}\" {{\n  version = \"1\"\n{more}}}\n")
    };
    let two = [module("a", ""), module("b", "")].concat();
    let (at, said, _) = read(&two, &[("5432 a", 5433), ("5432 b", 5434)], false, &[]);
    assert_eq!(at, [5433, 5434]);
    let way = "listen = \"127.0.0.1:5432\"";
    assert!(said.contains(way), "{said}");
    let two = [module("a", &format!("  {way}\n")), module("b", "")].concat();
    let c = read(&two, &[("5432 b", 5434)], false, &[]).2;
    assert_eq!(c.instance("a").unwrap().listen, "127.0.0.1:5432");
    assert_eq!(c.instance("b").unwrap().port, 5434);
}

#[test]
fn an_apps_domains_are_no_mistake_on_a_machine_that_cannot_serve_them() {
    let src = "app \"web\" {\n  run = \"x\"\n  port = 3000\n  domains = [\"shop.example\"]\n}\n";
    assert!(read("dom", src, SET_UP, false).is_ok());
    let c = read("dom-not", src, NOT_SET_UP, false).unwrap();
    assert!(
        c.start_warnings.is_empty(),
        "the one line of `doze up` says it: {:?}",
        c.start_warnings
    );
    let c = read("dom-off", src, (true, Some("off")), false).unwrap();
    assert!(
        c.start_warnings[0].contains("shop.example is not served here"),
        "{:?}",
        c.start_warnings
    );
    let off = format!("defaults {{\n  names = false\n}}\n{src}");
    let e = read("dom-false", &off, SET_UP, false).unwrap_err();
    assert!(e.text.contains("take `names = false` out"), "{}", e.text);
}

#[test]
fn a_file_is_right_or_wrong_wherever_it_is_read() {
    // Two blocks with one name: a mistake with names, so also where there are none.
    let twice = "app \"a-b\" {\n  run = \"x\"\n  port = 1\n}\napp \"a_b\" {\n  run = \"x\"\n  port = 2\n}\n";
    let said: Vec<String> = [SET_UP, NOT_SET_UP, (true, Some("off"))]
        .into_iter()
        .map(|m| read("same", twice, m, false).unwrap_err().text)
        .collect();
    assert!(said.windows(2).all(|w| w[0] == w[1]), "{said:?}");
}

/// After the set-up the next `doze up` moves the stack: its setting prints and its apps' differ.
#[test]
fn a_stack_moves_onto_names_at_the_next_start_after_the_set_up() {
    let before = read("move", SHOP, NOT_SET_UP, false).unwrap();
    let after = read("move", SHOP, SET_UP, false).unwrap();
    let settings = doze_config::differing(&before.setting_prints(), &after.setting_prints());
    assert_eq!(settings, ["names"]);
    // Noted by a doze that did not write that line yet, or by a newer one: no edit.
    let (mut less, all) = (before.setting_prints(), after.setting_prints());
    assert_eq!(doze_config::changed_settings(&less, &all), ["names"]);
    less.remove("names");
    assert!(doze_config::changed_settings(&less, &all).is_empty());
    assert!(doze_config::changed_settings(&all, &less).is_empty());
    let print = |c: &Config| c.block_fingerprints()["api"].fingerprint.clone();
    assert_ne!(print(&before), print(&after));
}

/// What the file says does not depend on the machine: a `host_port` that another block has is said with names and where
/// they are not set up, by `doze lint` and by `doze up`.
#[test]
fn a_host_port_of_two_blocks_is_said_on_every_machine() {
    let src = r#"
container "mail" {
  image     = "axllent/mailpit"
  port      = 1025
  host_port = 8025
}

container "queue" {
  image     = "rabbitmq:4"
  port      = 5672
  host_port = 8025
}
"#;
    let want = "mail and queue both ask for 127.0.0.1:8025, which only one of them can have: give queue another host_port, such as 8026, which no block has";
    for machine in [SET_UP, NOT_SET_UP] {
        let c = read("host-port", src, machine, true).unwrap();
        assert!(c.warnings.iter().any(|w| w == want), "{:?}", c.warnings);
        assert!(c.start_warnings.iter().any(|w| w == want));
    }
}
