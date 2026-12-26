//! The registry read once and never written: what a page, a status line or a menu asks of the machine's names (the
//! URL a host opens at, who holds the front door) without the prune that [`Registry::snapshot`] may write.
//!
//! The one place a `.doze` URL is built. The daemon puts it in each instance's view, `doze status` prints it for a
//! stopped stack, and the app reads it here; none of them parse `names.json` or `_ingress` on their own.

use std::collections::BTreeMap;
use std::path::Path;

use crate::front::{INGRESS_KEY, INGRESS_NETD_KEY};
use crate::registry::{Entry, FORMAT_KEY, FORMAT_VERSION, Registry, now_secs, zone_owner};
use crate::{in_zone, normalize};

/// The registry's live entries as one read found them: dead holders and parked names left out.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Peek {
    entries: BTreeMap<String, Entry>,
}

/// The registry in `home`, read once ([`Registry::peek`]).
#[must_use]
pub fn peek(home: &Path) -> Peek {
    Peek::read(&home.join(crate::registry::FILE_NAME))
}

/// Why the registry in `home` does not say who holds a name, when it is there: [`peek`] is then as empty as one that
/// nobody holds anything in.
#[must_use]
pub fn unread(home: &Path) -> Option<String> {
    let raw = match std::fs::read(home.join(crate::registry::FILE_NAME)) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => return Some(format!("it cannot be read: {e}")),
    };
    match serde_json::from_slice::<BTreeMap<String, Entry>>(&raw) {
        Ok(all) => all
            .get(FORMAT_KEY)
            .is_some_and(|s| s.format > FORMAT_VERSION)
            .then(|| "a newer doze wrote it".to_owned()),
        Err(e) => Some(format!("it does not read as doze's: {e}")),
    }
}

impl Registry {
    /// This registry read once, writing nothing.
    #[must_use]
    pub fn peek(&self) -> Peek {
        Peek::read(self.path())
    }
}

impl Peek {
    /// The file at `path`: nothing when it is missing, unreadable, or of a newer format than this build reads.
    fn read(path: &Path) -> Peek {
        let Ok(raw) = std::fs::read(path) else {
            return Peek::default();
        };
        Peek::parse(&raw)
    }

    /// The entries in `raw`, as [`Peek::read`] keeps them.
    fn parse(raw: &[u8]) -> Peek {
        let mut m: BTreeMap<String, Entry> = serde_json::from_slice(raw).unwrap_or_default();
        if m.remove(FORMAT_KEY)
            .is_some_and(|s| s.format > FORMAT_VERSION)
        {
            return Peek::default();
        }
        let now = now_secs();
        m.retain(|_, e| e.kept_at(now));
        crate::also::follow(&mut m);
        m.retain(|_, e| !e.is_parked());
        Peek { entries: m }
    }

    /// The entry that answers for `host`: [`Registry::lookup`]'s walk (an `exact` name answers for itself alone, the
    /// walk stops before the zone, a domain outside it matches itself or a `*.` above it).
    #[must_use]
    pub fn lookup(&self, host: &str) -> Option<&Entry> {
        let key = if in_zone(host) {
            zone_owner(&self.entries, host).map(|(_, k)| k)
        } else {
            crate::domains::lookup_domain(&self.entries, host).map(|(_, k)| k)
        }?;
        self.entries.get(&key)
    }

    /// Every live name and bookkeeping entry, by key.
    pub fn entries(&self) -> impl Iterator<Item = (&String, &Entry)> {
        self.entries.iter()
    }

    /// The doze process holding the front door, if one is.
    #[must_use]
    pub fn ingress_holder(&self) -> Option<&Entry> {
        self.entries.get(INGRESS_KEY)
    }

    /// Whether the network daemon fronts the names itself (macOS): a name with an address of its own is then
    /// port-less though no program holds the front door.
    #[must_use]
    pub fn netd_fronts(&self) -> bool {
        self.entries.contains_key(INGRESS_NETD_KEY)
    }

    /// The port a name is reached at through the front door (`80`, or where `DOZE_ZONE_INGRESS` moved it): a doze
    /// program's, else the network daemon's, which answers each name's own port 80; `None` when neither is there.
    #[must_use]
    pub fn front_door_port(&self) -> Option<&str> {
        match self.ingress_holder() {
            Some(h) => Some(h.target.rsplit_once(':').map_or("80", |(_, p)| p)),
            None => self.netd_fronts().then_some("80"),
        }
    }

    /// Whether the front door reaches `e`: a program's is at every address of this machine, the network daemon's only
    /// at the addresses it translates (a name claimed before the daemon ran is at 127.0.0.1).
    fn fronts(&self, e: &Entry) -> bool {
        self.ingress_holder().is_some()
            || e.addr()
                .is_some_and(|ip| crate::Net::native().in_pool(ip) && self.netd_fronts())
    }

    /// Whether `host` is held at an address that is not its own (127.0.0.1, given before this machine had addresses to
    /// give) while no program's front door is there to answer it: it is reached at a port of this machine and nowhere
    /// else. Only where names have addresses of their own (`net`, the caller's).
    #[must_use]
    pub fn at_localhost(&self, net: crate::Net, host: &str) -> bool {
        net.virtual_
            && self.ingress_holder().is_none()
            && self
                .lookup(host)
                .and_then(Entry::addr)
                .is_some_and(|ip| !net.in_pool(ip))
    }

    /// The URL to open `host` at: port-less while a doze process holds the front door on 80 (asked of the registry,
    /// not the network: a dial only proves something answers, and that may be nginx), with the front door's port
    /// when it was moved, else the backend's port; `None` for a name with no route.
    #[must_use]
    pub fn url_for(&self, host: &str) -> Option<String> {
        let e = self.lookup(host).filter(|e| !e.target.is_empty())?;
        let (_, backend) = e.target.rsplit_once(':')?;
        if self.fronts(e) {
            Some(self.url_at(host, backend))
        } else {
            Some(format!("http://{}:{backend}", normalize(host)))
        }
    }

    /// The URL `host` will open at once it is routed to `backend` (a port): [`Peek::url_for`]'s rule for a name a
    /// stopped stack will hold.
    #[must_use]
    pub fn url_at(&self, host: &str, backend: &str) -> String {
        let host = normalize(host);
        match self.front_door_port() {
            Some("80") => format!("http://{host}"),
            Some(front) => format!("http://{host}:{front}"),
            None => format!("http://{host}:{backend}"),
        }
    }
}

#[cfg(test)]
#[path = "peek_tests.rs"]
mod tests;
