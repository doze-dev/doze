//! What doze put on this machine and no longer needs: the one answer doctor, `doze trust` and the app's Settings ›
//! Left behind all read, so none of them keeps its own idea of which routes doze still needs.
//!
//! Only reads: the routes record and the route files. Nothing is pruned or written while asking. A route file doze did
//! not write (one that points anywhere but this zone's resolver, someone's dnsmasq on port 53 included) is never
//! doze's, so it is never left behind; nor is a route some project may still mean (any `*.hcl` in its folder, a folder
//! that cannot be read, a volume that is not mounted).
//!
//! doze's certificate authority is never left behind, whatever the zone and the projects say (owner, 2026-12-13: the
//! `.doze` names are primary to doze). Only `doze dns-setup --uninstall`, asked for by name, takes it away.

use crate::routes::Routes;

/// doze's own things that nothing needs any more.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Leftovers {
    /// Routes doze wrote, to this zone's resolver, that no project claims: sorted.
    pub routes: Vec<String>,
}

/// What is left behind under `home`, asking the machine for its routes.
pub fn leftovers(home: &std::path::Path) -> Leftovers {
    of(&Routes::open(home))
}

/// What is left behind, given the routes record.
pub fn of(routes: &Routes) -> Leftovers {
    Leftovers {
        routes: routes.stale(),
    }
}
