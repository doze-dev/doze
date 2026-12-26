//! The connections open through the network daemon's own front door, so that they outlive a change of who holds the
//! machine's ports 80 and 443.
//!
//! A name's port 80 is translated to the daemon's door only while no program holds the port (`table.rs`). When one
//! takes it (doze starts), new connections go to the program at once. Those already open are the daemon's still: sent
//! to the program they would be reset, in the middle of a page or a WebSocket. Nothing else in the translation is kept
//! per connection (`nat.rs`); these are, by address and client port, from accept until a little after the end.

use crate::nat::{Forwards, PortTable};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How long a connection is remembered after it ended: its last packets are still on their way.
const AFTER: Duration = Duration::from_secs(30);

#[derive(Debug)]
struct Open {
    id: usize,
    public: u16,
    private: u16,
    ended: Option<Instant>,
}

/// The open connections, by the address the client asked for and the client's port.
#[derive(Debug, Default)]
pub struct DoorConns {
    /// How many there are: one look per packet while there are none.
    count: AtomicUsize,
    next: AtomicUsize,
    open: Mutex<HashMap<([u8; 4], u16), Open>>,
}

/// One of them, until dropped.
#[derive(Debug)]
pub(crate) struct Opened {
    conns: Arc<DoorConns>,
    key: ([u8; 4], u16),
    id: usize,
}

impl DoorConns {
    fn all(&self) -> MutexGuard<'_, HashMap<([u8; 4], u16), Open>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A connection accepted from `peer`, which the translation shows as the name's address and the client's port, to
    /// `public`, answered on `private`.
    pub(crate) fn opened(
        self: &Arc<Self>,
        peer: SocketAddr,
        public: u16,
        private: u16,
    ) -> Option<Opened> {
        let IpAddr::V4(v) = peer.ip() else {
            return None;
        };
        let (key, id) = (
            (v.octets(), peer.port()),
            self.next.fetch_add(1, Ordering::Relaxed),
        );
        let mut all = self.all();
        all.retain(|_, o| o.ended.is_none_or(|at| at.elapsed() < AFTER));
        all.insert(
            key,
            Open {
                id,
                public,
                private,
                ended: None,
            },
        );
        self.count.store(all.len(), Ordering::Release);
        Some(Opened {
            conns: Arc::clone(self),
            key,
            id,
        })
    }

    /// The client opens a new connection from `client` to `v`: what was known of the last one is over.
    pub fn reopened(&self, v: [u8; 4], client: u16) {
        if self.count.load(Ordering::Acquire) == 0 {
            return;
        }
        let mut all = self.all();
        all.remove(&(v, client));
        self.count.store(all.len(), Ordering::Release);
    }

    fn find(&self, v: [u8; 4], client: u16, is: impl Fn(&Open) -> Option<u16>) -> Option<u16> {
        if self.count.load(Ordering::Acquire) == 0 {
            return None;
        }
        self.all().get(&(v, client)).and_then(is)
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        if let Some(o) = self
            .conns
            .all()
            .get_mut(&self.key)
            .filter(|o| o.id == self.id)
        {
            o.ended = Some(Instant::now());
        }
    }
}

/// The table as the packets of the daemon's own connections see it: those first, then the registry's ports.
#[derive(Debug, Clone, Copy)]
pub struct Through<'a> {
    pub table: &'a PortTable,
    pub conns: &'a DoorConns,
}

impl Forwards for Through<'_> {
    fn private(&self, v: [u8; 4], public: u16) -> Option<u16> {
        self.table.private(v, public)
    }
    fn public(&self, v: [u8; 4], private: u16) -> Option<u16> {
        self.table.public(v, private)
    }
    fn private_for(&self, v: [u8; 4], public: u16, client: u16) -> Option<u16> {
        // Only the front door's own two ports are ever answered by it.
        let its = matches!(public, 80 | 443)
            .then(|| {
                self.conns
                    .find(v, client, |o| (o.public == public).then_some(o.private))
            })
            .flatten();
        its.or_else(|| self.table.private(v, public))
    }
    fn public_for(&self, v: [u8; 4], private: u16, client: u16) -> Option<u16> {
        self.table.public(v, private).or_else(|| {
            self.conns
                .find(v, client, |o| (o.private == private).then_some(o.public))
        })
    }
    fn private_udp(&self, v: [u8; 4], public: u16) -> Option<u16> {
        self.table.private_udp(v, public)
    }
    fn public_udp(&self, v: [u8; 4], private: u16) -> Option<u16> {
        self.table.public_udp(v, private)
    }
    fn has_udp(&self, v: [u8; 4]) -> bool {
        self.table.has_udp(v)
    }
}

#[cfg(test)]
#[path = "door_conns_tests.rs"]
mod tests;
