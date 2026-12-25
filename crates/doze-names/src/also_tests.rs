//! A second name leads to where the first one does, whatever becomes of either's holder. Two processes hold them, as a
//! project's daemon and the one that runs the shared containers do.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use crate::registry::tests::{Other, home, reg};
use crate::registry::{KEPT_AFTER_A_KILL, now_secs};
use crate::{Error, Lease, Name, Registry};
use std::net::Ipv4Addr;
use std::path::Path;

const FIRST: &str = "postgres-18.shared.doze";
const SECOND: &str = "db.shop.doze";

/// A registry of `home` as the process `of` has it.
fn of(home: &Path, of: &Other) -> Registry {
    let mut r = reg(home, "doze");
    r.pid = of.pid();
    r
}

fn host(name: &str) -> Name {
    let (service, stack) = name.trim_end_matches(".doze").split_once('.').unwrap();
    Name::qualified(service, stack)
}

fn first(r: &Registry) -> Lease {
    r.claim(&host(FIRST)).unwrap()
}

/// The file as a program from before second names reads it: the addresses alone.
fn as_an_old_one_reads(r: &Registry, name: &str) -> String {
    let raw = std::fs::read(r.path()).unwrap();
    let all: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    all[name]["ip"].as_str().unwrap_or_default().to_owned()
}

#[test]
fn it_leads_to_the_first_and_goes_where_that_goes() {
    let (home, runs, shop) = (home(), Other::spawn(), Other::spawn());
    let (runs, shop) = (of(&home, &runs), of(&home, &shop));
    let at = first(&runs).ip;
    shop.also(&host(SECOND), FIRST).unwrap();
    assert_eq!(shop.resolve(SECOND), Some(at));
    assert_eq!(shop.resolve(&format!("api.{SECOND}")), Some(at));
    assert_eq!(as_an_old_one_reads(&shop, SECOND), at.to_string());
    // The first gets another address: its holder says that once.
    let other = Ipv4Addr::LOCALHOST;
    assert_ne!(at, other);
    runs.claim_at(&host(FIRST), other).unwrap();
    assert_eq!(shop.resolve(SECOND), Some(other));
    assert_eq!(as_an_old_one_reads(&shop, SECOND), other.to_string());
}

/// A program from before second names wrote the file, and left the copy where the first name was.
#[test]
fn what_the_file_says_of_its_address_is_not_believed() {
    let (home, runs, shop) = (home(), Other::spawn(), Other::spawn());
    let (runs, shop) = (of(&home, &runs), of(&home, &shop));
    let at = first(&runs).ip;
    shop.also(&host(SECOND), FIRST).unwrap();
    let raw = std::fs::read_to_string(shop.path()).unwrap();
    let mut all: serde_json::Value = serde_json::from_str(&raw).unwrap();
    all[SECOND]["ip"] = "127.0.0.9".into();
    std::fs::write(shop.path(), all.to_string()).unwrap();
    assert_eq!(shop.resolve(SECOND), Some(at));
    assert_eq!(shop.peek().lookup(SECOND).unwrap().addr(), Some(at));
    // The first name is gone from it, with nothing else to clean up.
    all.as_object_mut().unwrap().remove(FIRST);
    std::fs::write(shop.path(), all.to_string()).unwrap();
    assert_eq!(shop.resolve(SECOND), None);
}

/// The ports of the address, TCP and UDP, are the first name's: the second adds none, and takes none away.
#[test]
fn the_network_daemon_has_the_ports_of_the_address_once() {
    let (home, shop) = (home(), Other::spawn());
    let shop = of(&home, &shop);
    let runs = reg(&home, "doze");
    let lease = first(&runs);
    let ports = |public: &str, private: u16| {
        runs.update(|m| {
            let e = m.get_mut(FIRST).unwrap();
            e.ports.insert(public.into(), private);
            Ok(())
        })
        .unwrap();
    };
    ports("5432", 40_001);
    ports("8125/udp", 40_002);
    let table = || crate::table::read_port_table(shop.path(), crate::pool::LOOPBACK).unwrap();
    let before = table();
    shop.also(&host(SECOND), FIRST).unwrap();
    // One that comes after the first in the file, too.
    shop.also(&host("zdb.shop.doze"), FIRST).unwrap();
    // A network daemon from before second names reads no port of its own there, and not the front door's.
    let raw = std::fs::read(shop.path()).unwrap();
    let file: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(
        file[SECOND]["ports"],
        serde_json::json!({"443": 0, "80": 0})
    );
    let (after, at) = (table(), lease.ip.octets());
    assert_eq!(after.len(), before.len());
    assert_eq!(after.owner(at), Some(std::process::id()));
    use crate::nat::Forwards as _;
    assert_eq!(after.private(at, 5432), Some(40_001));
    assert_eq!(after.private_udp(at, 8125), Some(40_002));
}

/// Its route and so its certificate, which is made for the name that was asked for.
#[test]
fn a_web_server_is_routed_by_either_name() {
    let (home, runs, shop) = (home(), Other::spawn(), Other::spawn());
    let (runs, shop) = (of(&home, &runs), of(&home, &shop));
    let lease = first(&runs);
    shop.also(&host(SECOND), FIRST).unwrap();
    assert_eq!(shop.front_target(SECOND), None);
    lease.route("127.0.0.1:8080").unwrap();
    assert_eq!(shop.front_target(SECOND).as_deref(), Some("127.0.0.1:8080"));
    assert_eq!(
        shop.url_for(SECOND).unwrap(),
        format!("http://{SECOND}:8080")
    );
    #[cfg(feature = "serve")]
    {
        let ca = crate::certs::CaSource::new(&home.join("ca"), std::time::Duration::ZERO);
        let certs = crate::certs::Certs::new(shop.clone(), ca);
        assert!(certs.for_name(SECOND).is_some());
        assert!(certs.for_name("dbb.shop.doze").is_none());
    }
    lease.release().unwrap();
    assert_eq!(
        (shop.front_target(SECOND), shop.resolve(SECOND)),
        (None, None)
    );
}

/// The one that listens stops, comes back, and is killed.
#[test]
fn it_is_kept_for_as_long_as_the_first_and_leads_to_no_stranger_after_it() {
    let (home, shop) = (home(), Other::spawn());
    let shop = of(&home, &shop);
    let at = {
        let runs = Other::spawn();
        let runs = of(&home, &runs);
        shop.also(&host(SECOND), FIRST).unwrap();
        assert_eq!(shop.resolve(SECOND), None, "before there is a first");
        let at = first(&runs).ip;
        runs.park().unwrap();
        at
    };
    // Stopped in order: a day, and refused there. Whoever comes meanwhile gets another address.
    assert_eq!(shop.resolve(SECOND), Some(at));
    assert_ne!(shop.claim(&host("db.blog.doze")).unwrap().ip, at);
    {
        let runs = Other::spawn();
        // The next one has the same address, though a second name leads there.
        assert_eq!(first(&of(&home, &runs)).ip, at);
    }
    // Killed: some seconds.
    assert_eq!(shop.resolve(SECOND), Some(at));
    let over = now_secs() - crate::registry::PARKED_FOR.as_secs() - 1;
    shop.update(|m| {
        let e = m.get_mut(FIRST).unwrap();
        assert!(e.is_parked() && e.parked < now_secs() - KEPT_AFTER_A_KILL.as_secs());
        e.parked = over;
        Ok(())
    })
    .unwrap();
    assert_eq!(shop.resolve(SECOND), None);
    assert_eq!(as_an_old_one_reads(&shop, SECOND), "");
}

/// The project stops or is killed: nothing is kept, and the name is free for a container of the stack's own at once.
#[test]
fn it_goes_with_its_holder() {
    let (home, runs) = (home(), Other::spawn());
    let runs = of(&home, &runs);
    let at = first(&runs).ip;
    for parks in [false, true] {
        {
            let shop = Other::spawn();
            let shop = of(&home, &shop);
            shop.also(&host(SECOND), FIRST).unwrap();
            if parks {
                assert_eq!(shop.park().unwrap(), 0);
            }
        }
        assert_eq!(runs.resolve(SECOND), None);
        assert_eq!(runs.resolve(FIRST), Some(at));
    }
    let next = Other::spawn();
    let own = of(&home, &next).claim(&host(SECOND)).unwrap();
    assert_ne!(own.ip, at);
}

/// `shared` is put in the block of a container of the stack's own, whose name is kept for 24 hours after `doze down`.
#[test]
fn it_takes_the_place_of_the_stacks_own_that_is_down() {
    let (home, runs) = (home(), Other::spawn());
    let runs = of(&home, &runs);
    let at = first(&runs).ip;
    {
        let own = Other::spawn();
        let own = of(&home, &own);
        own.claim(&host(SECOND)).unwrap();
        assert_eq!(own.park().unwrap(), 1);
    }
    assert!(runs.resolve(SECOND).is_some_and(|ip| ip != at));
    let next = Other::spawn();
    of(&home, &next).also(&host(SECOND), FIRST).unwrap();
    assert_eq!(runs.resolve(SECOND), Some(at));
}

#[test]
fn one_that_another_program_has_is_refused_with_who() {
    let (home, shop, other) = (home(), Other::spawn(), Other::spawn());
    let (shop, theirs) = (of(&home, &shop), of(&home, &other));
    theirs.claim(&host(SECOND)).unwrap();
    let held = shop.also(&host(SECOND), FIRST).unwrap_err();
    assert!(
        matches!(&held, Error::Held { host, pid, .. } if host == SECOND && *pid == other.pid()),
        "{held}"
    );
    // Two of one process for two containers: the first stays.
    shop.also(&host("a.shop.doze"), FIRST).unwrap();
    shop.also(&host("a.shop.doze"), FIRST).unwrap();
    assert!(
        shop.also(&host("a.shop.doze"), "valkey-9.shared.doze")
            .is_err()
    );
    assert!(shop.claim(&host("a.shop.doze")).is_err());
}

/// No chain, no circle, and nothing outside the zone.
#[test]
fn the_first_name_is_no_second_one() {
    let (home, shop) = (home(), Other::spawn());
    let shop = of(&home, &shop);
    shop.also(&host("a.shop.doze"), "b.shop.doze").unwrap();
    shop.also(&host("b.shop.doze"), "a.shop.doze").unwrap();
    shop.claim_at(&Name::domain("dev.acme.com"), Ipv4Addr::LOCALHOST)
        .unwrap();
    shop.also(&host("c.shop.doze"), "dev.acme.com").unwrap();
    first(&shop);
    shop.also(&host("d.shop.doze"), FIRST).unwrap();
    shop.also(&host("e.shop.doze"), "d.shop.doze").unwrap();
    assert!(shop.resolve("d.shop.doze").is_some());
    for name in ["a.shop.doze", "b.shop.doze", "c.shop.doze", "e.shop.doze"] {
        assert_eq!(shop.resolve(name), None, "{name}");
    }
}
