//! The registry read once and never written: what a page, a status line or a menu asks of the machine's names (the
//! URL a host opens at, who holds the front door) without the prune that [`Registry::snapshot`] may write.
//!
//! The one place a `.doze` URL is built. The daemon puts it in each instance's view, `doze status` prints it for a
//! stopped stack, and the app reads it here; none of them parse `names.json` or `_ingress` on their own.

use std::collections::BTreeMap;
use std::path::Path;

use crate::front::INGRESS_KEY;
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

    /// The port the front door is held on (`80`, or where `DOZE_ZONE_INGRESS` moved it); `None` when no doze
    /// process holds it.
    #[must_use]
    pub fn front_door_port(&self) -> Option<&str> {
        let h = self.ingress_holder()?;
        Some(h.target.rsplit_once(':').map_or("80", |(_, p)| p))
    }

    /// The URL to open `host` at: port-less while a doze process holds the front door on 80 (asked of the registry,
    /// not the network: a dial only proves something answers, and that may be nginx), with the front door's port
    /// when it was moved, else the backend's port; `None` for a name with no route.
    #[must_use]
    pub fn url_for(&self, host: &str) -> Option<String> {
        let target = self
            .lookup(host)
            .map(|e| e.target.as_str())
            .filter(|t| !t.is_empty())?;
        let (_, backend) = target.rsplit_once(':')?;
        Some(self.url_at(host, backend))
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
