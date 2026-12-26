//! The translation the macOS daemon does to each packet (N4; the daemon itself needs root).
//!
//! A client connects to a service's address V on its public port: `db.shop.doze` is 198.19.3.7, port 5432. V is
//! routed to the daemon's interface, so the kernel hands the daemon the packet, from the interface's own address G:
//! `G:sport -> V:5432`. The service really listens on G, on a private port it registered. The daemon rewrites the
//! packet as though V had sent it to that port and writes it back, which delivers it: `V:sport -> G:private`. The
//! service answers V, which comes to the daemon again and is turned round the same way. So the client talks to
//! V:5432 and the service to a peer called V, and both ends are the kernel's own TCP. Nothing is kept per
//! connection: a packet is translated from the registered ports alone, so a daemon that restarts picks up where it
//! was (but for the connections the daemon answers itself, which end with it: `door_conns.rs`). A port nobody registered gets a reset at once (a closed port's answer, not a hang); a ping is answered.
//!
//! UDP goes the same way, and so do the ICMP errors about either protocol (`nat_udp.rs`).

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

pub(crate) const ICMP: u8 = 1;
pub(crate) const TCP: u8 = 6;
pub(crate) const UDP: u8 = 17;
const FIN: u8 = 0x01;
const SYN: u8 = 0x02;
const RST: u8 = 0x04;
const ACK: u8 = 0x10;

/// Every address's registered ports.
pub trait Forwards {
    /// The private port address `v`'s public port is served on.
    fn private(&self, v: [u8; 4], public: u16) -> Option<u16>;
    /// The public port one of `v`'s private ports stands for.
    fn public(&self, v: [u8; 4], private: u16) -> Option<u16>;
    /// [`Forwards::private`] for a connection from the client port `client`: one that is open may be answered
    /// elsewhere than a new one would be (`door_conns.rs`).
    fn private_for(&self, v: [u8; 4], public: u16, _client: u16) -> Option<u16> {
        self.private(v, public)
    }
    /// [`Forwards::public`] for the answer to the client port `client`.
    fn public_for(&self, v: [u8; 4], private: u16, _client: u16) -> Option<u16> {
        self.public(v, private)
    }
    /// [`Forwards::private`] for a UDP port.
    fn private_udp(&self, _v: [u8; 4], _public: u16) -> Option<u16> {
        None
    }
    /// [`Forwards::public`] for a UDP port.
    fn public_udp(&self, _v: [u8; 4], _private: u16) -> Option<u16> {
        None
    }
    /// Whether `v` has any UDP port: a later fragment, which carries no port, is translated for such an address.
    fn has_udp(&self, _v: [u8; 4]) -> bool {
        false
    }
}

/// The ports as the registry has them: one map each way, keyed by address and port together.
///
/// Every packet is looked up here once or twice, so the keys are hashed by [`KeyHash`] (one multiply) rather than by
/// the standard SipHash, which guards a map against keys an attacker picks: these come from the registry, and a
/// packet only chooses which of them to look up.
#[derive(Debug, Default, Clone)]
pub struct PortTable {
    to_private: HashMap<u64, u16, BuildHasherDefault<KeyHash>>,
    to_public: HashMap<u64, u16, BuildHasherDefault<KeyHash>>,
    /// The process each address's ports are registered by, so a new connection can be checked against a service
    /// that died without writing (`TableCache::check_connection`).
    owners: HashMap<u64, u32, BuildHasherDefault<KeyHash>>,
    /// Addresses with a UDP port, for later fragments.
    udp_hosts: HashMap<u64, (), BuildHasherDefault<KeyHash>>,
}

/// An address and port, and the protocol in bits 48 to 55 (0 for TCP, as every key was before UDP).
fn key(v: [u8; 4], port: u16) -> u64 {
    u64::from(u32::from_be_bytes(v)) << 16 | u64::from(port)
}

fn udp_key(v: [u8; 4], port: u16) -> u64 {
    u64::from(UDP) << 48 | key(v, port)
}

impl PortTable {
    /// Adds `public -> private` for address `v`.
    pub fn add(&mut self, v: [u8; 4], public: u16, private: u16) {
        self.to_private.insert(key(v, public), private);
        self.to_public.insert(key(v, private), public);
    }

    /// Adds UDP `public -> private` for address `v`.
    pub fn add_udp(&mut self, v: [u8; 4], public: u16, private: u16) {
        self.to_private.insert(udp_key(v, public), private);
        self.to_public.insert(udp_key(v, private), public);
        self.udp_hosts.insert(u64::from(u32::from_be_bytes(v)), ());
    }

    /// Records that `pid` registered address `v`'s ports.
    pub fn set_owner(&mut self, v: [u8; 4], pid: u32) {
        self.owners.insert(u64::from(u32::from_be_bytes(v)), pid);
    }

    /// The process that registered address `v`'s ports, if it has any.
    pub fn owner(&self, v: [u8; 4]) -> Option<u32> {
        self.owners.get(&u64::from(u32::from_be_bytes(v))).copied()
    }

    /// How many public ports it holds.
    pub fn len(&self) -> usize {
        self.to_private.len()
    }

    /// Whether it holds none.
    pub fn is_empty(&self) -> bool {
        self.to_private.is_empty()
    }
}

impl Forwards for PortTable {
    fn private(&self, v: [u8; 4], public: u16) -> Option<u16> {
        self.to_private.get(&key(v, public)).copied()
    }
    fn public(&self, v: [u8; 4], private: u16) -> Option<u16> {
        self.to_public.get(&key(v, private)).copied()
    }
    fn private_udp(&self, v: [u8; 4], public: u16) -> Option<u16> {
        self.to_private.get(&udp_key(v, public)).copied()
    }
    fn public_udp(&self, v: [u8; 4], private: u16) -> Option<u16> {
        self.to_public.get(&udp_key(v, private)).copied()
    }
    fn has_udp(&self, v: [u8; 4]) -> bool {
        self.udp_hosts
            .contains_key(&u64::from(u32::from_be_bytes(v)))
    }
}

/// The table's hash: a 48-bit key times an odd constant (Fibonacci hashing), its high bits folded down.
#[derive(Debug, Default, Clone, Copy)]
pub struct KeyHash(u64);

impl Hasher for KeyHash {
    fn finish(&self) -> u64 {
        let h = self.0.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        h ^ (h >> 32)
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0 << 8 | u64::from(*b)).rotate_left(5);
        }
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = n;
    }
}

pub(crate) fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*b.get(at)?, *b.get(at + 1)?]))
}

pub(crate) fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

pub(crate) fn put(b: &mut [u8], at: usize, bytes: &[u8]) -> Option<()> {
    b.get_mut(at..at + bytes.len())?.copy_from_slice(bytes);
    Some(())
}

pub(crate) fn addr(b: &[u8], at: usize) -> Option<[u8; 4]> {
    b.get(at..at + 4)?.try_into().ok()
}

/// Rewrites one IPv4 packet read from the interface, in place; whether it should be written back. `gw` is the
/// interface's address.
///
/// Both checksums are worked out whole on every packet, never adjusted for the changed port (RFC 1624): adjusting
/// is only right if the sum arrived complete, and a stack that leaves it to the hardware may hand over a partial one
/// for some packets and not others (large segments, say), which no sample of earlier packets can rule out. A
/// whole sum is right whatever arrived, and it is not where a packet's time goes (`benches/translate.rs`: the `recv`
/// and `send` around it are).
pub fn translate(p: &mut [u8], gw: [u8; 4], f: &dyn Forwards) -> bool {
    let n = p.len();
    translate_in(p, n, gw, f)
}

/// [`translate`] for the packet in `buf[..n]`, with the rest of `buf` as room for an answer longer than the packet:
/// an ICMP port unreachable quotes a datagram's header and can be longer than a short datagram. Without the room the
/// datagram is dropped unanswered.
// fuzz:parser fuzz_packet
pub fn translate_in(buf: &mut [u8], n: usize, gw: [u8; 4], f: &dyn Forwards) -> bool {
    translate_inner(buf, n, gw, f).unwrap_or(false)
}

/// An IPv4 packet's header length, total length and fragment field, if it is a whole IPv4 packet from the interface's
/// address `gw` to another (the only packets the daemon handles).
pub(crate) fn header(p: &[u8], gw: [u8; 4]) -> Option<(usize, usize, u16)> {
    let first = *p.first()?;
    let ihl = usize::from(first & 0x0f) * 4;
    let total = usize::from(u16_at(p, 2)?);
    let whole = first >> 4 == 4 && p.len() >= 20 && ihl >= 20 && total >= ihl && total <= p.len();
    let (src, dst) = (addr(p, 12)?, addr(p, 16)?);
    (whole && src == gw && dst != gw).then_some((ihl, total, u16_at(p, 6)? & 0x3fff))
}

fn translate_inner(buf: &mut [u8], n: usize, gw: [u8; 4], f: &dyn Forwards) -> Option<bool> {
    let Some((ihl, total, frag)) = header(buf.get(..n)?, gw) else {
        return Some(false);
    };
    if *buf.get(9)? == UDP {
        return crate::nat_udp::udp(buf, n, (ihl, total, frag), f);
    }
    if frag != 0 {
        return Some(false); // a fragment of TCP or ICMP: nothing local sends one over this interface
    }
    let p = buf.get_mut(..n)?;
    let (src, dst) = (addr(p, 12)?, addr(p, 16)?);
    match *p.get(9)? {
        ICMP => {
            let body = p.get_mut(ihl..total)?;
            if body.first().is_some_and(|t| crate::nat_udp::is_error(*t)) {
                return crate::nat_udp::icmp_error(p, ihl, total, f);
            }
            if body.len() < 8 || *body.first()? != 8 {
                return Some(false); // echo requests, and the errors above
            }
            put(body, 0, &[0])?;
            put(body, 2, &[0, 0])?;
            let sum = checksum(body, 0);
            put(body, 2, &sum.to_be_bytes())?;
            set_addrs(p, ihl, dst, src)?;
            Some(true)
        }
        TCP => {
            let body = p.get(ihl..total)?;
            if body.len() < 20 {
                return Some(false);
            }
            let (sport, dport) = (u16_at(body, 0)?, u16_at(body, 2)?);
            // The service's answer is looked for first: its source port is one it listens on at this address, which
            // the kernel never gives a client, so the two cannot be confused.
            if let Some(public) = f.public_for(dst, sport, dport) {
                put(p, ihl, &public.to_be_bytes())?;
            } else if let Some(private) = f.private_for(dst, dport, sport) {
                put(p, ihl + 2, &private.to_be_bytes())?;
            } else {
                return refuse(p, ihl, total);
            }
            set_addrs(p, ihl, dst, src)?;
            tcp_checksum(p, ihl, total)?;
            Some(true)
        }
        _ => Some(false),
    }
}

/// Turns a TCP packet for a port nothing registered into the reset that answers it (never a reset for a reset).
fn refuse(p: &mut [u8], ihl: usize, total: usize) -> Option<bool> {
    let body = p.get(ihl..total)?;
    let flags = *body.get(13)?;
    if flags & RST != 0 {
        return Some(false);
    }
    let (src, dst) = (addr(p, 12)?, addr(p, 16)?);
    let (sport, dport) = (u16_at(body, 0)?, u16_at(body, 2)?);
    let (seq, ack) = (u32_at(body, 4)?, u32_at(body, 8)?);
    let data_off = usize::from(*body.get(12)? >> 4) * 4;
    let mut seglen = u32::try_from(body.len().saturating_sub(data_off)).ok()?;
    seglen += u32::from(flags & SYN != 0) + u32::from(flags & FIN != 0);
    // A bare 20-byte TCP header on a 20-byte IP header.
    put(p, 0, &[0x45])?;
    put(p, 2, &40u16.to_be_bytes())?;
    put(p, 6, &[0, 0])?;
    put(p, 8, &[64])?;
    put(p, 20, &dport.to_be_bytes())?;
    put(p, 22, &sport.to_be_bytes())?;
    if flags & ACK != 0 {
        put(p, 24, &ack.to_be_bytes())?;
        put(p, 28, &0u32.to_be_bytes())?;
        put(p, 33, &[RST])?;
    } else {
        put(p, 24, &0u32.to_be_bytes())?;
        put(p, 28, &seq.wrapping_add(seglen).to_be_bytes())?;
        put(p, 33, &[RST | ACK])?;
    }
    put(p, 32, &[5 << 4])?;
    put(p, 34, &[0, 0])?; // window
    put(p, 38, &[0, 0])?; // urgent
    set_addrs(p, 20, dst, src)?;
    tcp_checksum(p, 20, 40)?;
    Some(true)
}

/// The length of the packet `translate` left in `p`.
pub fn packet_len(p: &[u8]) -> usize {
    u16_at(p, 2).map_or(0, usize::from)
}

pub(crate) fn set_addrs(p: &mut [u8], ihl: usize, src: [u8; 4], dst: [u8; 4]) -> Option<()> {
    put(p, 12, &src)?;
    put(p, 16, &dst)?;
    put(p, 10, &[0, 0])?;
    let sum = checksum(p.get(..ihl)?, 0);
    put(p, 10, &sum.to_be_bytes())
}

/// The TCP checksum, worked out whole rather than adjusted: a packet from this machine's own stack can arrive with
/// it left for the hardware to fill in.
fn tcp_checksum(p: &mut [u8], ihl: usize, total: usize) -> Option<()> {
    put(p, ihl + 16, &[0, 0])?;
    let sum = checksum(p.get(ihl..total)?, pseudo_header(p, ihl, total, TCP)?);
    put(p, ihl + 16, &sum.to_be_bytes())
}

/// The pseudo-header sum of TCP and UDP: both addresses, the protocol and the segment's length.
pub(crate) fn pseudo_header(p: &[u8], ihl: usize, total: usize, proto: u8) -> Option<u32> {
    let words = [
        u16_at(p, 12)?,
        u16_at(p, 14)?,
        u16_at(p, 16)?,
        u16_at(p, 18)?,
    ];
    let len = u32::try_from(total.checked_sub(ihl)?).ok()?;
    Some(words.iter().map(|w| u32::from(*w)).sum::<u32>() + u32::from(proto) + len)
}

/// The internet checksum of `b`, continued from `sum`. Eight bytes at a time, as two 32-bit words: a sum of 32-bit
/// words folds to the same 16-bit one's complement sum (2^16 is 1 modulo 0xffff), with a quarter of the additions.
pub(crate) fn checksum(b: &[u8], sum: u32) -> u16 {
    let mut s = u64::from(sum);
    let (eights, rest) = b.as_chunks::<8>();
    for e in eights {
        let v = u64::from_be_bytes(*e);
        s += (v >> 32) + (v & 0xffff_ffff);
    }
    let (pairs, rest) = rest.as_chunks::<2>();
    for pair in pairs {
        s += u64::from(u16::from_be_bytes(*pair));
    }
    if let Some(last) = rest.first() {
        s += u64::from(*last) << 8;
    }
    while s >> 16 != 0 {
        s = (s >> 16) + (s & 0xffff);
    }
    !u16::try_from(s).unwrap_or(0)
}

#[cfg(test)]
#[path = "nat_tests.rs"]
mod tests;
