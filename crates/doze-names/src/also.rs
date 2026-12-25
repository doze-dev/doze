//! A second name for what another name of the zone leads to, held by another process than the one that listens there:
//! `db.shop.doze` for `postgres-18.shared.doze`. Whoever listens owns the address, and says it once, at its own name;
//! the holder of the second name says only which name that is ([`Entry::same_as`]). So the second follows the first
//! wherever it goes, is parked with it, leads nowhere when there is no such name, and ends with the process that holds it.
//!
//! The entry has the address and the route too, for the programs that read only those: the network daemon and a front
//! door from before there were second names. They are never said by its holder: each write of the file takes them from the
//! first name again ([`follow`]), under the file's lock, and so does each read.

use crate::registry::{Entry, Registry};
use crate::{Error, Name, in_zone, normalize};
use std::collections::BTreeMap;

/// The front door's ports, which it has at every address.
const FRONT_DOOR: [&str; 2] = ["80", "443"];

impl Registry {
    /// Has `name` lead to where `first` does, for as long as this process lives. `first` need not be there yet.
    ///
    /// # Errors
    /// [`Error::Held`]: another process has it, or this one for something else.
    pub fn also(&self, name: &Name, first: &str) -> Result<(), Error> {
        let (pid, first) = (i64::from(self.pid), normalize(first));
        self.update(|m| {
            if let Some(cur) = m.get(&name.host)
                && !cur.is_parked()
                && (cur.pid != pid || cur.same_as != first)
            {
                return Err(Error::Held {
                    host: name.host.clone(),
                    pid: u32::try_from(cur.pid).unwrap_or(0),
                    owner: cur.owner.clone(),
                });
            }
            let entry = Entry {
                pid,
                owner: self.owner.clone(),
                tier: name.tier.as_str().to_owned(),
                same_as: first,
                ..Entry::default()
            };
            m.insert(name.host.clone(), entry);
            Ok(())
        })
    }
}

impl Entry {
    /// Whether it is a second name.
    pub fn is_second(&self) -> bool {
        !self.same_as.is_empty()
    }
}

/// Gives every second name what its first one has now: nothing, when there is no such name of the zone.
pub(crate) fn follow(m: &mut BTreeMap<String, Entry>) {
    let seconds: Vec<(String, String)> = m
        .iter()
        .filter(|(_, e)| e.is_second())
        .map(|(host, e)| (host.clone(), e.same_as.clone()))
        .collect();
    for (host, first) in seconds {
        let first = m
            .get(&first)
            .filter(|f| !f.is_second() && in_zone(&first))
            .cloned()
            .unwrap_or_default();
        if let Some(e) = m.get_mut(&host) {
            (e.ip, e.target, e.wake) = (first.ip, first.target, first.wake);
            // A network daemon that takes this for a name of its own adds no port to those of the first.
            e.ports = FRONT_DOOR.map(|p| (p.to_owned(), 0)).into();
        }
    }
}

#[cfg(test)]
#[path = "also_tests.rs"]
mod tests;
