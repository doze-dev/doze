//! UDP through the macOS daemon, and the ICMP errors about TCP and UDP (docs/port/names/reachability.md, "netd:
//! stateless UDP translation").
//!
//! A datagram is turned round as a TCP segment is (`nat.rs`): `G:sport -> V:public` becomes `V:sport -> G:private`,
//! the answer `G:private -> V:sport` becomes `V:public -> G:sport`, looked up by address, port and protocol, the
//! service's side first. Nothing is kept per flow.
//!
//! - **Checksums.** A zero UDP checksum means "none" and stays zero. Otherwise a whole datagram's sum is worked out
//!   whole, for the reason `nat.rs` gives for TCP, and a result of zero is sent as 0xffff (RFC 768).
//! - **Fragments.** The Mac's own stack fragments a datagram larger than the tunnel's MTU before the daemon sees it. A
//!   later fragment carries no ports: it is translated by its addresses alone (the same for every fragment of a flow),
//!   when its address has any UDP port. The first carries the header; its sum covers the whole datagram, so it is
//!   adjusted for the port (RFC 1624), which is right here because a stack must finish that sum in software before it
//!   fragments. The receiving kernel reassembles.
//! - **A port nobody registered** gets an ICMP port unreachable from the name's address, quoting the datagram's IP
//!   header and first 8 bytes, as 127.0.0.1 answers: a connected socket fails at once instead of waiting. The daemon
//!   sends at most [`UNREACHABLE_PER_SECOND`] of them ([`Unreachables`]), as kernels do.
//! - **An ICMP error from this machine** about a translated packet (the service's port closed, a client gone) has its
//!   outer addresses swapped and the quoted packet put back as its sender wrote it, so the sender's kernel matches it to
//!   its socket. The quoted transport checksum is left as it is (RFC 5508's practice); the quoted IP header's sum is
//!   unchanged by swapping its two addresses; the ICMP sum is worked out whole.

use crate::nat::{Forwards, ICMP, TCP, UDP, addr, checksum, pseudo_header, put, set_addrs, u16_at};
use std::time::{Duration, Instant};

const MORE_FRAGMENTS: u16 = 0x2000;
const OFFSET: u16 = 0x1fff;
const UNREACHABLE: u8 = 3;
const PORT_UNREACHABLE: u8 = 3;
const TIME_EXCEEDED: u8 = 11;
const PARAMETER_PROBLEM: u8 = 12;

/// How many port unreachables the daemon sends a second, at most.
pub const UNREACHABLE_PER_SECOND: u32 = 100;

/// Whether an ICMP type is an error that quotes the packet it is about.
pub(crate) fn is_error(ty: u8) -> bool {
    matches!(ty, UNREACHABLE | TIME_EXCEEDED | PARAMETER_PROBLEM)
}

/// Translates the UDP datagram (or fragment) in `buf[..n]`, whose header `nat::header` read as `head` (header
/// length, total length, fragment field); whether to write back what is now in `buf`.
pub(crate) fn udp(
    buf: &mut [u8],
    n: usize,
    head: (usize, usize, u16),
    f: &dyn Forwards,
) -> Option<bool> {
    let (ihl, total, frag) = head;
    let p = buf.get_mut(..n)?;
    let (src, dst) = (addr(p, 12)?, addr(p, 16)?);
    if frag & OFFSET != 0 {
        if !f.has_udp(dst) {
            return Some(false);
        }
        set_addrs(p, ihl, dst, src)?;
        return Some(true);
    }
    let body = p.get(ihl..total)?;
    if body.len() < 8 {
        return Some(false);
    }
    let (sport, dport, sum) = (u16_at(body, 0)?, u16_at(body, 2)?, u16_at(body, 6)?);
    // The service's answer first: its source port is one it listens on, which a client is never given.
    let (at, from, to) = if let Some(public) = f.public_udp(dst, sport) {
        (0, sport, public)
    } else if let Some(private) = f.private_udp(dst, dport) {
        (2, dport, private)
    } else {
        return refuse(buf, n, ihl, total);
    };
    put(p, ihl + at, &to.to_be_bytes())?;
    set_addrs(p, ihl, dst, src)?;
    if sum == 0 {
        return Some(true);
    }
    let sum = if frag & MORE_FRAGMENTS != 0 {
        adjust(sum, from, to)
    } else {
        put(p, ihl + 6, &[0, 0])?;
        checksum(p.get(ihl..total)?, pseudo_header(p, ihl, total, UDP)?)
    };
    put(p, ihl + 6, &nonzero(sum).to_be_bytes())?;
    Some(true)
}

/// A UDP sum of zero means "none": a sum that works out to zero is sent as its other form, 0xffff.
fn nonzero(sum: u16) -> u16 {
    if sum == 0 { 0xffff } else { sum }
}

/// RFC 1624, equation 3: `sum` after one 16-bit word of what it covers changed from `from` to `to`.
pub(crate) fn adjust(sum: u16, from: u16, to: u16) -> u16 {
    let mut s = u32::from(!sum) + u32::from(!from) + u32::from(to);
    while s >> 16 != 0 {
        s = (s >> 16) + (s & 0xffff);
    }
    !u16::try_from(s).unwrap_or(0)
}

/// Turns the datagram in `buf[..n]`, to a port nobody registered, into the ICMP port unreachable that answers it, if
/// `buf` has room for it: from the name's address to the sender, quoting the datagram's IP header and 8 bytes.
fn refuse(buf: &mut [u8], n: usize, ihl: usize, total: usize) -> Option<bool> {
    let quoted = ihl + 8;
    let len = 28 + quoted;
    if total < quoted || buf.len() < len || n < quoted {
        return Some(false);
    }
    let (src, dst) = (addr(buf, 12)?, addr(buf, 16)?);
    buf.copy_within(0..quoted, 28);
    put(buf, 0, &[0x45, 0])?;
    put(buf, 2, &u16::try_from(len).ok()?.to_be_bytes())?;
    put(buf, 4, &[0, 0, 0, 0, 64, ICMP])?;
    put(buf, 20, &[UNREACHABLE, PORT_UNREACHABLE, 0, 0, 0, 0, 0, 0])?;
    let sum = checksum(buf.get(20..len)?, 0);
    put(buf, 22, &sum.to_be_bytes())?;
    set_addrs(buf, 20, dst, src)?;
    Some(true)
}

/// An ICMP error (`p[ihl..total]`) this machine sent the name's address about a packet the daemon translated: turned
/// round, with the quoted packet as its sender wrote it.
pub(crate) fn icmp_error(p: &mut [u8], ihl: usize, total: usize, f: &dyn Forwards) -> Option<bool> {
    let (src, dst) = (addr(p, 12)?, addr(p, 16)?);
    let body = p.get_mut(ihl..total)?;
    let q = body.get_mut(8..)?;
    let qihl = usize::from(*q.first()? & 0x0f) * 4;
    if q.len() < qihl + 4 || qihl < 20 || addr(q, 12)? != dst || addr(q, 16)? != src {
        return Some(false);
    }
    let (qsport, qdport) = (u16_at(q, qihl)?, u16_at(q, qihl + 2)?);
    let udp = match *q.get(9)? {
        TCP => false,
        UDP => true,
        _ => return Some(false),
    };
    let public = |port| {
        if udp {
            f.public_udp(dst, port)
        } else {
            f.public(dst, port)
        }
    };
    let private = |port| {
        if udp {
            f.private_udp(dst, port)
        } else {
            f.private(dst, port)
        }
    };
    // Quoted `V:sport -> G:private` (a client's packet the service's side refused) is put back as the client wrote it,
    // `G:sport -> V:public`; quoted `V:public -> G:sport` (the service's answer to a client gone) as the service wrote
    // it, `G:private -> V:sport`.
    if let Some(port) = public(qdport) {
        put(q, qihl + 2, &port.to_be_bytes())?;
    } else if let Some(port) = private(qsport) {
        put(q, qihl, &port.to_be_bytes())?;
    } else {
        return Some(false);
    }
    put(q, 12, &src)?;
    put(q, 16, &dst)?;
    put(body, 2, &[0, 0])?;
    let sum = checksum(body, 0);
    put(body, 2, &sum.to_be_bytes())?;
    set_addrs(p, ihl, dst, src)?;
    Some(true)
}

/// Whether the packet `translate` left in `p` is an ICMP port unreachable: what [`Unreachables`] counts.
pub fn is_unreachable(p: &[u8]) -> bool {
    let ihl = p.first().map_or(0, |b| usize::from(b & 0x0f) * 4);
    p.get(9) == Some(&ICMP)
        && p.get(ihl) == Some(&UNREACHABLE)
        && p.get(ihl + 1) == Some(&PORT_UNREACHABLE)
}

/// The daemon's limit on port unreachables: [`UNREACHABLE_PER_SECOND`] in each second, counted from the first.
#[derive(Debug, Clone, Copy, Default)]
pub struct Unreachables {
    since: Option<Instant>,
    sent: u32,
}

impl Unreachables {
    /// Whether one more may be sent at `now`, counting it if so.
    pub fn allow(&mut self, now: Instant) -> bool {
        let fresh = self
            .since
            .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(1));
        if fresh {
            self.since = Some(now);
            self.sent = 0;
        }
        if self.sent >= UNREACHABLE_PER_SECOND {
            return false;
        }
        self.sent += 1;
        true
    }
}

#[cfg(test)]
#[path = "nat_udp_tests.rs"]
mod tests;
