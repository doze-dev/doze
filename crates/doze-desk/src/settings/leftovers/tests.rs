//! Left behind, against made-up machines: a temporary home, `ps` text, a resolver folder of its own. Nothing here
//! reads or touches the real machine's processes, routes or keychain.

use std::sync::Arc;

use super::*;
use crate::settings::record::Record;
use crate::view::StackView;

const PS: &str = "  101     1 Fri Nov  6 20:00:00 2026 /usr/local/bin/doze __daemon --config /gone/doze.hcl\n\
  102     1 Fri Nov  6 20:01:00 2026 /x/.doze/modules/doze/valkey/1.0.0/bin/valkey-plugin --serve\n\
  103   101 Fri Nov  6 20:02:00 2026 /x/.doze/modules/doze/valkey/1.0.0/bin/valkey-plugin --serve\n\
  104     1 Fri Nov  6 20:03:00 2026 /bin/zsh -l\n\
  garbage line\n";

struct World {
    _home: tempfile::TempDir,
    home: std::path::PathBuf,
    resolver: tempfile::TempDir,
}

fn world() -> World {
    let home = tempfile::tempdir().unwrap();
    let h = home.path().to_path_buf();
    // A listed stack, an orphan folder with some data, and the authority.
    std::fs::create_dir_all(h.join("projects/shop")).unwrap();
    std::fs::write(h.join("projects/shop/project.json"), "{}").unwrap();
    std::fs::create_dir_all(h.join("projects/old/data")).unwrap();
    std::fs::write(h.join("projects/old/data/x"), vec![0_u8; 2048]).unwrap();
    std::fs::create_dir_all(h.join("ca")).unwrap();
    std::fs::write(h.join("ca/root.crt"), "x").unwrap();
    let rec = serde_json::json!({"stale.test": ["/nowhere"], "elsewhere.test": ["/nowhere"]});
    std::fs::write(h.join("routes.json"), rec.to_string()).unwrap();
    let resolver = tempfile::tempdir().unwrap();
    std::fs::write(resolver.path().join("stale.test"), ours()).unwrap();
    std::fs::write(
        resolver.path().join("elsewhere.test"),
        "nameserver 10.0.0.1\n",
    )
    .unwrap();
    World {
        _home: home,
        home: h,
        resolver,
    }
}

/// A route file as doze writes one: to this zone's resolver, on its port.
pub(super) fn ours() -> String {
    let addr = doze_names::resolver_addr();
    let port = addr.rsplit_once(':').map_or("53", |(_, p)| p).to_owned();
    format!("nameserver 127.0.0.1\nport {port}\n")
}

/// The record under a test home, its route files in a folder of its own.
pub(super) fn routes_of(
    home: &std::path::Path,
    resolver: &std::path::Path,
) -> doze_names::routes::Routes {
    doze_names::routes::Routes::with_resolver_dir(home, resolver)
}

/// Whether the record still lists a domain.
fn recorded(home: &std::path::Path, d: &str) -> bool {
    doze_names::routes::Routes::open(home)
        .recorded()
        .iter()
        .any(|x| x == d)
}

/// The machine with the `.doze` names off, so an authority no project needs is left behind.
fn look(w: &World, trusted: bool) -> Machine {
    look_zone(w, trusted, false)
}

fn look_zone(w: &World, trusted: bool, zone_on: bool) -> Machine {
    let mut st = StackView::new(crate::StackKey::new(w.home.join("projects/shop")));
    st.dir = "/work/shop".into();
    st.instances = Arc::new(Vec::new());
    let routes = routes_of(&w.home, w.resolver.path());
    let mut m = gather_with(&[st], PS, &routes, zone_on, &|_| trusted);
    m.admin = true;
    m
}

#[test]
fn ps_reads_as_go_read_it() {
    let ps = gather::parse_ps(PS);
    assert_eq!(ps.len(), 4);
    assert_eq!(ps[0].since, "Nov 6 20:00");
    assert_eq!(ps[0].daemon, "/gone/doze.hcl");
    assert_eq!(
        ps[1].exe,
        "/x/.doze/modules/doze/valkey/1.0.0/bin/valkey-plugin"
    );
    assert!(gather::parse_ps("1 2 3").is_empty());
}

#[test]
fn finds_what_no_stack_holds() {
    let w = world();
    let items = find(&look(&w, false));
    let ids: Vec<&str> = items.iter().map(|l| l.id.as_str()).collect();
    // The daemon for a gone doze.hcl; the plugin whose daemon died (ppid 1), not the one still parented, not zsh; the
    // unlisted folder; the route that is doze's, not the one that points elsewhere; the authority nothing uses.
    assert_eq!(ids.len(), 5, "{ids:?}");
    assert_eq!(ids[0], "pid:101");
    assert_eq!(
        items[0].what,
        "a stack's daemon, for a doze.hcl that is gone"
    );
    assert_eq!(ids[1], "pid:102");
    assert_eq!(items[1].what, "valkey-plugin, whose daemon is gone");
    assert!(
        ids[2].starts_with("dir:")
            && std::path::Path::new(ids[2].trim_start_matches("dir:")).ends_with("projects/old")
    );
    assert!(items[2].danger && items[2].detail.ends_with("· 2 KB"));
    assert_eq!(ids[3], "route:stale.test");
    assert_eq!(items[3].action, "Remove (one password)");
    assert_eq!(ids[4], "ca:");
    assert_eq!(
        items[4].detail.rsplit(" · ").next(),
        Some("not trusted; its files only")
    );
    assert!(
        items[4].danger,
        "the authority is asked on its own, never part of Clean up"
    );
    assert_eq!(counts(&items), (3, 2));
    assert_eq!(
        summary(&items),
        "5 things stacks left behind, out of step with doze"
    );
    assert_eq!(
        kinds(&items),
        ["daemon", "engine", "state", "route", "authority"]
    );
}

#[test]
fn clean_up_leaves_data_and_asks_once_for_the_routes() {
    let w = world();
    let mut hands = Record::default();
    let done = clear_all(&look(&w, true), &mut hands);
    assert!(!done.bad, "{done:?}");
    assert_eq!(done.said, "cleaned up what was left behind");
    let admin: Vec<&String> = hands
        .asked
        .iter()
        .filter(|a| a.starts_with("admin"))
        .collect();
    // Every route in one prompt; the authority is never part of Clean up (it is asked on its own).
    assert_eq!(admin.len(), 1, "{:?}", hands.asked);
    assert!(
        !hands
            .asked
            .iter()
            .any(|a| a.contains("certificate") || a.ends_with("/ca")),
        "{:?}",
        hands.asked
    );
    assert!(hands.asked.contains(&"term 101".to_owned()));
    assert!(hands.asked.contains(&"term 102".to_owned()));
    assert!(
        !hands.asked.iter().any(|a| a.contains("projects/old")),
        "data is never cleaned up"
    );
    assert!(!recorded(&w.home, "stale.test"));
}

#[test]
fn one_at_a_time_and_only_while_it_is_still_left_behind() {
    let w = world();
    let m = look(&w, false);
    let mut hands = Record::default();
    let old = find(&m).into_iter().find(|l| l.kind == "state").unwrap();
    let done = clear(&old.id, &m, &mut hands);
    assert!(done.said.starts_with("deleted "), "{done:?}");
    // A pid that is not a leftover is never stopped.
    let done = clear("pid:104", &m, &mut hands);
    assert!(done.bad && done.said.contains("no longer left behind"));
    assert!(!hands.asked.iter().any(|a| a.contains("104")));
    // A listed stack's folder is never a leftover.
    let listed = format!("dir:{}", w.home.join("projects/shop").display());
    assert!(clear(&listed, &m, &mut hands).bad);
    // A cancelled prompt removes nothing and says so.
    let mut no = Record {
        cancel: true,
        ..Record::default()
    };
    let done = clear("route:stale.test", &m, &mut no);
    assert_eq!(done.said, "cancelled; nothing was removed");
    assert!(recorded(&w.home, "stale.test"));
}

#[test]
fn without_a_prompt_the_machine_parts_say_how() {
    let w = world();
    let mut m = look(&w, true);
    m.admin = false;
    let items = find(&m);
    assert_eq!(
        items.iter().find(|l| l.kind == "route").unwrap().action,
        "Remove"
    );
    let done = clear("route:stale.test", &m, &mut Record::default());
    assert!(done.bad && done.said.contains("doze doctor --fix"));
}

#[test]
fn a_shown_clean_up_touches_only_what_it_showed() {
    let w = world();
    let m = look(&w, true);
    let all = chosen("all", &m);
    assert!(all.contains(&"pid:101".to_owned()), "{all:?}");
    assert!(
        !all.iter().any(|id| id.starts_with("dir:")),
        "data is never in Clean up"
    );
    // Shown: one process only. A process, routes or the authority found since are not touched.
    let mut hands = Record::default();
    let done = clear_these(&["pid:101".into(), "pid:102".into()], &m, &mut hands);
    assert!(!done.bad, "{done:?}");
    assert!(hands.asked.contains(&"term 101".to_owned()));
    assert!(hands.asked.contains(&"term 102".to_owned()));
    assert!(
        !hands.asked.iter().any(|a| a.starts_with("admin")),
        "nothing shown asked for root: {:?}",
        hands.asked
    );
    let mut none = Record::default();
    assert_eq!(
        clear_these(&[], &m, &mut none).said,
        "nothing was left behind to clear"
    );
    assert!(none.asked.is_empty());
}

/// With the .doze names on, the authority serves every name over https: it is never left behind, so neither Clean up
/// nor its plan touches a working, trusted authority, even with no stack declaring a domain (2026-11-28: Clean up
/// deleted it and its trust, and https:// names failed until it was made and trusted again).
#[test]
fn the_names_authority_is_never_left_behind() {
    let w = world();
    let m = look_zone(&w, true, true);
    assert!(
        !find(&m).iter().any(|l| l.kind == "authority"),
        "{:?}",
        find(&m)
    );
    assert!(
        !plan_clear("all", &m)
            .iter()
            .any(|p| p.what().contains("certificate authority")),
        "Clean up plans nothing for the authority"
    );
    let mut hands = Record::default();
    let done = clear_all(&m, &mut hands);
    assert!(!done.bad, "{done:?}");
    assert!(
        !hands
            .asked
            .iter()
            .any(|a| a.contains("certificate") || a.contains("/ca")),
        "{:?}",
        hands.asked
    );
    let done = clear("ca:", &m, &mut hands);
    assert!(
        done.bad && done.said.contains("no longer left behind"),
        "{done:?}"
    );
}

/// With the names off and no domain, the authority is a leftover; clearing it removes the admin trust setting first,
/// as the person, where macOS can ask (never as root, where it is refused), then deletes this home's roots by
/// fingerprint as root, then its files. Only this home's: never by the name every doze root shares, never another
/// home's fingerprint. A cancelled macOS dialog stops it before anything is deleted.
#[test]
fn clearing_the_authority_untrusts_it_as_the_person_then_deletes_only_its_own_roots() {
    use crate::settings::plan::Planned;
    let w = world();
    let old = "ab".repeat(32);
    let elsewhere = "cd".repeat(32);
    std::fs::create_dir_all(w.home.join("ca/previous")).unwrap();
    std::fs::write(w.home.join(format!("ca/previous/{old}.crt")), "x").unwrap();
    std::fs::write(
        w.home.join("ca/previous.json"),
        serde_json::json!([old, "not-a-fingerprint"]).to_string(),
    )
    .unwrap();
    let m = look(&w, true);
    let planned = plan_clear("ca:", &m);
    let kinds: Vec<&str> = planned
        .iter()
        .map(|p| match p {
            Planned::AsYou { .. } => "as you",
            Planned::Admin { .. } => "admin",
            Planned::Delete { .. } => "delete",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["as you", "admin", "delete"], "{planned:?}");
    let (as_you, admin) = match (&planned[0], &planned[1]) {
        (Planned::AsYou { script: a, .. }, Planned::Admin { script: b, .. }) => {
            (a.clone(), b.clone())
        }
        _ => unreachable!(),
    };
    assert!(
        as_you.contains("remove-trusted-cert -d")
            && as_you.contains(
                &w.home
                    .join("ca")
                    .join("previous")
                    .join(format!("{old}.crt"))
                    .to_string_lossy()
                    .into_owned(),
            ),
        "{as_you}"
    );
    assert!(
        !as_you.contains("|| true"),
        "a cancel is never swallowed: {as_you}"
    );
    assert!(!admin.contains("trusted-cert"), "{admin}");
    assert!(
        admin.contains("delete-certificate -t -Z \"$fp\"")
            && admin.contains(&format!("-Z '{old}'")),
        "{admin}"
    );
    assert!(
        !admin.contains("-c 'doze local CA'")
            && !admin.contains("not-a-fingerprint")
            && !admin.contains(&elsewhere),
        "never by name, only this home's: {admin}"
    );
    assert_eq!(
        super::authority::remove_trust("/x/it's.crt"),
        doze_names::setup::mac_remove_trust("/x/it's.crt"),
        "the app removes a trust with the same lines as the CLI"
    );
    cleared_in_order_and_a_cancel_stops_it(&m);
}

/// The clear runs as the plan says: as you, then admin, then the files; a cancelled macOS dialog stops it first.
fn cleared_in_order_and_a_cancel_stops_it(m: &Machine) {
    let mut hands = Record::default();
    let done = clear("ca:", m, &mut hands);
    assert!(!done.bad, "{done:?}");
    let order: Vec<&str> = hands
        .asked
        .iter()
        .map(|a| a.split_whitespace().next().unwrap_or_default())
        .collect();
    assert_eq!(order, ["as", "admin", "rm"], "{:?}", hands.asked);

    let mut hands = Record {
        cancel_as_user: true,
        ..Record::default()
    };
    let done = clear("ca:", m, &mut hands);
    assert_eq!(done.said, super::clear::UNTRUST_CANCELLED);
    assert!(!done.bad, "a cancel is the person's choice: {done:?}");
    assert_eq!(
        hands.asked.len(),
        1,
        "nothing after the dialog: {:?}",
        hands.asked
    );
}

/// A leftover gone since the list was read is said by what it was, never as an empty name.
#[test]
fn a_gone_authority_is_named() {
    let w = world();
    let mut m = look(&w, true);
    m.authority = None;
    let done = clear("ca:", &m, &mut Record::default());
    assert_eq!(
        done.said,
        "doze's certificate authority is no longer left behind; nothing was done"
    );
}
