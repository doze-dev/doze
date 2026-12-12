//! What doze put on this machine and no longer needs: the one answer doctor, `doze trust` and the app's Settings ›
//! Left behind all read, so none of them keeps its own idea of which routes or which authority doze still needs.
//!
//! Only reads: the routes record, the route files, whether the authority's files are there. Nothing is pruned or
//! written while asking. A route file doze did not write (one that points anywhere but this zone's resolver, someone's
//! dnsmasq on port 53 included) is never doze's, so it is never left behind; nor is a route some project may still mean
//! (any `*.hcl` in its folder, a folder that cannot be read, a volume that is not mounted).

use crate::ca::ca_dir;
use crate::routes::Routes;
use std::path::PathBuf;

/// doze's own things that nothing needs any more.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Leftovers {
    /// Routes doze wrote, to this zone's resolver, that no project claims: sorted.
    pub routes: Vec<String>,
    /// doze's authority (`<home>/ca`), when its root is there and nothing needs it.
    pub authority: Option<PathBuf>,
}

/// What is left behind under `home`, asking the machine for its routes and the environment whether the zone is on.
pub fn leftovers(home: &std::path::Path) -> Leftovers {
    of(&Routes::open(home), !crate::disabled())
}

/// What is left behind, given the routes record and whether the `.doze` zone is on.
pub fn of(routes: &Routes, zone_on: bool) -> Leftovers {
    let dir = ca_dir(routes.home());
    let authority =
        (dir.join("root.crt").is_file() && !authority_needed(routes, zone_on)).then_some(dir);
    Leftovers {
        routes: routes.stale(),
        authority,
    }
}

/// Whether doze's authority is needed: the `.doze` names serve every name over https from it while the zone is on,
/// domain or not; with the zone off it is needed while some project may still mean a domain.
pub fn authority_needed(routes: &Routes, zone_on: bool) -> bool {
    zone_on || routes.any_declared()
}
