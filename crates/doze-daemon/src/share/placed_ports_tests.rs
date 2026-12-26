#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::super::store::Shared;
use super::*;
use doze_control::ShareProject;

fn web(port: u16) -> ContainerPort {
    ContainerPort {
        name: "web".into(),
        port,
        inside: port,
        ..ContainerPort::default()
    }
}

fn used(port: Option<u16>, web: Option<u16>) -> Shared {
    Shared {
        port,
        ports: web.map(|p| ("web".to_owned(), p)).into_iter().collect(),
        projects: vec![ShareProject {
            name: "shop".into(),
            dir: "/shop".into(),
        }],
        ..Shared::default()
    }
}

fn free() -> u16 {
    doze_engine::ports::free_port().unwrap()
}

fn placed(users: &mut Users, main: u16, port: u16, how: Addressing) -> Result<Ports, u16> {
    place(users, "queue", (main, &[web(port)]), how).unwrap()
}

/// With an address of its own it has its own number there, and on 127.0.0.1 only what somebody was told.
#[test]
fn at_an_address_of_its_own_a_port_keeps_its_number() {
    let (own, told) = (free(), free());
    for had in [None, Some(told)] {
        let mut users = Users::from([("queue".to_owned(), used(None, had))]);
        let p = placed(&mut users, 1, own, Addressing::Own).unwrap();
        assert_eq!(p.at["web"], own);
        assert_eq!(p.beside.get("web").copied(), had);
        assert_eq!(users["queue"].ports.get("web").copied(), had);
    }
}

/// On 127.0.0.1 it makes way for its own container's main port and for every port another container has, and what was told
/// stays through the next daemon.
#[test]
fn on_one_address_a_port_makes_way_and_then_stays() {
    for how in [Addressing::Off, Addressing::Shared] {
        let (own, main, theirs) = (free(), free(), free());
        for wants in [own, main, theirs] {
            let other = used(None, Some(theirs));
            let mut users = Users::from([
                ("other".to_owned(), other),
                ("queue".to_owned(), used(Some(main), None)),
            ]);
            let at = placed(&mut users, main, wants, how).unwrap().at["web"];
            assert_eq!(at == wants, wants == own, "{how:?}");
            assert!(at != main && at != theirs);
            let again = placed(&mut users, main, wants, how).unwrap();
            assert_eq!(again.at["web"], at, "{how:?}");
        }
    }
}

#[test]
fn a_told_port_that_something_else_has_is_said_and_nothing_changes() {
    let taken = std::net::TcpListener::bind((doze_bind::LOOPBACK, 0)).unwrap();
    let busy = taken.local_addr().unwrap().port();
    let mut users = Users::from([("queue".to_owned(), used(None, Some(busy)))]);
    let before = users.clone();
    for how in [Addressing::Off, Addressing::Own] {
        assert_eq!(placed(&mut users, 1, free(), how), Err(busy));
        assert_eq!(users, before);
    }
    // A port that its settings have no more is nobody's.
    let none = place(&mut users, "queue", (1, &[]), Addressing::Off);
    assert_eq!(none.unwrap().unwrap(), Ports::default());
    assert!(users["queue"].ports.is_empty());
}
