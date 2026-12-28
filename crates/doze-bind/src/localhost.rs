//! `::1` beside 127.0.0.1. A client that is given `localhost` tries the one or the other first (Node, curl and kcat the
//! IPv6 one), so whoever listens at 127.0.0.1 alone leaves the other to any program: a client then reaches that program
//! at the very port that doze says is its own. Whoever has a port here has it at both.
//!
//! | `::1` at that port            | What is done                                                    |
//! |-------------------------------|-----------------------------------------------------------------|
//! | free                          | listened at too                                                 |
//! | another program's             | an error with that address, as for 127.0.0.1                    |
//! | not there (IPv6 switched off) | nothing: `localhost` is 127.0.0.1 alone on such a machine       |

use std::io::{Error, ErrorKind};
use std::net::{Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6, TcpListener, UdpSocket};

/// How often a port that the system chose is given back for another, because `::1` has it taken.
const TRIES: u8 = 16;

/// The address `localhost` is beside [`crate::LOOPBACK`], at `port`.
#[must_use]
pub fn beside(port: u16) -> SocketAddr {
    SocketAddrV6::new(Ipv6Addr::LOCALHOST, port, 0, 0).into()
}

/// `bound`, or none where this machine has no such address. Only a port that somebody has is in the way: `::1` is an
/// addition, and a reason of the system's not to give it stops nothing.
fn there<T>(bound: Result<T, Error>) -> Result<Option<T>, Error> {
    match bound {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == ErrorKind::AddrInUse => Err(e),
        Err(_) => Ok(None),
    }
}

/// A listener at `port` of `::1`; none where there is no IPv6.
///
/// # Errors
/// Another program has it.
pub fn tcp(port: u16) -> Result<Option<TcpListener>, Error> {
    there(TcpListener::bind(beside(port)))
}

/// The same for UDP.
///
/// # Errors
/// Another program has it.
pub fn udp(port: u16) -> Result<Option<UdpSocket>, Error> {
    there(UdpSocket::bind(beside(port)))
}

/// Why a port cannot be had, and at which address.
pub(crate) type Taken = (Error, SocketAddr);

/// Listeners at `at`, an address of 127.0.0.1, and beside it. With port 0 both have the port the system chose.
pub(crate) fn both(at: SocketAddrV4) -> Result<(TcpListener, Option<TcpListener>), Taken> {
    let mut tries = 0;
    loop {
        let first = TcpListener::bind(at).map_err(|e| (e, at.into()))?;
        let port = first.local_addr().map_err(|e| (e, at.into()))?.port();
        match tcp(port) {
            Ok(second) => return Ok((first, second)),
            Err(_) if at.port() == 0 && tries < TRIES => tries += 1,
            Err(e) => return Err((e, beside(port))),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Whether this machine has `::1`; one without has nothing to check.
    fn has_six() -> bool {
        TcpListener::bind(beside(0)).is_ok()
    }

    #[test]
    fn only_a_port_that_somebody_has_is_in_the_way() {
        for (kind, stops) in [
            (ErrorKind::AddrInUse, true),
            (ErrorKind::AddrNotAvailable, false),
            (ErrorKind::Unsupported, false),
            (ErrorKind::PermissionDenied, false),
            (ErrorKind::Other, false),
        ] {
            assert_eq!(there::<()>(Err(kind.into())).is_err(), stops, "{kind:?}");
        }
        assert_eq!(there(Ok(1)).unwrap(), Some(1));
    }

    #[test]
    fn a_port_of_the_systems_is_the_same_at_both() {
        let (a, b) = both(SocketAddrV4::new(crate::LOOPBACK, 0)).unwrap();
        assert_eq!(b.is_some(), has_six());
        let port = a.local_addr().unwrap().port();
        assert!(b.is_none_or(|b| b.local_addr().unwrap() == beside(port)));
    }

    #[test]
    fn a_port_somebody_has_at_the_other_is_refused_with_that_address() {
        if !has_six() {
            return;
        }
        let held = TcpListener::bind(beside(0)).unwrap();
        let port = held.local_addr().unwrap().port();
        let (e, at) = both(SocketAddrV4::new(crate::LOOPBACK, port)).unwrap_err();
        // Another test may have it at 127.0.0.1 in that moment, which is the same answer at the other address.
        assert_eq!(e.kind(), ErrorKind::AddrInUse);
        assert_eq!(at.port(), port);
    }
}
