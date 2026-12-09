use super::*;

#[test]
fn machine_items_group_by_section() {
    let part = |sec: &str, name: &str, ok, fix: &str| MachinePart {
        section: sec.into(),
        name: name.into(),
        ok,
        text: String::new(),
        fix: fix.into(),
        attention: false,
    };
    let parts = [
        part("names", "resolver route", true, ""),
        part("names", "network", false, "doze dns-setup"),
        part("domains", "route dev.acme.com", false, "doze trust"),
    ];
    let items = machine_items(&parts, false, 3, 0);
    assert_eq!(items.len(), 3);
    assert_eq!(
        (items[0].fixes[0].kind, items[0].fixes[0].text.as_str()),
        (FixKind::Copy, "doze dns-setup")
    );
    assert_eq!(
        (items[2].title.as_str(), items[2].fixes[0].kind),
        ("3 things left behind", FixKind::Clean)
    );
    let got = machine_items(&parts, true, 0, 2);
    assert_eq!(
        (got[0].fixes[0].kind, got.last().unwrap().id.as_str()),
        (FixKind::Repair, "leftdata")
    );
    // Where the app can ask: one item for everything, a part to tidy counted in, one password.
    let mut more = parts.to_vec();
    more.push(MachinePart {
        attention: true,
        ok: true,
        ..part(
            "names",
            "earlier certificate",
            true,
            "doze trust --forget ab",
        )
    });
    let one = machine_items(&more, true, 0, 0);
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].title, "Doze needs to fix 3 things on this Mac");
    assert_eq!(one[0].fixes[0].label, "Fix (one password)");
}
