//! Left behind, against made-up machines: a temporary home, `ps` text, a resolver folder of its own. Nothing here
//! reads or touches the real machine's processes, routes or keychain.

use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::settings::record::{Record, mark_of};
use crate::view::StackView;

const PS: &str = "  101     1 Fri Nov  6 20:00:00 2026 /usr/local/bin/doze __daemon --config /gone/doze.hcl\n\
  102     1 Fri Nov  6 20:01:00 2026 /usr/local/bin/doze __daemon --config /gone too/doze.hcl\n\
  103     1 Fri Nov  6 20:02:00 2026 /x/.doze/modules/doze/valkey/1.0.0/bin/valkey-plugin --serve\n\
  104     1 Fri Nov  6 20:03:00 2026 /bin/zsh -l\n\
  garbage line\n";

/// The system, for made-up processes: each has a mark, is a day old, and shows the home it was started with.
pub(super) struct Says {
    pub(super) home: Option<String>,
    pub(super) age: Duration,
}

impl Says {
    pub(super) fn of(home: &std::path::Path) -> Says {
        Says {
            home: Some(home.to_string_lossy().into_owned()),
            age: Duration::from_secs(86_400),
        }
    }
}

impl Asks for Says {
    fn mark(&self, pid: u32) -> Option<String> {
        Some(mark_of(pid))
    }
    fn var(&self, _: u32, name: &str) -> Option<String> {
        self.home.clone().filter(|_| name == "DOZE_HOME")
    }
    fn age(&self, _: u32) -> Option<Duration> {
        Some(self.age)
    }
}

/// The id a list has for a process.
pub(super) fn id_of(pid: u32) -> String {
    format!("pid:{pid}:{}", mark_of(pid))
}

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

/// The machine, with no project declaring a domain: the authority is there and nothing claims it.
fn look(w: &World) -> Machine {
    let mut st = StackView::new(crate::StackKey::new(w.home.join("projects/shop")));
    st.dir = "/work/shop".into();
    st.instances = Arc::new(Vec::new());
    let routes = routes_of(&w.home, w.resolver.path());
    let mut m = gather_with(&[st], (PS, &Says::of(&w.home)), &routes);
    m.admin = true;
    m
}

#[test]
fn ps_reads_as_go_read_it() {
    let ps = gather::parse_ps(PS);
    assert_eq!(ps.len(), 2, "only the daemons");
    assert_eq!(ps[0].since, "Nov 6 20:00");
    assert_eq!(ps[0].daemon, "/gone/doze.hcl");
    assert_eq!(ps[1].daemon, "/gone too/doze.hcl", "a path has spaces");
    assert!(gather::parse_ps("1 2 3").is_empty());
}

#[test]
fn finds_what_no_stack_holds() {
    let w = world();
    let items = find(&look(&w));
    let ids: Vec<&str> = items.iter().map(|l| l.id.as_str()).collect();
    // The two daemons for a gone doze.hcl, and no other process; the unlisted folder; the route that is doze's, not the
    // one that points elsewhere. Never the authority.
    assert_eq!(ids.len(), 4, "{ids:?}");
    assert_eq!(ids[0], id_of(101));
    assert_eq!(
        items[0].what,
        "a stack's daemon, for a doze.hcl that is gone"
    );
    assert_eq!(ids[1], id_of(102));
    assert!(
        ids[2].starts_with("dir:")
            && std::path::Path::new(ids[2].trim_start_matches("dir:")).ends_with("projects/old")
    );
    assert!(items[2].danger && items[2].detail.ends_with("· 2 KB"));
    assert_eq!(ids[3], "route:stale.test");
    assert_eq!(items[3].action, "Remove (one password)");
    assert_eq!(counts(&items), (3, 1));
    assert_eq!(
        summary(&items),
        "4 things stacks left behind, out of step with doze"
    );
    assert_eq!(kinds(&items), ["daemon", "state", "route"]);
}

/// Clean up, as its button does it: all of the list but the data.
fn clean_up(m: &Machine, hands: &mut Record) -> Cleared {
    clear_these(&cleaned_up(&find(m)), m, hands)
}

#[test]
fn clean_up_leaves_data_and_asks_once_for_the_routes() {
    let w = world();
    let mut hands = Record::default();
    let done = clean_up(&look(&w), &mut hands);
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
    let m = look(&w);
    let mut hands = Record::default();
    let old = find(&m).into_iter().find(|l| l.kind == "state").unwrap();
    let done = clear(&old.id, &m, &mut hands);
    assert!(done.said.starts_with("deleted "), "{done:?}");
    // A pid that is not a leftover is never stopped.
    let done = clear(&id_of(104), &m, &mut hands);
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
    let mut m = look(&w);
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
    let m = look(&w);
    let all = cleaned_up(&find(&m));
    assert_eq!(chosen(&all, &m), all);
    // One that a list had and that has gone since is not taken, nor one found since.
    let shown = [id_of(101), id_of(7)];
    assert_eq!(chosen(&shown, &m), [id_of(101)]);
    assert_eq!(plan_clear(&shown, &m).len(), 1);
    assert!(all.contains(&id_of(101)), "{all:?}");
    assert!(
        !all.iter().any(|id| id.starts_with("dir:")),
        "data is never in Clean up"
    );
    // Shown: one process only. A process, routes or the authority found since are not touched.
    let mut hands = Record::default();
    let done = clear_these(&[id_of(101), id_of(102)], &m, &mut hands);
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

/// The system hands a dead process's number to the next one: neither an id from an older list nor one that changed hands
/// between the look and the signal reaches another process.
#[test]
fn another_process_with_the_number_is_never_stopped() {
    let w = world();
    let m = look(&w);
    let mut hands = Record::default();
    for old in ["pid:101", "pid:101:", "pid:101:4.2"] {
        let done = clear(old, &m, &mut hands);
        assert!(done.bad && done.said.contains("no longer left behind"));
    }
    hands.reused = vec![101];
    let done = clear(&id_of(101), &m, &mut hands);
    assert_eq!(done.said, "pid 101 has stopped already");
    assert!(hands.asked.is_empty(), "{:?}", hands.asked);
    // One that does not end when asked is stopped at once, being the same one.
    let mut hands = Record {
        stubborn: true,
        ..Record::default()
    };
    clear(&id_of(101), &m, &mut hands);
    assert_eq!(hands.asked, ["term 101", "kill 101"]);
}

/// doze's authority is never left behind (owner, 2026-12-13: the `.doze` names are primary), with no stack declaring a
/// domain and whatever `DOZE_ZONE` says: neither the list, Clean up, its plan nor a clear by id touches it (2026-11-28:
/// Clean up deleted a working, trusted one, and https:// names failed until it was made and trusted again).
#[test]
fn the_names_authority_is_never_left_behind() {
    let w = world();
    let m = look(&w);
    assert!(
        !find(&m).iter().any(|l| l.kind == "authority"),
        "{:?}",
        find(&m)
    );
    assert!(
        !plan_clear(&cleaned_up(&find(&m)), &m)
            .iter()
            .any(|p| p.what().contains("certificate authority")),
        "Clean up plans nothing for the authority"
    );
    let mut hands = Record::default();
    let done = clean_up(&m, &mut hands);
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
