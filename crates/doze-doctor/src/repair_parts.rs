//! Two parts of the one repair that are planned from more than the machine: every stack's domains (one trust part
//! each, the authority trusted once between them), and the app's own `doze` put on the `PATH` (`/usr/local/bin/doze`,
//! a link to the program the app names), so the app's Fix everything asks for one password, not one per stack and one
//! more for the link.

use crate::Machine;
use crate::domains::{self, Authority, StackDomains};
use crate::repair::{AUTHORITY, Kind, Part};
use doze_names::setup::trust::{TrustRequest, trust_plan};
use doze_names::setup::{Os, Plan, Shell, shell_quote};
use std::path::Path;

/// Where the link puts doze so a terminal finds it.
pub const PATH_LINK: &str = "/usr/local/bin/doze";

/// What the domains parts found: routes another program owns, and the requests whose plans are in the repair.
pub(crate) struct Domains {
    pub(crate) foreign: Vec<String>,
    pub(crate) requests: Vec<TrustRequest>,
}

/// One part per stack with domains to set up. The authority is trusted by the first part that trusts it and by no
/// other (a second add of the same root is refused by the keychain).
pub(crate) fn domains(
    m: &Machine,
    stacks: &[&StackDomains],
    (parts, cannot): (&mut Vec<Part>, &mut Vec<String>),
) -> Domains {
    let mut out = Domains {
        foreign: Vec::new(),
        requests: Vec::new(),
    };
    let auth = Authority::probe(m.home());
    if let Some(why) = auth.broken.as_ref().filter(|_| !stacks.is_empty()) {
        cannot.push(format!(
            "{AUTHORITY}: {why} ({})",
            m.setup.by.fix_rotate(m.home())
        ));
    }
    for stack in stacks.iter().filter(|s| !s.domains.is_empty()) {
        let trusted_already = out.requests.iter().any(|r| r.ca.is_some());
        let ca = Authority::probe(m.home())
            .ca
            .filter(|_| !trusted_already && domains::uses_doze_ca(m.home(), stack) == Some(true));
        let req = domains::request(m.home(), stack, ca);
        let (plan, theirs) = trust_plan(m.setup.os, &req);
        for d in theirs {
            if !out.foreign.contains(&d) {
                out.foreign.push(d);
            }
        }
        if let Some(plan) = plan {
            parts.push(Part {
                kind: Kind::Domains,
                plan,
            });
            out.requests.push(req);
        }
    }
    out
}

/// The link that puts `own` on the `PATH`, unless the link is there already; `None` off macOS and Linux, or for a
/// program that is not an absolute path to a file.
pub(crate) fn link(os: Os, own: &Path) -> Option<Part> {
    if !matches!(os, Os::Mac | Os::Linux) || !own.is_absolute() || !own.is_file() {
        return None;
    }
    if linked(own) {
        return None;
    }
    let script = format!(
        "mkdir -p /usr/local/bin\nln -sf {} {PATH_LINK}\n",
        shell_quote(&own.display().to_string())
    );
    Some(Part {
        kind: Kind::Link,
        plan: Plan::root(
            format!(
                "put doze on your PATH ({PATH_LINK} → {})",
                crate::shown(own)
            ),
            Shell::Sh,
            script,
        ),
    })
}

/// Whether the link at `at` is doze's own to remove for the program `own`: a link by its full path, as [`link`] makes it,
/// to `own` or to the other program of the same Doze.app; with `gone`, to a doze that is no longer there too. Homebrew's
/// links go by a relative path or into its own folders, and are Homebrew's.
pub(crate) fn link_is_ours(at: &Path, own: &Path, gone: bool) -> Option<std::path::PathBuf> {
    let to = std::fs::read_link(at).ok()?;
    let brewed = to
        .iter()
        .any(|part| part == "Cellar" || part == "Caskroom" || part == "homebrew");
    if !to.is_absolute() || brewed {
        return None;
    }
    let bundle = |p: &Path| {
        p.ancestors()
            .find(|a| a.ends_with("Doze.app"))
            .map(Path::to_path_buf)
    };
    let same = crate::path::same(&to, own) || bundle(&to).is_some_and(|b| Some(b) == bundle(own));
    let gone = gone
        && !to.exists()
        && to
            .file_name()
            .is_some_and(|n| n == "doze" || n == "doze-app");
    (same || gone).then_some(to)
}

/// Whether the link is in place: `/usr/local/bin/doze` is `own`, wherever links lead.
pub(crate) fn linked(own: &Path) -> bool {
    match (std::fs::canonicalize(PATH_LINK), std::fs::canonicalize(own)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

#[cfg(test)]
#[path = "repair_parts_tests.rs"]
mod tests;
