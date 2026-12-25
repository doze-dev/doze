//! What a person is told of the machine's own ranges that the engine's networks overlap: of the range new networks take
//! their addresses from, which can be moved, and of networks made before, which stay where they are when it moves.

use crate::docker::CONTEXT;
use crate::invocation::Invocation;
use crate::settings::Note;
use doze_containers_proto::control::{Overlap, SettingsView};
use doze_runspec::net::Cidr;

/// Ranges to move to, the first that is free: three private ones that few machines use.
const FREE: [&str; 3] = ["10.210.0.0/16", "172.30.0.0/16", "192.168.240.0/20"];

/// The sentences for what is overlapped.
pub(crate) fn notes(v: &SettingsView, inv: &Invocation) -> Vec<Note> {
    let (range, networks): (Vec<&Overlap>, Vec<&Overlap>) = v
        .overlaps
        .iter()
        .partition(|o| meets(&v.address_pool, &o.subnet));
    let mut out = Vec::new();
    if let Some(what) = said(&range) {
        out.push(warns(format!(
            "Overlaps {what}: traffic to one of the two goes astray."
        )));
        let to = FREE.iter().find(|to| is_free(to, v));
        let to = to.copied().unwrap_or("<a range nothing here uses>");
        out.push(tells(format!(
            "Move it: {}",
            inv.cmd(&format!("settings addresses {to}"))
        )));
    }
    if let Some(what) = said(&networks) {
        out.push(warns(format!(
            "A network made earlier overlaps {what}: traffic to one of the two goes astray."
        )));
        out.push(tells(format!(
            "Moving the range leaves it where it is. Remove the networks nothing uses: {} && docker --context \
             {CONTEXT} network prune",
            inv.cmd("context")
        )));
        if networks
            .iter()
            .any(|o| meets(&v.address_pool_default, &o.subnet))
        {
            out.push(tells(
                "Still there after that: it is the engine's default network, which cannot be removed.".to_owned(),
            ));
        }
    }
    out
}

/// `en0 (192.168.29.0/24) and 2 more`; `None` of none.
fn said(of: &[&Overlap]) -> Option<String> {
    let first = of.first()?;
    let more = match of.len() - 1 {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    Some(format!("{} ({}){more}", first.interface, first.subnet))
}

/// Whether two ranges share an address. One that cannot be read is taken to: the range is what a person can move.
fn meets(a: &str, b: &str) -> bool {
    match (a.parse::<Cidr>(), b.parse::<Cidr>()) {
        (Ok(a), Ok(b)) => a.overlaps(&b),
        _ => true,
    }
}

/// Whether the range could move to `to`: it is not where the range is, and overlaps none that is overlapped now. The
/// engine looks at all the machine's ranges when it is moved.
fn is_free(to: &str, v: &SettingsView) -> bool {
    !meets(to, &v.address_pool) && !v.overlaps.iter().any(|o| meets(to, &o.subnet))
}

fn warns(text: String) -> Note {
    Note { warns: true, text }
}

fn tells(text: String) -> Note {
    Note { warns: false, text }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(pool: &str, overlaps: &[(&str, &str)]) -> Vec<String> {
        let overlap = |(interface, subnet): &(&str, &str)| Overlap {
            subnet: (*subnet).into(),
            interface: (*interface).into(),
        };
        let v = SettingsView {
            address_pool: pool.into(),
            address_pool_default: "172.16.0.0/12".into(),
            overlaps: overlaps.iter().map(overlap).collect(),
            ..SettingsView::default()
        };
        let notes = notes(&v, &Invocation::DOZE);
        notes.into_iter().map(|n| n.text).collect()
    }

    const PRUNE: &str = "Moving the range leaves it where it is. Remove the networks nothing uses: \
                         doze containers context && docker --context doze network prune";

    #[test]
    fn a_range_that_overlaps_is_moved_to_one_that_does_not() {
        assert_eq!(
            of("172.16.0.0/12", &[("utun4", "172.20.4.0/24")]),
            [
                "Overlaps utun4 (172.20.4.0/24): traffic to one of the two goes astray.",
                "Move it: doze containers settings addresses 10.210.0.0/16",
            ]
        );
        // Not to where it is.
        let said = of("10.210.0.0/16", &[("utun4", "10.210.4.0/24")]);
        assert!(said[1].ends_with(" 172.30.0.0/16"), "{said:?}");
        // Nor to what something else has.
        let ranges = [("utun4", "10.0.0.0/8"), ("utun5", "172.30.0.0/24")];
        let said = of("10.200.0.0/16", &ranges);
        assert!(said[1].ends_with(" 192.168.240.0/20"), "{said:?}");
    }

    #[test]
    fn a_network_made_earlier_is_not_moved_with_the_range() {
        assert_eq!(
            of("172.16.0.0/12", &[("en0", "192.168.29.0/24")]),
            [
                "A network made earlier overlaps en0 (192.168.29.0/24): traffic to one of the two goes astray.",
                PRUNE,
            ]
        );
    }

    #[test]
    fn the_default_network_stays_when_the_range_was_moved() {
        let said = of("10.210.0.0/16", &[("en0", "172.17.0.0/24")]);
        assert_eq!(said.len(), 3, "{said:?}");
        assert!(said[2].contains("default network"), "{said:?}");
    }

    #[test]
    fn both_are_told_apart() {
        let both = [
            ("en0", "192.168.29.0/24"),
            ("utun4", "172.20.4.0/24"),
            ("utun5", "172.21.4.0/24"),
        ];
        let said = of("172.16.0.0/12", &both);
        assert!(said[0].starts_with("Overlaps utun4 (172.20.4.0/24) and 1 more:"));
        assert!(said[2].starts_with("A network made earlier overlaps en0 (192.168.29.0/24):"));
        assert!(of("172.16.0.0/12", &[]).is_empty());
    }
}
