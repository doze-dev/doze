//! UDP and ICMP errors through the daemon: every case as a row of a table (direction, registration, fragment, checksum,
//! room), a 60,000-byte datagram through fragments and back together, the errors turned round, and the limit on
//! unreachables. The translation keeps no state, so each row is also run twice on fresh copies and must agree, and a
//! packet it wrote is never taken in again (it leaves from the name's address, not the interface's).
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use super::*;
use crate::nat::{PortTable, packet_len, translate, translate_in};

const GW: [u8; 4] = [198, 19, 0, 1];
const DNS: [u8; 4] = [198, 19, 3, 9];
const BARE: [u8; 4] = [198, 19, 3, 10];
const PUBLIC: u16 = 53;
const PRIVATE: u16 = 52001;
const CLIENT: u16 = 49300;

fn table() -> PortTable {
    let mut t = PortTable::default();
    t.add_udp(DNS, PUBLIC, PRIVATE);
    // The same number for TCP goes elsewhere: the protocols never mix.
    t.add(DNS, PUBLIC, 52002);
    t
}

/// The internet checksum, the obvious way.
fn sum16(b: &[u8], mut s: u32) -> u16 {
    for c in b.chunks(2) {
        s += u32::from(c[0]) << 8 | u32::from(*c.get(1).unwrap_or(&0));
    }
    while s >> 16 != 0 {
        s = (s >> 16) + (s & 0xffff);
    }
    !(s as u16)
}

fn pseudo(src: [u8; 4], dst: [u8; 4], len: usize) -> u32 {
    let w = |a: [u8; 4]| {
        u32::from(u16::from_be_bytes([a[0], a[1]])) + u32::from(u16::from_be_bytes([a[2], a[3]]))
    };
    w(src) + w(dst) + 17 + u32::try_from(len).unwrap()
}

/// A whole UDP datagram (header and payload), its checksum right, or zero for "none".
fn datagram(
    src: [u8; 4],
    dst: [u8; 4],
    sport: u16,
    dport: u16,
    payload: &[u8],
    zero: bool,
) -> Vec<u8> {
    let mut u = vec![0u8; 8];
    u[0..2].copy_from_slice(&sport.to_be_bytes());
    u[2..4].copy_from_slice(&dport.to_be_bytes());
    u[4..6].copy_from_slice(&u16::try_from(8 + payload.len()).unwrap().to_be_bytes());
    u.extend_from_slice(payload);
    if !zero {
        let s = sum16(&u, pseudo(src, dst, u.len()));
        u[6..8].copy_from_slice(&(if s == 0 { 0xffff } else { s }).to_be_bytes());
    }
    u
}

/// An IPv4 packet around `body`, with protocol `proto` and the fragment field `frag`.
fn ip(src: [u8; 4], dst: [u8; 4], proto: u8, frag: u16, id: u16, body: &[u8]) -> Vec<u8> {
    let mut p = vec![0u8; 20];
    p[0] = 0x45;
    p[2..4].copy_from_slice(&u16::try_from(20 + body.len()).unwrap().to_be_bytes());
    p[4..6].copy_from_slice(&id.to_be_bytes());
    p[6..8].copy_from_slice(&frag.to_be_bytes());
    p[8] = 64;
    p[9] = proto;
    p[12..16].copy_from_slice(&src);
    p[16..20].copy_from_slice(&dst);
    let s = sum16(&p, 0);
    p[10..12].copy_from_slice(&s.to_be_bytes());
    p.extend_from_slice(body);
    p
}

fn whole(
    src: [u8; 4],
    dst: [u8; 4],
    sport: u16,
    dport: u16,
    payload: &[u8],
    zero: bool,
) -> Vec<u8> {
    ip(
        src,
        dst,
        UDP,
        0,
        7,
        &datagram(src, dst, sport, dport, payload, zero),
    )
}

/// Translates a copy with `room` spare bytes after it; what was written back, if anything.
fn through(p: &[u8], room: usize, t: &PortTable) -> Option<Vec<u8>> {
    let mut buf = p.to_vec();
    buf.resize(p.len() + room, 0);
    let n = p.len();
    translate_in(&mut buf, n, GW, t).then(|| buf[..packet_len(&buf)].to_vec())
}

/// Addresses and ports of a whole datagram, asserting its IP and UDP sums (a zero UDP sum stays zero).
fn read(p: &[u8], zero: bool) -> ([u8; 4], [u8; 4], u16, u16) {
    assert_eq!(sum16(&p[..20], 0), 0, "the IP header's sum");
    let (src, dst) = (addr(p, 12).unwrap(), addr(p, 16).unwrap());
    let u = &p[20..];
    if zero {
        assert_eq!(
            u16_at(u, 6),
            Some(0),
            "a datagram sent without a sum keeps none"
        );
    } else {
        assert_ne!(u16_at(u, 6), Some(0));
        assert_eq!(sum16(u, pseudo(src, dst, u.len())), 0, "the UDP sum");
    }
    (src, dst, u16_at(u, 0).unwrap(), u16_at(u, 2).unwrap())
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Want {
    /// Written back as `V:sport -> G:dport`.
    To(u16, u16),
    /// Answered with an ICMP port unreachable from the address.
    Refused,
    Dropped,
}

/// One row: what it is, the name's address, the datagram's source and destination ports, the room after it in the
/// buffer, and what must come of it.
type Row = (&'static str, [u8; 4], (u16, u16), usize, Want);

#[rustfmt::skip]
const ROWS: [Row; 7] = [
    ("a client to a registered port", DNS, (CLIENT, PUBLIC), 0, Want::To(CLIENT, PRIVATE)),
    ("the service's answer", DNS, (PRIVATE, CLIENT), 0, Want::To(PUBLIC, CLIENT)),
    ("a port nobody registered, with room", DNS, (CLIENT, 9999), 64, Want::Refused),
    ("a port nobody registered, no room", DNS, (CLIENT, 9999), 0, Want::Dropped),
    ("an address with no ports", BARE, (CLIENT, PUBLIC), 64, Want::Refused),
    ("from TCP's private port, over UDP", DNS, (52002, CLIENT), 64, Want::Refused),
    ("to TCP's private port, over UDP", DNS, (CLIENT, 52002), 64, Want::Refused),
];

/// What came of one datagram of a row; asserting it is the same twice and never taken in again.
fn run(row: &Row, zero: bool, payload: &[u8]) -> Want {
    let (what, v, (sport, dport), room, _) = *row;
    let p = whole(GW, v, sport, dport, payload, zero);
    let got = through(&p, room, &table());
    assert_eq!(got, through(&p, room, &table()), "{what}: the same twice");
    let Some(out) = got else {
        return Want::Dropped;
    };
    assert!(
        through(&out, 64, &table()).is_none(),
        "{what}: taken in again"
    );
    if out[9] == ICMP {
        return Want::Refused;
    }
    let (src, dst, s, d) = read(&out, zero);
    assert_eq!((src, dst), (v, GW), "{what}");
    assert_eq!(&out[28..], payload, "{what}: the payload");
    Want::To(s, d)
}

#[test]
fn every_whole_datagram_case() {
    for row in &ROWS {
        for zero in [false, true] {
            for payload in [&b""[..], b"q", b"an ordinary question"] {
                let n = payload.len();
                assert_eq!(
                    run(row, zero, payload),
                    row.4,
                    "{}, zero sum {zero}, {n} bytes",
                    row.0
                );
            }
        }
    }
}

#[test]
fn an_unreachable_quotes_the_datagram_as_sent() {
    let p = whole(GW, DNS, CLIENT, 9999, b"some question", false);
    let out = through(&p, 64, &table()).unwrap();
    assert_eq!(out.len(), 20 + 8 + 20 + 8);
    assert_eq!(sum16(&out[..20], 0), 0);
    assert_eq!(
        (addr(&out, 12).unwrap(), addr(&out, 16).unwrap()),
        (DNS, GW)
    );
    assert_eq!((out[9], out[20], out[21]), (ICMP, 3, 3));
    assert_eq!(sum16(&out[20..], 0), 0, "the ICMP sum");
    assert_eq!(&out[28..], &p[..28], "the IP header and 8 bytes, untouched");
    assert!(is_unreachable(&out));
    assert!(!is_unreachable(&p));
}

/// Cuts a whole packet into fragments of at most `mtu` bytes, offsets in eights, as a stack does.
fn fragments(p: &[u8], mtu: usize) -> Vec<Vec<u8>> {
    let body = &p[20..];
    let step = (mtu - 20) / 8 * 8;
    let (src, dst, id) = (
        addr(p, 12).unwrap(),
        addr(p, 16).unwrap(),
        u16_at(p, 4).unwrap(),
    );
    body.chunks(step)
        .enumerate()
        .map(|(i, c)| {
            let more = (i + 1) * step < body.len();
            let frag = u16::try_from(i * step / 8).unwrap() | if more { MORE_FRAGMENTS } else { 0 };
            ip(src, dst, UDP, frag, id, c)
        })
        .collect()
}

/// What a receiving kernel does: the fragments' bodies in order, as one packet.
fn reassemble(fs: &[Vec<u8>]) -> Vec<u8> {
    let body: Vec<u8> = fs.iter().flat_map(|f| f[20..].to_vec()).collect();
    ip(
        addr(&fs[0], 12).unwrap(),
        addr(&fs[0], 16).unwrap(),
        UDP,
        0,
        7,
        &body,
    )
}

#[test]
fn a_60000_byte_datagram_goes_through_in_fragments_both_ways() {
    let payload: Vec<u8> = (0..60_000u32).map(|i| (i * 31 % 251) as u8).collect();
    for zero in [false, true] {
        let ask = whole(GW, DNS, CLIENT, PUBLIC, &payload, zero);
        let out: Vec<Vec<u8>> = fragments(&ask, 16_384)
            .iter()
            .map(|f| through(f, 0, &table()).expect("a fragment was dropped"))
            .collect();
        assert_eq!(out.len(), 4);
        assert_eq!(read(&reassemble(&out), zero), (DNS, GW, CLIENT, PRIVATE));
        let answer = whole(GW, DNS, PRIVATE, CLIENT, &payload, zero);
        let back: Vec<Vec<u8>> = fragments(&answer, 16_384)
            .iter()
            .map(|f| through(f, 0, &table()).unwrap())
            .collect();
        let whole_back = reassemble(&back);
        assert_eq!(read(&whole_back, zero), (DNS, GW, PUBLIC, CLIENT));
        assert_eq!(&whole_back[28..], &payload[..]);
    }
}

#[test]
fn a_later_fragment_is_translated_only_for_an_address_with_udp() {
    let later = ip(GW, DNS, UDP, 100, 9, b"middle of a datagram");
    let out = through(&later, 0, &table()).unwrap();
    assert_eq!(
        (addr(&out, 12).unwrap(), addr(&out, 16).unwrap()),
        (DNS, GW)
    );
    assert_eq!(sum16(&out[..20], 0), 0);
    assert_eq!(&out[20..], b"middle of a datagram");
    assert!(through(&ip(GW, BARE, UDP, 100, 9, b"x"), 0, &table()).is_none());
    // A fragment of TCP is still dropped: nothing local sends one.
    assert!(through(&ip(GW, DNS, TCP, 100, 9, &[0; 20]), 0, &table()).is_none());
}

#[test]
fn the_first_fragments_sum_is_adjusted_to_what_a_whole_sum_would_be() {
    // A first fragment's sum covers bytes the daemon never sees, so only the port's part may move: the adjusted
    // sum must equal the sum worked out whole over the changed datagram, whatever the ports and payload.
    for (from, to) in [
        (53u16, 52001u16),
        (0, 0xffff),
        (0xfffe, 1),
        (7, 7),
        (49300, 53),
    ] {
        for payload in [&b""[..], b"a", b"some longer payload of odd length"] {
            let before = datagram(GW, DNS, CLIENT, from, payload, false);
            let after = datagram(DNS, GW, CLIENT, to, payload, false);
            let sum = u16_at(&before, 6).unwrap();
            assert_eq!(
                nonzero(adjust(sum, from, to)),
                u16_at(&after, 6).unwrap(),
                "{from} -> {to}"
            );
        }
    }
}

/// ICMP errors this machine sends a name's address: turned round, the quoted packet put back as its sender wrote it.
#[test]
fn errors_are_turned_round_for_both_protocols() {
    let mut t = table();
    t.add(DNS, 5432, 51000);
    for (proto, quoted_sport, quoted_dport, want_sport, want_dport) in [
        (UDP, CLIENT, PRIVATE, CLIENT, PUBLIC), // the service's port was closed
        (UDP, PUBLIC, CLIENT, PRIVATE, CLIENT), // the client was gone
        (TCP, CLIENT, 51000, CLIENT, 5432),
        (TCP, 5432, CLIENT, 51000, CLIENT),
    ] {
        // What this machine received, as the daemon wrote it: from the name to the interface.
        let mut quoted = vec![0u8; 8];
        quoted[0..2].copy_from_slice(&quoted_sport.to_be_bytes());
        quoted[2..4].copy_from_slice(&quoted_dport.to_be_bytes());
        let inner = ip(DNS, GW, proto, 0, 3, &quoted);
        let mut icmp = vec![3u8, 3, 0, 0, 0, 0, 0, 0];
        icmp.extend_from_slice(&inner);
        let s = sum16(&icmp, 0);
        icmp[2..4].copy_from_slice(&s.to_be_bytes());
        let err = ip(GW, DNS, ICMP, 0, 4, &icmp);
        let out = through(&err, 0, &t).unwrap_or_else(|| panic!("{proto} {quoted_sport} dropped"));
        assert_eq!(
            (addr(&out, 12).unwrap(), addr(&out, 16).unwrap()),
            (DNS, GW)
        );
        assert_eq!(sum16(&out[20..], 0), 0, "the ICMP sum");
        let q = &out[28..];
        assert_eq!(
            (addr(q, 12).unwrap(), addr(q, 16).unwrap()),
            (GW, DNS),
            "the quoted addresses"
        );
        assert_eq!(sum16(&q[..20], 0), 0, "the quoted header's sum still holds");
        assert_eq!(
            (u16_at(q, 20).unwrap(), u16_at(q, 22).unwrap()),
            (want_sport, want_dport)
        );
    }
    // An error about nothing the daemon translated is dropped.
    let inner = ip(DNS, GW, UDP, 0, 3, &[0, 1, 0, 2, 0, 0, 0, 0]);
    let mut icmp = vec![3u8, 3, 0, 0, 0, 0, 0, 0];
    icmp.extend_from_slice(&inner);
    assert!(through(&ip(GW, DNS, ICMP, 0, 4, &icmp), 0, &t).is_none());
}

#[test]
fn unreachables_are_limited_to_a_hundred_a_second() {
    let mut u = Unreachables::default();
    let t0 = std::time::Instant::now();
    assert_eq!((0..150).filter(|_| u.allow(t0)).count(), 100);
    assert!(!u.allow(t0 + Duration::from_millis(999)));
    assert!(u.allow(t0 + Duration::from_secs(1)));
}

#[test]
fn translate_without_room_never_answers_with_more_than_it_was_given() {
    let mut p = whole(GW, DNS, CLIENT, 9999, b"", false);
    assert!(
        !translate(&mut p, GW, &table()),
        "no room for the quote: dropped"
    );
}
