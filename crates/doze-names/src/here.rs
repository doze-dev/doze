//! Whether `.doze` names work on this machine now, as one answer every surface that shows an address asks for (`dzc`'s
//! lists and cards, the live view, the app): a name nobody can reach is never shown, `localhost:PORT` is.
//!
//! It is the same facts setup's check is made of ([`crate::zone_usable`], the resolver route), so doctor and a list
//! cannot disagree, read in a fraction of a millisecond with nothing asked of a program: no lookup, no connection, so
//! no container and no engine is woken by looking.

use std::path::Path;

/// How far a `.doze` name gets on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Here {
    /// Nowhere: the names are not set up, or their network daemon is not running, or they are switched off.
    #[default]
    Off,
    /// They resolve, each with its port (`web.containers.doze:8080`): nothing holds the front door.
    Ports,
    /// With no port too: `http://web.containers.doze`, and `https://` once this machine trusts doze's certificate.
    Fronted,
}

impl Here {
    /// Whether a name reaches anything here.
    #[must_use]
    pub fn named(self) -> bool {
        self != Here::Off
    }

    /// Whether a web server's name needs no port.
    #[must_use]
    pub fn fronted(self) -> bool {
        self == Here::Fronted
    }

    /// The answer from its parts: whether names are routed and served here, and whether the front door is held.
    #[must_use]
    pub fn of(works: bool, fronted: bool) -> Here {
        match (works, fronted) {
            (false, _) => Here::Off,
            (true, false) => Here::Ports,
            (true, true) => Here::Fronted,
        }
    }

    /// This machine's, for the zone whose home is `home`.
    #[must_use]
    pub fn at(home: &Path) -> Here {
        Here::read(home, Path::new(crate::MAC_RESOLVER_DIR))
    }

    /// [`Here::at`], with macOS's resolver folder where the caller has it (a test's).
    ///
    /// Only macOS can say "not set up" this way: elsewhere a name's address is this machine's own loopback and what
    /// routes it is asked of the system (`resolvectl`), so there it is the front door alone that is judged, as before.
    #[must_use]
    pub fn read(home: &Path, resolver_dir: &Path) -> Here {
        let net = crate::Net::native();
        let works = !crate::disabled()
            && (!net.virtual_ || (routed(resolver_dir) && crate::zone_usable(home, net)));
        Here::of(
            works,
            works && crate::peek(home).front_door_port().is_some(),
        )
    }
}

/// macOS: whether the zone's route is in `resolver_dir` and points at this zone's resolver.
#[must_use]
pub fn routed(resolver_dir: &Path) -> bool {
    std::fs::read_to_string(resolver_dir.join(crate::SUFFIX)).is_ok_and(|t| points_here(&t))
}

/// The port the zone's resolver listens on, as a resolver file spells it.
pub(crate) fn resolver_port() -> String {
    let addr = crate::resolver_addr();
    addr.rsplit_once(':')
        .map(|(_, p)| p.to_string())
        .unwrap_or(addr)
}

/// Whether a resolver file's text points at this zone's resolver.
pub(crate) fn points_here(text: &str) -> bool {
    text.contains("127.0.0.1") && text.contains(&resolver_port())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn each_part_missing_takes_away_what_it_gives() {
        assert_eq!(Here::of(false, false), Here::Off);
        assert_eq!(
            Here::of(false, true),
            Here::Off,
            "a front door nobody can resolve a name to"
        );
        assert_eq!(Here::of(true, false), Here::Ports);
        assert_eq!(Here::of(true, true), Here::Fronted);
        assert!(!Here::Off.named() && Here::Ports.named() && Here::Fronted.named());
        assert!(!Here::Ports.fronted() && Here::Fronted.fronted());
    }

    #[test]
    fn a_route_is_this_zones_or_it_is_not_one() {
        let dir = std::env::temp_dir().join(format!("doze-here-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!routed(&dir), "no file");
        let file = dir.join(crate::SUFFIX);
        std::fs::write(&file, "nameserver 10.0.0.1\nport 53\n").unwrap();
        assert!(!routed(&dir), "somebody else's");
        std::fs::write(
            &file,
            format!("nameserver 127.0.0.1\nport {}\n", resolver_port()),
        )
        .unwrap();
        assert!(routed(&dir));
        // A home no network daemon serves: a Mac's names go nowhere, route or not.
        if crate::Net::native().virtual_ {
            assert_eq!(Here::read(&dir.join("home"), &dir), Here::Off);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
