use serde::{Deserialize, Serialize};

use crate::Error;

/// A Linux capability, by its kernel number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Capability(u8);

/// Every capability up to Linux 5.9, indexed by its number.
const ALL: [&str; 41] = [
    "CAP_CHOWN",
    "CAP_DAC_OVERRIDE",
    "CAP_DAC_READ_SEARCH",
    "CAP_FOWNER",
    "CAP_FSETID",
    "CAP_KILL",
    "CAP_SETGID",
    "CAP_SETUID",
    "CAP_SETPCAP",
    "CAP_LINUX_IMMUTABLE",
    "CAP_NET_BIND_SERVICE",
    "CAP_NET_BROADCAST",
    "CAP_NET_ADMIN",
    "CAP_NET_RAW",
    "CAP_IPC_LOCK",
    "CAP_IPC_OWNER",
    "CAP_SYS_MODULE",
    "CAP_SYS_RAWIO",
    "CAP_SYS_CHROOT",
    "CAP_SYS_PTRACE",
    "CAP_SYS_PACCT",
    "CAP_SYS_ADMIN",
    "CAP_SYS_BOOT",
    "CAP_SYS_NICE",
    "CAP_SYS_RESOURCE",
    "CAP_SYS_TIME",
    "CAP_SYS_TTY_CONFIG",
    "CAP_MKNOD",
    "CAP_LEASE",
    "CAP_AUDIT_WRITE",
    "CAP_AUDIT_CONTROL",
    "CAP_SETFCAP",
    "CAP_MAC_OVERRIDE",
    "CAP_MAC_ADMIN",
    "CAP_SYSLOG",
    "CAP_WAKE_ALARM",
    "CAP_BLOCK_SUSPEND",
    "CAP_AUDIT_READ",
    "CAP_PERFMON",
    "CAP_BPF",
    "CAP_CHECKPOINT_RESTORE",
];

/// Docker's default set, in Docker's order.
const DEFAULT: [&str; 14] = [
    "CAP_CHOWN",
    "CAP_DAC_OVERRIDE",
    "CAP_FSETID",
    "CAP_FOWNER",
    "CAP_MKNOD",
    "CAP_NET_RAW",
    "CAP_SETGID",
    "CAP_SETUID",
    "CAP_SETFCAP",
    "CAP_SETPCAP",
    "CAP_NET_BIND_SERVICE",
    "CAP_SYS_CHROOT",
    "CAP_KILL",
    "CAP_AUDIT_WRITE",
];

impl Capability {
    /// The kernel's number for it (`CAP_CHOWN` is 0).
    #[must_use]
    pub fn number(self) -> u8 {
        self.0
    }

    /// Its name with the `CAP_` prefix.
    #[must_use]
    pub fn name(self) -> &'static str {
        ALL.get(usize::from(self.0))
            .copied()
            .unwrap_or("CAP_UNKNOWN")
    }

    fn named(name: &str) -> Option<Self> {
        let at = ALL.iter().position(|known| *known == name)?;
        u8::try_from(at).ok().map(Self)
    }

    /// Every capability, in number order.
    #[must_use]
    pub fn all() -> Vec<Self> {
        (0u8..).take(ALL.len()).map(Self).collect()
    }

    /// The 14 a container gets by default, in Docker's order.
    #[must_use]
    pub fn defaults() -> Vec<Self> {
        DEFAULT
            .iter()
            .filter_map(|name| Self::named(name))
            .collect()
    }
}

/// One side of `--cap-add` or `--cap-drop` after normalising.
#[derive(PartialEq)]
enum Named {
    All,
    One(Capability),
}

/// Upper-cases, adds `CAP_` if it is missing, and looks the name up. `ALL` stands for every capability.
fn normalise(names: &[String], list: &str) -> Result<Vec<Named>, Error> {
    names
        .iter()
        .map(|raw| {
            let upper = raw.to_uppercase();
            if upper == "ALL" {
                return Ok(Named::All);
            }
            let full = if upper.starts_with("CAP_") {
                upper
            } else {
                format!("CAP_{upper}")
            };
            Capability::named(&full).map(Named::One).ok_or_else(|| {
                Error::invalid(format!("invalid {list}: unknown capability: {full:?}"))
            })
        })
        .collect()
}

/// The capabilities of a container, by Moby's `TweakCapabilities`.
///
/// Privileged gives all (and ignores the lists). `--cap-add ALL` gives all but the dropped ones. `--cap-drop ALL`
/// gives exactly the added ones. Otherwise the defaults lose the dropped ones and then gain the added ones, so a
/// capability both added and dropped is kept. Each capability appears once.
///
/// # Errors
/// A name that is not a capability: `invalid CapAdd: unknown capability: "CAP_FOO"`.
pub fn capabilities(
    privileged: bool,
    add: &[String],
    drop: &[String],
) -> Result<Vec<Capability>, Error> {
    if privileged {
        return Ok(Capability::all());
    }
    let (drop, add) = (normalise(drop, "CapDrop")?, normalise(add, "CapAdd")?);
    let dropped = |cap: &Capability| drop.contains(&Named::One(*cap));
    let added = add.iter().filter_map(|named| match named {
        Named::One(cap) => Some(*cap),
        Named::All => None,
    });
    let listed: Vec<Capability> = if add.contains(&Named::All) {
        Capability::all()
            .into_iter()
            .filter(|c| !dropped(c))
            .collect()
    } else if drop.contains(&Named::All) {
        added.collect()
    } else {
        let kept = Capability::defaults().into_iter().filter(|c| !dropped(c));
        kept.chain(added).collect()
    };
    let mut once = Vec::with_capacity(listed.len());
    for cap in listed {
        if !once.contains(&cap) {
            once.push(cap);
        }
    }
    Ok(once)
}

/// The five capability sets of the container's first process.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CapabilitySets {
    /// The limit on what the process can ever gain.
    pub bounding: Vec<Capability>,
    /// What it can use now.
    pub effective: Vec<Capability>,
    /// What it may make effective.
    pub permitted: Vec<Capability>,
    /// What survives `execve` of a file with inheritable bits. Always empty, as in Moby since 20.10.14.
    pub inheritable: Vec<Capability>,
    /// What survives `execve` for a non-root user. Always empty: Docker has no option for it.
    pub ambient: Vec<Capability>,
}

/// Spreads a capability list over the sets as Moby's `SetCapabilities` does: root gets it as bounding, effective
/// and permitted; any other user gets it as bounding only, which is what `execve` would leave them with.
#[must_use]
pub fn capability_sets(caps: &[Capability], uid: u32) -> CapabilitySets {
    let own = || caps.to_vec();
    if uid == 0 {
        CapabilitySets {
            bounding: own(),
            effective: own(),
            permitted: own(),
            ..CapabilitySets::default()
        }
    } else {
        CapabilitySets {
            bounding: own(),
            ..CapabilitySets::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(privileged: bool, add: &[&str], drop: &[&str]) -> Vec<&'static str> {
        let own = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        capabilities(privileged, &own(add), &own(drop))
            .unwrap()
            .into_iter()
            .map(Capability::name)
            .collect()
    }

    #[test]
    fn the_default_fourteen() {
        assert_eq!(names(false, &[], &[]), DEFAULT);
        assert_eq!(Capability::all().len(), 41);
        assert_eq!(Capability::named("CAP_SYS_ADMIN").unwrap().number(), 21);
        assert_eq!(
            Capability::named("CAP_CHECKPOINT_RESTORE")
                .unwrap()
                .number(),
            40
        );
    }

    #[test]
    fn add_and_drop_in_any_spelling() {
        let got = names(
            false,
            &["net_admin", "CAP_SYS_TIME"],
            &["Mknod", "cap_chown"],
        );
        assert_eq!(got.len(), 14);
        assert!(got.ends_with(&["CAP_NET_ADMIN", "CAP_SYS_TIME"]));
        assert!(!got.contains(&"CAP_MKNOD") && !got.contains(&"CAP_CHOWN"));
        assert_eq!(names(false, &["CHOWN"], &[]).len(), 14);
        assert!(names(false, &["CHOWN"], &["CHOWN"]).contains(&"CAP_CHOWN"));
    }

    #[test]
    fn all_on_either_side() {
        assert_eq!(
            names(false, &["NET_BIND_SERVICE"], &["ALL"]),
            ["CAP_NET_BIND_SERVICE"]
        );
        assert!(names(false, &[], &["all"]).is_empty());
        let most = names(false, &["ALL"], &["SYS_ADMIN"]);
        assert_eq!(most.len(), 40);
        assert!(!most.contains(&"CAP_SYS_ADMIN"));
        assert_eq!(names(false, &["ALL"], &["ALL"]).len(), 41);
        assert_eq!(names(true, &["BOGUS"], &["ALL"]).len(), 41);
    }

    #[test]
    fn unknown_names_fail() {
        let err = capabilities(false, &["cap_foo".to_owned()], &[]).unwrap_err();
        assert_eq!(
            err.to_string(),
            "invalid CapAdd: unknown capability: \"CAP_FOO\""
        );
        assert!(capabilities(false, &[], &["nope".to_owned()]).is_err());
    }

    #[test]
    fn a_non_root_user_gets_only_the_bounding_set() {
        let caps = Capability::defaults();
        let root = capability_sets(&caps, 0);
        assert_eq!(
            (
                root.bounding.len(),
                root.effective.len(),
                root.permitted.len()
            ),
            (14, 14, 14)
        );
        assert!(root.inheritable.is_empty() && root.ambient.is_empty());
        let user = capability_sets(&caps, 1000);
        assert_eq!(user.bounding.len(), 14);
        assert!(user.effective.is_empty() && user.permitted.is_empty() && user.ambient.is_empty());
    }
}
