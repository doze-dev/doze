//! How a service listens on its name.
//!
//! On Linux and Windows a name's address is local and the service binds it. On macOS it is not (see `pool.rs`): the
//! service listens on a private port of the daemon's interface and registers which public port that stands for, and
//! the daemon translates (`nat.rs`). [`Lease::listen`] hides the difference and is the one call doze, doze-aws and
//! doze-kafka all make, so a service is reached at `<name>:<port>` without any of them knowing which system it is on.

use crate::ports::write_ports;
use crate::{Error, Lease, Registry, in_zone};
use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, UdpSocket};

impl Lease {
    /// Whether this name's address is one the daemon translates rather than one that can be bound.
    pub fn translated(&self) -> bool {
        self.reg.net.virtual_ && self.reg.net.in_pool(self.ip)
    }

    /// Where a process should listen to serve one of this name's ports, for a server this program starts but does
    /// not run in-process: pick a free port here, have the server listen on it, and [`Lease::forward`] the public port
    /// to it. Where the address is bound directly it is the name's own, and the server can simply take the public
    /// port.
    pub fn bind_addr(&self) -> Ipv4Addr {
        if self.translated() {
            self.reg.net.gateway()
        } else {
            self.ip
        }
    }

    /// Registers that this name's `public` port is served on `private`, at [`Lease::bind_addr`], replacing whatever
    /// it was forwarded to. Nothing to do where the address is bound directly.
    pub fn forward(&self, public: u16, private: u16) -> Result<(), Error> {
        if !self.translated() {
            return Ok(());
        }
        self.set_port(public, Some(private), false)
    }

    /// [`Lease::forward`] for a UDP port: registered as `"<public>/udp"`, which a network daemon from before UDP skips.
    pub fn forward_udp(&self, public: u16, private: u16) -> Result<(), Error> {
        if !self.translated() {
            return Ok(());
        }
        self.set_port(public, Some(private), true)
    }

    /// Drops a port registered with [`Lease::forward`].
    pub fn unforward(&self, public: u16) -> Result<(), Error> {
        if !self.translated() {
            return Ok(());
        }
        self.set_port(public, None, false)
    }

    /// Drops a port registered with [`Lease::forward_udp`].
    pub fn unforward_udp(&self, public: u16) -> Result<(), Error> {
        if !self.translated() {
            return Ok(());
        }
        self.set_port(public, None, true)
    }

    /// A UDP socket for one of this name's ports, as [`Lease::listen`] is for TCP: clients send to the name's address
    /// on `port`; dropping it unregisters the port. TCP and UDP on one port number are two calls and two sockets.
    pub fn listen_udp(&self, port: u16) -> Result<UdpListener, Error> {
        let public = SocketAddr::V4(SocketAddrV4::new(self.ip, port));
        if !self.translated() {
            let socket = UdpSocket::bind(public)?;
            return Ok(UdpListener {
                socket,
                addr: public,
                forwarding: None,
            });
        }
        let socket = UdpSocket::bind((self.reg.net.gateway(), 0)).map_err(|why| {
            let host = self.name.host.clone();
            Error::NetworkDown { host, why }
        })?;
        let private = socket.local_addr()?.port();
        self.forward_udp(port, private)?;
        let forwarding = Some(Forwarding {
            lease: self.clone(),
            port,
            udp: true,
        });
        Ok(UdpListener {
            socket,
            addr: public,
            forwarding,
        })
    }

    /// A TCP listener for one of this name's ports: clients reach it at the name's address on `port`. The listener's
    /// [`Listener::addr`] is that public address, whatever it is really bound to; dropping it unregisters the port.
    pub fn listen(&self, port: u16) -> Result<Listener, Error> {
        let public = SocketAddr::V4(SocketAddrV4::new(self.ip, port));
        if !self.translated() {
            let socket = TcpListener::bind(public)?;
            return Ok(Listener {
                socket,
                addr: public,
                forwarding: None,
            });
        }
        let socket = TcpListener::bind((self.reg.net.gateway(), 0)).map_err(|why| {
            let host = self.name.host.clone();
            Error::NetworkDown { host, why }
        })?;
        let private = socket.local_addr()?.port();
        self.forward(port, private)?;
        let forwarding = Some(Forwarding {
            lease: self.clone(),
            port,
            udp: false,
        });
        Ok(Listener {
            socket,
            addr: public,
            forwarding,
        })
    }

    /// A listener on a free port of this name's address, for one reached only by name through the front door (its own
    /// port was taken). Where the address is translated there is no such thing: the error says so.
    pub fn listen_any(&self) -> Result<Listener, Error> {
        if self.translated() {
            let host = &self.name.host;
            return Err(std::io::Error::other(format!(
                "{host}: no port to choose on a translated address"
            ))
            .into());
        }
        let socket = TcpListener::bind(SocketAddrV4::new(self.ip, 0))?;
        let addr = socket.local_addr()?;
        Ok(Listener {
            socket,
            addr,
            forwarding: None,
        })
    }

    fn set_port(&self, public: u16, private: Option<u16>, udp: bool) -> Result<(), Error> {
        if public == 0 || private == Some(0) {
            let host = &self.name.host;
            return Err(std::io::Error::other(format!("{host}: port 0 is not a port")).into());
        }
        let (host, pid) = (self.name.host.clone(), i64::from(self.reg.pid));
        let after = self.reg.update(|m| {
            let e = m
                .get_mut(&host)
                .filter(|e| e.pid == pid)
                .ok_or_else(|| Error::NotHeld(host.clone()))?;
            let key = crate::ports::port_key(public, udp);
            match private {
                Some(p) => e.ports.insert(key, p),
                None => e.ports.remove(&key),
            };
            Ok(e.ports.clone())
        })?;
        write_ports(
            self.reg.path(),
            &host,
            &self.ip.to_string(),
            self.reg.pid,
            &after,
        )
    }

    /// Drops this lease's ports from the ports file: the name was released.
    pub(crate) fn forget_ports(&self) -> Result<(), Error> {
        let none = BTreeMap::new();
        write_ports(self.reg.path(), &self.name.host, "", self.reg.pid, &none)
    }
}

/// A listener on one of a name's ports. Answers for the public address; a translated one takes its registration with
/// it when dropped.
#[derive(Debug)]
pub struct Listener {
    pub socket: TcpListener,
    addr: SocketAddr,
    forwarding: Option<Forwarding>,
}

impl Listener {
    /// The address clients use: the name's, on the public port.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The socket and the registration apart, for a server that wants its own listener type (tokio's): keep the
    /// [`Forwarding`] as long as the socket serves.
    pub fn into_parts(self) -> (TcpListener, Option<Forwarding>) {
        (self.socket, self.forwarding)
    }
}

/// A UDP socket on one of a name's ports ([`Lease::listen_udp`]). Answers for the public address; a translated one
/// takes its registration with it when dropped.
#[derive(Debug)]
pub struct UdpListener {
    pub socket: UdpSocket,
    addr: SocketAddr,
    forwarding: Option<Forwarding>,
}

impl UdpListener {
    /// The address clients send to: the name's, on the public port.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The socket and the registration apart (keep the [`Forwarding`] as long as the socket serves).
    pub fn into_parts(self) -> (UdpSocket, Option<Forwarding>) {
        (self.socket, self.forwarding)
    }
}

/// A registered translated port, unregistered when dropped.
#[derive(Debug)]
pub struct Forwarding {
    lease: Lease,
    port: u16,
    udp: bool,
}

impl Drop for Forwarding {
    fn drop(&mut self) {
        let _ = if self.udp {
            self.lease.unforward_udp(self.port)
        } else {
            self.lease.unforward(self.port)
        };
    }
}

/// The file beside a zone's registry naming the network daemon that serves it (written by the daemon).
pub const NETD_SERVING_FILE: &str = "netd.pid";

#[cfg(any(test, feature = "fake-store"))]
thread_local! {
    static PRETEND: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// For a test on this thread: whether a network daemon serves the zone, in place of the machine's (`None`: the
/// machine's). A machine's daemon cannot be started or stopped by a test.
#[cfg(any(test, feature = "fake-store"))]
pub fn pretend_served(up: Option<bool>) {
    PRETEND.set(up);
}

/// Whether names in the zone whose home is `home` can have addresses of their own: [`pool_usable`], and where the
/// addresses are translated (macOS) a network daemon serving this very zone. A daemon serving another home's registry
/// (the machine's real zone, while this one is a test's) never translates this zone's addresses, so its interface
/// being up says nothing for it.
pub fn zone_usable(home: &std::path::Path, net: crate::Net) -> bool {
    #[cfg(any(test, feature = "fake-store"))]
    if let Some(up) = PRETEND.get() {
        return up;
    }
    if !net.virtual_ {
        return pool_usable(net);
    }
    let serves = std::fs::read_to_string(home.join(NETD_SERVING_FILE))
        .ok()
        .and_then(|t| t.trim().parse::<u32>().ok())
        .is_some_and(doze_os::process::alive);
    serves && pool_usable(net)
}

/// Whether this machine can put names on addresses of their own: the daemon's interface is up (macOS), or loopback
/// addresses past 127.0.0.1 can be bound (Linux, Windows). Without it every service shares 127.0.0.1 and needs a port of
/// its own.
pub fn pool_usable(net: crate::Net) -> bool {
    let probe = if net.virtual_ {
        net.gateway()
    } else {
        net.at(crate::pool::DYNAMIC_BASE)
    };
    TcpListener::bind((probe, 0)).is_ok()
}

impl Registry {
    /// A listener on `addr` for whichever of this process's names has that address: [`Lease::listen`] for a caller
    /// that carries addresses about and not leases. An address that is no name's (127.0.0.1 on a machine with no
    /// setup) is simply listened on.
    pub fn listen(&self, addr: SocketAddrV4) -> Result<Listener, Error> {
        let ip = *addr.ip();
        if !self.net.virtual_ || !self.net.in_pool(ip) {
            let socket = TcpListener::bind(addr)?;
            let addr = SocketAddr::V4(addr);
            return Ok(Listener {
                socket,
                addr,
                forwarding: None,
            });
        }
        let pid = i64::from(self.pid);
        let mine = self.snapshot().into_iter().find(|(host, e)| {
            e.pid == pid && e.addr() == Some(ip) && in_zone(host) && !e.is_second()
        });
        let (host, e) = mine.ok_or_else(|| Error::NotMine(addr.to_string()))?;
        let lease = Lease {
            name: crate::Name {
                tier: crate::Tier::parse(&e.tier),
                host,
            },
            ip,
            reg: self.clone(),
        };
        lease.listen(addr.port())
    }
}

#[cfg(test)]
#[path = "listen_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "listen_udp_tests.rs"]
mod udp_tests;
