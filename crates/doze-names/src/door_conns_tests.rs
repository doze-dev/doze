#![allow(clippy::unwrap_used)]

use super::*;
use crate::nat::translate;

const GW: [u8; 4] = [198, 19, 0, 1];
const WEB: [u8; 4] = [198, 19, 3, 7];

fn from_web(port: u16) -> SocketAddr {
    SocketAddr::from((WEB, port))
}

/// A bare TCP segment, its checksums left to the translation (which works them out whole).
fn segment(from: u16, to: u16, flags: u8) -> Vec<u8> {
    let mut p = vec![0u8; 40];
    p[0] = 0x45;
    p[3] = 40;
    p[8] = 64;
    p[9] = 6;
    p[12..16].copy_from_slice(&GW);
    p[16..20].copy_from_slice(&WEB);
    p[20..22].copy_from_slice(&from.to_be_bytes());
    p[22..24].copy_from_slice(&to.to_be_bytes());
    p[32] = 5 << 4;
    p[33] = flags;
    p
}

/// Where a segment goes: its ports after the translation, and whether it was answered with a reset.
fn goes(t: &Through<'_>, from: u16, to: u16) -> (u16, u16, bool) {
    let mut p = segment(from, to, 0x10);
    assert!(translate(&mut p, GW, t));
    let port = |at| crate::nat::u16_at(&p, at).unwrap();
    (port(20), port(22), p[33] & 0x04 != 0)
}

/// The door's port 80 answered by the daemon at 61000, then taken by a program on the wildcard.
fn tables() -> (PortTable, PortTable) {
    let (mut daemons, mut programs) = (PortTable::default(), PortTable::default());
    daemons.add(WEB, 80, 61000);
    programs.add(WEB, 80, 80);
    (daemons, programs)
}

#[test]
fn a_connection_outlives_a_program_taking_the_port() {
    let (daemons, programs) = tables();
    let conns = Arc::new(DoorConns::default());
    let (was, is) = (
        Through {
            table: &daemons,
            conns: &conns,
        },
        Through {
            table: &programs,
            conns: &conns,
        },
    );
    let open = conns.opened(from_web(50001), 80, 61000);
    assert!(open.is_some());
    for t in [&was, &is] {
        assert_eq!(goes(t, 50001, 80), (50001, 61000, false), "to the daemon");
        assert_eq!(goes(t, 61000, 50001), (80, 50001, false), "and back");
    }
    assert_eq!(
        goes(&is, 50002, 80),
        (50002, 80, false),
        "a new one: the program's"
    );
    // Its last packets after both ends closed still pass.
    drop(open);
    assert_eq!(goes(&is, 50001, 80), (50001, 61000, false));
    // The client's port used again is a new connection.
    conns.reopened(WEB, 50001);
    assert_eq!(goes(&is, 50001, 80), (50001, 80, false));
    assert_eq!(
        goes(&is, 61000, 50001),
        (50001, 61000, true),
        "nobody's now"
    );
}

#[test]
fn an_old_connections_end_is_not_a_new_ones() {
    let (_, programs) = tables();
    let conns = Arc::new(DoorConns::default());
    let first = conns.opened(from_web(50001), 80, 61000);
    let second = conns.opened(from_web(50001), 80, 61000);
    drop(first);
    assert!(conns.all().values().all(|o| o.ended.is_none()));
    // Another port of the same client is not this connection.
    let t = Through {
        table: &programs,
        conns: &conns,
    };
    assert_eq!(goes(&t, 50001, 443).2, true, "443 is nobody's");
    drop(second);
}
