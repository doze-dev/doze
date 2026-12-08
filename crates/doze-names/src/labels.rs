//! The extra names a container asks for with its `dev.doze.domains` label (`api.containers.doze,docs.containers.doze@8080`),
//! and the rule that says which it may have. The containers engine reads the label; the rule is the zone's, so it is
//! here, once.
//!
//! The rule: a name under `containers.doze` (first come among containers), or under the container's own name. Nothing
//! else: not a stack's names, not an apex (`aws.doze`), not `containers.doze` itself (the index of what runs), so a
//! label can never take what another stack or a doze service answers for. No `*`: every name already answers the
//! names under it. What the engine adds: a name under ANOTHER container's own name is that container's, and a name
//! another program holds is refused with its holder named.

use crate::{SUFFIX, normalize};

/// The label.
pub const DOMAINS_LABEL: &str = "dev.doze.domains";

/// Where the containers engine names containers: every name a label may ask for is under it, or under the
/// container's own name (which is under it too, for a container the engine names).
pub const CONTAINERS_ZONE: &str = "containers.doze";

/// The most names one label is read for.
pub const LABEL_NAMES_MOST: usize = 16;

/// One name a label asks for: the name, the container port its `http://` goes to when `@port` says, and why it may
/// not be had, when it may not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    /// The name as written, made lowercase (or the entry as written, when it is no name).
    pub host: String,
    /// The port after `@`.
    pub port: Option<u16>,
    /// Why not, in words; `None`: the rule allows it.
    pub refused: Option<String>,
}

/// The names a label's value asks for, in order, each judged by the rule. `own` is the container's own name, when
/// it has one. An entry past [`LABEL_NAMES_MOST`] is not read; one refusal says so.
// fuzz:parser fuzz_label
pub fn label_names(value: &str, own: Option<&str>) -> Vec<Asked> {
    let mut out = Vec::new();
    for (i, entry) in value
        .split(',')
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .enumerate()
    {
        if i == LABEL_NAMES_MOST {
            out.push(Asked {
                host: entry.chars().take(80).collect(),
                port: None,
                refused: Some(format!(
                    "{DOMAINS_LABEL} names at most {LABEL_NAMES_MOST}; the rest are not read"
                )),
            });
            break;
        }
        out.push(one(entry, own.map(normalize).as_deref()));
    }
    out
}

fn one(entry: &str, own: Option<&str>) -> Asked {
    let (name, port) = match entry.rsplit_once('@') {
        Some((n, p)) => (n.trim(), Some(p.trim())),
        None => (entry, None),
    };
    let host = normalize(name);
    let refuse = |why: String| Asked {
        host: host.chars().take(253).collect(),
        port: None,
        refused: Some(why),
    };
    let port = match port.map(str::parse::<u16>) {
        None => None,
        Some(Ok(p)) if p > 0 => Some(p),
        Some(_) => return refuse(format!("{entry}: the port after @ must be 1 to 65535")),
    };
    if host.starts_with("*.") || host == "*" {
        return refuse(format!(
            "{host}: no * needed: every name already answers the names under it"
        ));
    }
    if let Err(why) = check_name(&host) {
        return refuse(format!("{host}: {why}"));
    }
    if host == CONTAINERS_ZONE {
        return refuse(format!(
            "{host}: it is the index of what runs, no container's"
        ));
    }
    let under = |parent: &str| host == parent || host.ends_with(&format!(".{parent}"));
    let in_zone = host.ends_with(&format!(".{CONTAINERS_ZONE}"));
    if !(in_zone || own.is_some_and(under)) {
        let own = own.map_or(String::new(), |o| format!(" ({o})"));
        return refuse(format!(
            "{host}: a label may name only names under {CONTAINERS_ZONE} or under the container's own name{own}"
        ));
    }
    Asked {
        host,
        port,
        refused: None,
    }
}

/// Whether `host` is a name in the zone that DNS can carry: labels of 1 to 63 bytes of `[a-z0-9-]`, no dash at
/// either end of one, at most 253 bytes in all, ending in `.doze`.
fn check_name(host: &str) -> Result<(), &'static str> {
    if host.len() > 253 {
        return Err("longer than a name may be (253 bytes)");
    }
    if !host.ends_with(&format!(".{SUFFIX}")) {
        return Err("not a .doze name");
    }
    for label in host.split('.') {
        let ok = (1..=63).contains(&label.len())
            && label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !label.starts_with('-')
            && !label.ends_with('-');
        if !ok {
            return Err("not a name: each part is 1 to 63 of a-z, 0-9 and -, no - at either end");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    fn allowed(v: &str, own: Option<&str>) -> Vec<(String, Option<u16>)> {
        label_names(v, own)
            .into_iter()
            .filter(|a| a.refused.is_none())
            .map(|a| (a.host, a.port))
            .collect()
    }

    #[test]
    fn names_under_the_containers_zone_or_the_own_name_are_allowed_with_their_port() {
        let got = allowed(
            " API.containers.doze , docs.containers.doze@8080,v2.web.containers.doze,web.containers.doze@3000",
            Some("web.containers.doze"),
        );
        assert_eq!(
            got,
            vec![
                ("api.containers.doze".into(), None),
                ("docs.containers.doze".into(), Some(8080)),
                ("v2.web.containers.doze".into(), None),
                ("web.containers.doze".into(), Some(3000)),
            ]
        );
        // A stack's container is named by its stack: names under its own name are its.
        assert_eq!(
            allowed("admin.search.shop.doze", Some("search.shop.doze")),
            vec![("admin.search.shop.doze".into(), None)]
        );
    }

    #[test]
    fn stacks_apexes_the_index_and_other_zones_are_refused_in_words() {
        for (v, says) in [
            ("api.shop.doze", "only names under containers.doze"),
            ("aws.doze", "only names under containers.doze"),
            ("containers.doze", "the index of what runs"),
            ("example.com", "not a .doze name"),
            ("*.containers.doze", "no * needed"),
            ("a_b.containers.doze", "not a name"),
            ("-a.containers.doze", "not a name"),
            ("a.containers.doze@0", "1 to 65535"),
            ("a.containers.doze@http", "1 to 65535"),
            ("a.containers.doze@70000", "1 to 65535"),
        ] {
            let got = label_names(v, Some("web.containers.doze"));
            assert_eq!(got.len(), 1, "{v}");
            let why = got[0].refused.clone().unwrap_or_default();
            assert!(why.contains(says), "{v}: {why}");
        }
        let long = format!("{}.containers.doze", "a".repeat(64));
        assert!(label_names(&long, None)[0].refused.is_some());
    }

    #[test]
    fn at_most_sixteen_names_are_read_and_the_seventeenth_says_so() {
        let v: Vec<String> = (0..20).map(|i| format!("n{i}.containers.doze")).collect();
        let got = label_names(&v.join(","), None);
        assert_eq!(got.len(), LABEL_NAMES_MOST + 1);
        assert!(
            got[LABEL_NAMES_MOST]
                .refused
                .as_deref()
                .unwrap()
                .contains("at most 16")
        );
        assert!(got[..LABEL_NAMES_MOST].iter().all(|a| a.refused.is_none()));
        assert!(label_names(" , ,", None).is_empty());
    }
}
