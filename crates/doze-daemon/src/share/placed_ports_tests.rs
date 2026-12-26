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

fn busy_of(users: &Users, how: Addressing) -> Option<u16> {
    super::busy(users, "queue", (1, &[web(free())]), how).unwrap()
}

/// Whatever the machine does with names from one daemon to the next, each address a project was told of it is listened on.
/// It moved for a port that was taken, and the machine was set up while the project ran: the name still leads to it.
#[test]
fn what_was_told_of_a_further_port_stays_through_every_change_of_names() {
    use Addressing::{Off, Own, Shared as Lead};
    let ways = [Own, Lead, Off];
    for way in 0..81usize {
        // Another container was told its number, so on one address it gets a free one.
        let number = free();
        let mut users = Users::from([
            ("other".to_owned(), used(None, Some(number))),
            ("queue".to_owned(), used(None, None)),
        ]);
        let (mut there, mut name) = (None, None);
        for step in 0..4u32 {
            let names = ways[way / 3usize.pow(step) % 3];
            let p = placed(&mut users, 1, number, names).unwrap();
            let (at, beside) = (p.at["web"], p.beside.get("web").copied());
            let on_loopback = |port: u16| names != Own && at == port || beside == Some(port);
            assert!(there.is_none_or(on_loopback), "{way} {step}: {p:?}");
            if names != Off {
                assert!(name.is_none_or(|n| n == at), "{way} {step}: {p:?}");
                name = Some(at);
            }
            if names != Own {
                there = there.or(beside).or(Some(at));
            }
        }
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

/// With no names any more it is at its own number, which was told with the name, when that is free.
#[test]
fn without_names_a_port_keeps_the_number_it_had_with_one() {
    let own = free();
    let mut users = Users::from([("queue".to_owned(), used(None, None))]);
    placed(&mut users, 1, own, Addressing::Own).unwrap();
    assert_eq!(users["queue"].named_ports["web"], own);
    let p = placed(&mut users, 1, own, Addressing::Off).unwrap();
    assert_eq!(p.at["web"], own);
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
    // Whoever only asks what would be is told the same.
    let asks = busy_of(&users, Addressing::Off);
    assert_eq!((asks, &users), (Some(busy), &before));
    // A port that its settings have no more is nobody's.
    let none = place(&mut users, "queue", (1, &[]), Addressing::Off);
    assert_eq!(none.unwrap().unwrap(), Ports::default());
    assert!(users["queue"].ports.is_empty());
}
