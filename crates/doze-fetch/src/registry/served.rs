//! A module's index as a registry serves it, and whether it is to be believed: sealed as a whole with the registry
//! key, of the module that was asked for, and no older than one this machine has seen at that address.

use super::index::{self, Index, Unusable};
use super::seen::Seen;
use super::signed::Refused;
use super::source::Source;
use super::{Config, FetchError, Wait};
use std::path::{Path, PathBuf};

/// An index with a good seal.
#[derive(Debug)]
pub struct Served {
    pub index: Index,
    /// The file as it was served.
    pub body: Vec<u8>,
    /// The base that served it.
    pub from: String,
    /// Set when this machine has seen a newer one. It must not decide which version is the newest; what a lock names
    /// by version and checksum can still be found in it.
    pub older: Option<Older>,
}

/// An index older than one seen before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Older {
    pub from: String,
    pub serial: i64,
    pub seen: i64,
    /// The file that remembers it.
    memory: PathBuf,
    /// It came from a copy of the registry: somebody may mean to use an older one.
    copy: bool,
}

/// Why there is no index to use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    Fetch(FetchError),
    /// Sealed, and not an index this doze can read.
    Unreadable {
        from: String,
        why: String,
    },
    /// Not sealed by the registry as it stands. `copy`: it came from a copy of the registry, which its
    /// keeper can make again.
    Refused {
        from: String,
        why: Refused,
        copy: bool,
    },
    /// The index of another module, in this one's place.
    Another {
        from: String,
        module: String,
    },
    Older(Older),
}

impl Config {
    /// `src`'s index from the first base that answers, checked; `home` is where doze remembers the newest it has seen.
    pub fn index(&self, home: &Path, src: &Source, wait: Wait) -> Result<Served, Failure> {
        let got = self
            .get_within(&src.file("index.yaml"), wait)
            .map_err(Failure::Fetch)?;
        let from = got.from;
        let copy = !got.base.official();
        let index = match index::open(&got.body, &self.key) {
            Ok(i) => i,
            Err(Unusable::Refused(why)) => return Err(Failure::Refused { from, why, copy }),
            Err(Unusable::Unreadable(e)) => {
                return Err(Failure::Unreadable {
                    from,
                    why: e.message,
                });
            }
        };
        if index.namespace != src.ns() || index.module != src.name() {
            let module = format!("{}/{}", index.namespace, index.module);
            return Err(Failure::Another { from, module });
        }
        let seen = Seen::new(home);
        let older = seen
            .newer(&got.base.address(), &src.to_string(), index.serial)
            .map(|newest| Older {
                from: from.clone(),
                serial: index.serial,
                seen: newest,
                memory: seen.file(),
                copy,
            });
        Ok(Served {
            index,
            body: got.body,
            from,
            older,
        })
    }
}

impl Served {
    /// The index, for choosing a version from: an older one than this machine has seen is refused.
    pub fn newest(self) -> Result<Served, Failure> {
        match self.older {
            Some(o) => Err(Failure::Older(o)),
            None => Ok(self),
        }
    }
}

impl Failure {
    /// Whether something was served and is not to be believed, rather than nothing served that could be read.
    pub fn refused(&self) -> bool {
        !matches!(self, Failure::Fetch(_) | Failure::Unreadable { .. })
    }

    /// Where it came from, when something did.
    pub fn from(&self) -> Option<&str> {
        match self {
            Failure::Fetch(_) => None,
            Failure::Unreadable { from, .. }
            | Failure::Refused { from, .. }
            | Failure::Another { from, .. }
            | Failure::Older(Older { from, .. }) => Some(from),
        }
    }

    /// What is wrong, to follow "is refused: " or "can't be read: ".
    pub fn why(&self) -> String {
        match self {
            Failure::Fetch(e) => e.reasons(),
            Failure::Unreadable { why, .. } => why.clone(),
            Failure::Refused { why, .. } => why.to_string(),
            Failure::Another { module, .. } => format!("it is the index of {module}"),
            Failure::Older(o) => format!(
                "it is older than one this machine has seen (serial {}, seen {}), so newer versions may be missing from it",
                o.serial, o.seen
            ),
        }
    }

    /// What to do about one that is [`Failure::refused`].
    pub fn fix(&self) -> String {
        match self {
            Failure::Refused { copy: true, .. } => {
                "copy the registry there again, byte for byte".into()
            }
            Failure::Older(Older {
                memory, copy: true, ..
            }) => format!(
                "copy the registry there again, or delete its line in {} if you mean to use the older copy",
                memory.display()
            ),
            Failure::Older(Older { memory, .. }) => format!(
                "try again in a few minutes; if it stays, report it with doze bug. A version that doze.lock names goes on working. What this machine has seen is in {}",
                memory.display()
            ),
            _ => "do not work around this: report it with doze bug".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The registry's own address, which no test can serve.
    #[test]
    fn an_older_index_at_the_registry_itself_names_the_file_that_remembers() {
        let older = Failure::Older(Older {
            from: "registry.doze-dev.com".into(),
            serial: 20_261_226_000_001,
            seen: 20_261_226_000_002,
            memory: "/home/me/.doze/registry-seen".into(),
            copy: false,
        });
        assert!(older.fix().contains("try again in a few minutes"));
        assert!(older.fix().contains("/home/me/.doze/registry-seen"));
        let unsealed = Failure::Refused {
            from: "registry.doze-dev.com".into(),
            why: Refused::Unsealed,
            copy: false,
        };
        assert!(unsealed.fix().contains("report it with doze bug"));
    }
}
