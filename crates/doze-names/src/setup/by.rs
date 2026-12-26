//! Which program the setup is run from, for the two things that differ: the commands its words name, and whether it
//! puts its own copy of the network daemon over another program's of the same version.
//!
//! The setup itself is one (one daemon, one repair helper, one resolver route), whichever program made it.

use super::shell_quote;
use std::path::Path;

/// The program running setup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum By {
    /// doze: its command line or its app.
    #[default]
    Doze,
    /// The containers engine's own command, `dzc`, on a machine that may have no doze.
    Containers,
}

impl By {
    /// The command that sets the `.doze` names up.
    #[must_use]
    pub fn fix_names(self) -> &'static str {
        match self {
            By::Doze => "doze dns-setup",
            By::Containers => "dzc doctor",
        }
    }

    /// The command that has this machine trust https:// for the names (with the zone's setup, one password).
    #[must_use]
    pub fn fix_https(self) -> &'static str {
        match self {
            By::Doze => "doze doctor --fix",
            By::Containers => "dzc doctor",
        }
    }

    /// The command that replaces an authority that cannot be used, `home`'s.
    #[must_use]
    pub fn fix_rotate(self, home: &Path) -> String {
        match self {
            By::Doze => "doze trust --rotate".to_owned(),
            By::Containers => {
                let ca = crate::ca::ca_dir(home).display().to_string();
                let broken = shell_quote(&format!("{ca}.broken"));
                format!("mv {} {broken} && dzc doctor", shell_quote(&ca))
            }
        }
    }

    /// Its word in the network daemon's job, which says who set the names up.
    pub(crate) fn word(self) -> &'static str {
        match self {
            By::Doze => "doze",
            By::Containers => "dzc",
        }
    }

    /// Whether a daemon of the same version that is another build of its code is replaced by this program's.
    ///
    /// Two builds of one version cannot be told older from newer (`crate::helper_build` is an identity, not an order).
    /// doze replaces it: an upgraded doze otherwise leaves yesterday's daemon running. `dzc` leaves it, or the two
    /// would put each other's back in turn, a password each time.
    #[must_use]
    pub fn replaces_other_builds(self) -> bool {
        self == By::Doze
    }

    /// Said beside the check while the daemon that runs is from an older version.
    pub(crate) fn older_netd(self) -> &'static str {
        match self {
            By::Doze => super::OLDER_NETD,
            By::Containers => OLDER_NETD_DZC,
        }
    }

    /// Said beside the check while the daemon that runs is another build, where that is replaced.
    pub(crate) fn older_build(self) -> &'static str {
        match self {
            By::Doze => super::OLDER_BUILD,
            By::Containers => OLDER_BUILD_DZC,
        }
    }
}

const OLDER_NETD_DZC: &str = "the network daemon is from an older version: dzc doctor installs this one (one password); \
     until then http:// and https:// to a name may need its port";

const OLDER_BUILD_DZC: &str =
    "the network daemon cannot be read: dzc doctor installs it again (one password)";
