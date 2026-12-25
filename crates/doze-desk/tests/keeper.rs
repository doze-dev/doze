//! The shared containers while no daemon runs them: seen from the record, starting nothing; an act asks for the daemon.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::Home;
use doze_control::{Error, InstanceView, ShareProject};
use doze_desk::shared::{self, SharedAct};
use doze_desk::{Asked, Hub, Keeper, Recorded};
use doze_display::{Look, look};
use std::path::Path;
use std::sync::{Arc, Mutex};

/// A record that counts its looks and what was asked of a daemon.
#[derive(Debug, Default)]
struct Fake {
    says: Mutex<Option<Result<Recorded, String>>>,
    looks: Mutex<usize>,
    asked: Mutex<Vec<bool>>,
}

impl Keeper for Fake {
    fn recorded(&self, _: &Path) -> Option<Result<Recorded, String>> {
        *self.looks.lock().unwrap() += 1;
        self.says.lock().unwrap().clone()
    }

    fn ask(&self, _: &Path, twice: bool, _: Asked<'_>) -> Result<(), Error> {
        self.asked.lock().unwrap().push(twice);
        Ok(())
    }
}

fn one(state: &str, container: &str, last_error: &str) -> InstanceView {
    InstanceView {
        name: "postgres-18".into(),
        kind: "container".into(),
        run: "postgres:18".into(),
        state: state.into(),
        container: container.into(),
        last_error: last_error.into(),
        used_by: vec![ShareProject {
            name: "blog".into(),
            dir: "/".into(),
        }],
        ..InstanceView::default()
    }
}

fn hub(h: &Home, says: Option<Result<Recorded, String>>) -> (Hub, Arc<Fake>) {
    let fake = Arc::new(Fake {
        says: Mutex::new(says),
        ..Fake::default()
    });
    let mut o = h.options();
    let keeper: Arc<dyn Keeper> = fake.clone();
    o.keeper = Some(keeper);
    let hub = Hub::new(o);
    hub.refresh();
    (hub, fake)
}

fn of(v: InstanceView, crashed: bool) -> Option<Result<Recorded, String>> {
    Some(Ok(Recorded {
        instances: vec![v],
        crashed,
        ..Recorded::default()
    }))
}

/// What the record says is what is shown, and looking asks no daemon for anything.
#[test]
fn looking_reads_the_record_and_starts_nothing() {
    let gone =
        "the shared container postgres-18 is not available: its port 5432 is held by postgres";
    let table = [
        (
            of(one("reaped", "asleep", ""), false),
            Look::Asleep,
            "Why it’s asleep",
        ),
        (
            of(one("unknown", "unknown", ""), true),
            Look::Unknown,
            "Why its state is not known",
        ),
        (
            of(one("failed", "", gone), false),
            Look::Failed,
            "Why it is not available",
        ),
    ];
    for (says, want, title) in table {
        let h = Home::new();
        let (hub, fake) = hub(&h, says);
        let all = hub.shared();
        assert_eq!(all.len(), 1);
        assert_eq!(look(&all[0].words()), want);
        assert!(all[0].recorded);
        let page = shared::page(&all[0], hub.now(), None);
        assert_eq!(page.why.title, title);
        assert!(page.verbs.contains(&SharedAct::Wake), "{:?}", page.verbs);
        assert!(hub.stacks().is_empty(), "it is no stack");
        assert!(fake.asked.lock().unwrap().is_empty());
    }
}

/// What its last daemon wrote is its Activity, and is not Home's: no stack is up.
#[test]
fn activity_is_there_while_no_daemon_runs() {
    use doze_desk::pulse::Once;
    let h = Home::new();
    let slept = serde_json::from_value(serde_json::json!({
        "seq": 1, "time": "2026-10-11T14:00:00Z", "kind": "sleep", "instance": "postgres-18", "cause": { "kind": "idle" }
    }));
    let says = Recorded {
        instances: vec![one("reaped", "asleep", "")],
        events: Arc::new(vec![slept.unwrap()].into()),
        ..Recorded::default()
    };
    let (hub, _) = hub(&h, Some(Ok(says)));
    let owner = hub.sharing();
    let all = Once::new(owner.as_ref(), &[], &[]);
    let zone = doze_desk::page::time::Zone::UTC;
    let rows = all.activity("postgres-18", hub.now(), zone);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].what, "postgres-18 slept");
}

/// An act asks for the daemon, which may be started for it; only what may be done two times over is asked again.
#[test]
fn an_act_asks_for_the_daemon() {
    let h = Home::new();
    let (hub, fake) = hub(&h, of(one("reaped", "asleep", ""), false));
    for (act, twice) in [
        (SharedAct::Wake, true),
        (SharedAct::Off, true),
        (SharedAct::Reset, false),
        (SharedAct::Delete, false),
    ] {
        hub.shared_act(
            "shared:postgres-18",
            act,
            &doze_containers_view::shared::Agreed::default(),
        )
        .unwrap();
        assert_eq!(fake.asked.lock().unwrap().pop(), Some(twice), "{act:?}");
    }
}

/// A record that cannot be read is said, and none of them is made up.
#[test]
fn a_record_that_cannot_be_read_is_said() {
    let h = Home::new();
    let (hub, _) = hub(&h, Some(Err("shares.json: not JSON".into())));
    assert!(hub.shared().is_empty());
    assert_eq!(
        hub.shared_unread().as_deref(),
        Some("shares.json: not JSON")
    );
}

/// Nobody looks at a hidden window, so the disk is left alone.
#[test]
fn a_hidden_window_reads_no_record() {
    let h = Home::new();
    let (hub, fake) = hub(&h, of(one("reaped", "asleep", ""), false));
    let before = *fake.looks.lock().unwrap();
    hub.set_visible(false);
    hub.refresh();
    assert_eq!(*fake.looks.lock().unwrap(), before);
    hub.set_visible(true);
    hub.refresh();
    assert_eq!(*fake.looks.lock().unwrap(), before + 1);
}
