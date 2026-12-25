//! An app that was started with a `.doze` name says so once the machine leads names nowhere, and stops when it does again.
#![allow(clippy::unwrap_used)]

use crate::share::fake::{daemon, folder};
use doze_control::Op;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[tokio::test]
async fn a_look_says_whether_names_went_away_and_only_that_it_changed() {
    let home = folder("names-look");
    let routed = Arc::new(AtomicBool::new(true));
    let asked = routed.clone();
    let zone = crate::names::Zone::given(&home, "shop", doze_bind::Addressing::Shared)
        .routed_by(move || asked.load(Ordering::Relaxed));
    let look = || {
        zone.look_again();
        zone.look()
    };
    assert!(!look() && !zone.lost(), "nothing changed");
    routed.store(false, Ordering::Relaxed);
    assert!(!zone.look() && !zone.lost(), "it was looked at just now");
    assert!(look() && zone.lost());
    assert!(!look() && zone.lost(), "said once");
    routed.store(true, Ordering::Relaxed);
    assert!(look() && !zone.lost());
}

#[tokio::test]
async fn an_app_with_a_name_says_that_it_leads_nowhere() {
    let s = daemon(&folder("names-off")).await;
    let joined = s.call(Op::ShareJoin, s.ask("db", "shop")).await;
    assert!(joined.ok, "{}", joined.error);
    let i = s.d.engine().get("db").unwrap();
    let mut label = s.d.label("db").unwrap();
    let mut around = s.d.around();
    for (given, lost, says) in [
        (&["db.shared.doze"][..], true, true),
        (&["db.shared.doze"], false, false),
        (&[], true, false),
    ] {
        label.given_names = given.iter().map(|g| (*g).to_owned()).collect();
        around.names_lost = lost;
        let v = crate::view::view(s.d.engine(), &i, Some(&label), &around);
        let said = v
            .checks
            .iter()
            .find(|c| c.id == doze_control::given::NAMES_OFF);
        assert_eq!(said.is_some(), says, "{given:?} {lost}");
        if let Some(c) = said {
            assert_eq!(
                Some(&c.name),
                doze_control::given::said(&label.given_names, &[]).as_ref()
            );
        }
        assert_eq!(v.given_names, label.given_names);
    }
    s.end().await;
}
