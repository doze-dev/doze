//! https:// for the `.doze` names: the front door answers every name it fronts over https with a leaf from the
//! machine's authority (`<home>/ca`), so a client believes it only once this machine trusts that authority. No declared
//! domain is needed. Until then every `https://<name>.doze` fails, and nothing at the client says why, so doctor does.
//!
//! The repair is part of the zone's own (`doze doctor --fix`, `doze dns-setup`): one password sets up the network
//! daemon, the resolver route and this. The authority is files under the doze home (no privilege), made just before the
//! script runs, so a dry run shows the real script and makes nothing.

use crate::{Check, Machine, State, Unread};
use doze_names::ca::{Ca, ca_dir};
use doze_names::setup::{By, Os, Plan};
use doze_names::trust_store::ca_trusted;

/// The check's name: under `names: `, which the app's Settings › Machine groups by.
pub const NAME: &str = "names: https";

/// Where the authority stands for https.
#[derive(Debug)]
pub enum Https {
    /// Trusted here: says where, and which certificate is in use.
    Trusted(String, Box<Ca>),
    /// Made, and not trusted here.
    Untrusted(Box<Ca>),
    /// Not made yet.
    Missing,
    /// There and unusable (`doze trust --rotate` replaces it).
    Broken(String),
}

impl Https {
    /// Looks, without privilege and without making anything.
    pub fn probe(m: &Machine) -> Https {
        match Ca::probe(&ca_dir(m.home())) {
            Err(e) => Https::Broken(e.to_string()),
            Ok(None) => Https::Missing,
            Ok(Some(ca)) => match ca_trusted(&ca) {
                (true, where_) => Https::Trusted(where_, Box::new(ca)),
                (false, _) => Https::Untrusted(Box::new(ca)),
            },
        }
    }
}

/// Whether https for the zone is something this system can set up.
fn applies(m: &Machine) -> bool {
    !m.zone_off && matches!(m.setup.os, Os::Mac | Os::Linux | Os::Windows)
}

/// Doctor's line for https, or none where it does not apply.
pub fn check(m: &Machine) -> Option<Check> {
    if !applies(m) {
        return None;
    }
    let by = m.setup.by;
    let fix = by.fix_https();
    Some(match Https::probe(m) {
        Https::Trusted(where_, ca) => Check::new(NAME, State::Ok, "https:// names are trusted on this machine")
            .more(in_use(&ca, &where_)),
        Https::Untrusted(ca) => Check::new(
            NAME,
            State::Fail,
            format!(
                "the certificate in use is not trusted here, so clients refuse https:// names — run {fix} \
                 (one password)"
            ),
        )
        .fix(fix)
        .more(in_use(&ca, "not trusted on this machine")),
        Https::Missing => Check::new(
            NAME,
            State::Fail,
            format!(
                "no certificate authority yet: https:// names are refused until {fix} (one password) makes \
                 and trusts one"
            ),
        )
        .fix(fix),
        Https::Broken(why) => Check::new(
            NAME,
            State::Fail,
            format!("the certificate authority cannot be used ({why}), so https:// names are refused"),
        )
        .fix(&by.fix_rotate(m.home())),
    })
}

/// The details of the certificate in use: its name, when it became valid (two made the same day share a name), its
/// fingerprint and where it is trusted.
fn in_use(ca: &Ca, where_: &str) -> Vec<String> {
    vec![
        format!("certificate in use: {}", ca.common_name()),
        format!("valid from {}, expires {}", ca.valid_from(), ca.expires()),
        format!("SHA-256 {}", ca.fingerprint()),
        where_.to_owned(),
    ]
}

/// The doze roots macOS trusts that no home here stands for (macOS only; none where https does not apply).
///
/// # Errors
/// Which roots the homes here stand for could not be read ([`Machine::live_roots`]): none is called a leftover then.
pub fn orphans(m: &Machine) -> Result<Vec<doze_names::trust_store::Orphan>, Unread> {
    if !applies(m) || m.setup.os != Os::Mac {
        return Ok(Vec::new());
    }
    Ok(doze_names::trust_store::orphaned_roots(&m.live_roots()?))
}

/// Doctor's line for each leftover root: a warning (works, and wants a look), never a failure, with the removal as
/// its action: `doze trust --forget <fingerprint>` for this one, or `doze doctor --fix` for every one, which the app's
/// Remove runs. The line says what it means; which certificate it is (its name, when it became valid, its
/// fingerprint) is in the details, beside the one in use, so the two never read the same. When it is not known which
/// are leftovers, one line says why, and nothing is offered.
pub fn orphan_checks(m: &Machine) -> Vec<Check> {
    // `dzc` has no command for one certificate: its doctor removes every one, as doze's --fix does.
    let one = |fp: &str| match m.setup.by {
        By::Doze => format!("{FORGET} {fp}"),
        By::Containers => m.setup.by.fix_https().to_owned(),
    };
    let found = match orphans(m) {
        Ok(found) => found,
        Err(why) => {
            let said = format!("{why}. {NONE_OFFERED}");
            return vec![Check::new(format!("names: {HOMES}"), State::Warn, said)];
        }
    };
    let many = found.len() > 1;
    found
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let name = if many {
                format!("{EARLIER} {}", i + 1)
            } else {
                EARLIER.to_owned()
            };
            Check::new(format!("names: {name}"), State::Warn, ORPHAN)
                .action(&one(&o.fingerprint))
                .more(vec![
                    format!("{EARLIER}: {}", or_unnamed(&o.common_name)),
                    format!("valid from {}", o.valid_from),
                    format!("SHA-256 {}", o.fingerprint),
                    "trusted in the System keychain; no doze home that is known here has its key"
                        .into(),
                ])
        })
        .collect()
}

fn or_unnamed(cn: &str) -> String {
    if cn.is_empty() {
        "a doze root".into()
    } else {
        cn.to_owned()
    }
}

/// What doctor calls the line that says a file of the homes here could not be read.
pub const HOMES: &str = "doze homes";

/// What follows from that.
const NONE_OFFERED: &str = "Until it can be, doze does not say whether an earlier certificate is left over, and removes none.";

/// What doctor calls a leftover root.
pub const EARLIER: &str = "earlier certificate";

/// The command that removes a leftover root by hand (`doze doctor --fix` removes every one).
pub const FORGET: &str = "doze trust --forget";

/// What doctor says of a leftover root. A home in the temporary folder is written down nowhere
/// ([`doze_names::known_homes`]), so one of those may have the key.
pub const ORPHAN: &str = "An earlier doze certificate is still trusted, and no doze home that is known here has its key. \
     Remove it to tidy up, unless you use a doze home in a temporary folder: it may be that one's.";

/// The repair's part for https: the script, and whether the authority must be made before it runs. `None` when there
/// is nothing to do or it cannot be done here (a broken authority is said by the domains' part and by the check).
pub fn plan(m: &Machine) -> Option<(Plan, bool)> {
    if !applies(m) {
        return None;
    }
    let os = m.setup.os;
    match Https::probe(m) {
        Https::Trusted(..) | Https::Broken(_) => None,
        Https::Untrusted(ca) => {
            doze_names::setup::trust::https_plan(os, m.home(), Some(&ca)).map(|p| (p, false))
        }
        Https::Missing => {
            doze_names::setup::trust::https_plan(os, m.home(), None).map(|p| (p, true))
        }
    }
}

/// Whether https for the zone needs nothing done.
pub fn set_up(m: &Machine) -> bool {
    check(m).is_none_or(|c| c.state != State::Fail)
}
