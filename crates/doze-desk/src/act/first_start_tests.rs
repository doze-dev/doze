#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use doze_control::InstanceView;
use doze_projects::StackKey;
use std::sync::Arc;

fn view(name: &str, state: &str, first: &str) -> InstanceView {
    InstanceView {
        name: name.into(),
        kind: "container".into(),
        state: state.into(),
        first_start: first.into(),
        ..InstanceView::default()
    }
}

/// `db` in `state` and `first` with `cache`, which is not in one.
fn shop(state: &str, first: &str) -> StackView {
    let mut st = StackView::new(StackKey::new("/k/shop"));
    (st.name, st.dir, st.running) = ("shop".into(), "/code/shop".into(), true);
    st.instances = Arc::new(vec![view("db", state, first), view("cache", "idle", "")]);
    st
}

fn names(all: &[&str]) -> Vec<String> {
    all.iter().map(|n| (*n).to_owned()).collect()
}

/// Whether a verb stops what it is done to and leaves its data. A verb that is new has to be put here.
fn cuts_it(v: Verb) -> bool {
    match v {
        Verb::Sleep | Verb::Off | Verb::Restart => true,
        Verb::Up | Verb::Wake | Verb::Reset | Verb::Task | Verb::Pin | Verb::On | Verb::Sync => {
            false
        }
    }
}

/// Says what it cuts, and Enter changes nothing.
fn asks_safely(d: &Dialog, what: &str) {
    assert!(d.needed, "{what}");
    assert_eq!(d.cuts, ["db"], "{what}");
    assert!(d.buttons[d.default].cancel, "{what}: Enter cancels");
    assert!(d.buttons.iter().all(|b| b.primary == b.cancel), "{what}");
    let row = d.rows.first().map(|r| r.v.clone());
    let said = row.unwrap_or_else(|| d.facts[0].spans[0].text.clone());
    assert!(
        said.contains("db may still be setting itself up"),
        "{what}: {said}"
    );
}

/// Every verb on it, on all of them by no name, and on several: in every state its daemon says a first start in.
#[test]
fn every_verb_that_cuts_a_first_start_asks_and_no_other_does() {
    for (state, first) in [
        ("booting", "at_work"),
        ("idle", "at_work"),
        ("idle", "unfinished"),
        ("active", "a word of a later doze"),
    ] {
        let st = shop(state, first);
        for verb in Verb::ALL {
            for targets in [&["db"][..], &[""], &["db", "cache"]] {
                let what = format!("{state} {first} {verb:?} {targets:?}");
                let targets = names(targets);
                let doing = Doing::Services(*verb, &targets);
                let asked = question(&st, doing, &[]);
                assert_eq!(asked.is_some(), cuts_it(*verb), "{what}");
                let Some(d) = asked else { continue };
                asks_safely(&d, &what);
                let yes = d.buttons.iter().find(|b| !b.cancel).unwrap();
                assert_eq!((yes.verb.as_str(), &yes.targets), (verb.as_str(), &targets));
                // Its yes covers what it named, and nothing that began meanwhile.
                assert_eq!(question(&st, doing, &d.cuts), None, "{what}");
                assert!(question(&st, doing, &names(&["cache"])).is_some());
            }
            let other = names(&["cache"]);
            assert_eq!(question(&st, Doing::Services(*verb, &other), &[]), None);
        }
    }
}

#[test]
fn every_action_on_the_stack_that_cuts_a_first_start_asks() {
    let st = shop("booting", "at_work");
    let within = |a| StackAction::LeaveData(Box::new(a), Vec::new());
    for a in [
        StackAction::Down,
        StackAction::DownNow,
        StackAction::Restart,
        within(StackAction::Restart),
        StackAction::OldData(Box::new(StackAction::Restart), true),
        StackAction::Remove,
    ] {
        let what = format!("{a:?}");
        let d = question(&st, Doing::Stack(&a), &[]).unwrap();
        assert!(d.stack, "{what}");
        asks_safely(&d, &what);
        assert_eq!(question(&st, Doing::Stack(&a), &d.cuts), None, "{what}");
    }
    for a in [
        StackAction::UpLast,
        StackAction::UpAll,
        within(StackAction::UpAll),
    ] {
        assert_eq!(question(&st, Doing::Stack(&a), &[]), None, "{a:?}");
    }
}

/// A daemon from before the field, one that is over, and one that does not run.
#[test]
fn where_none_is_cut_nothing_is_asked() {
    let all = names(&[""]);
    let sleep = Doing::Services(Verb::Sleep, &all);
    let down = Doing::Stack(&StackAction::Down);
    let mut shared = shop("booting", "at_work");
    Arc::make_mut(&mut shared.instances)[0].shared = "db".into();
    let mut stopped = shop("booting", "at_work");
    stopped.running = false;
    for st in [shop("booting", ""), shared, stopped] {
        assert_eq!(question(&st, sleep, &[]), None);
        assert_eq!(question(&st, down, &[]), None);
    }
}

/// The engine's own sleep stops them all, in every project and the shared ones.
#[test]
fn the_engines_sleep_names_each_as_a_person_knows_it() {
    let (st, owner) = (shop("idle", "at_work"), shop("booting", "at_work"));
    let cut = cut_by_the_engine(&[st, shop("idle", "")], Some(&owner));
    assert_eq!(cut, ["shop's db", "db"]);
    let d = Dialog {
        needed: true,
        buttons: vec![
            Button::run("Stop them and sleep", "engine-sleep", &[]).primary(true),
            Button::cancel(),
        ],
        ..Dialog::default()
    };
    let d = told(d, cut);
    assert!(d.buttons[d.default].cancel);
    assert!(d.rows[0].v.contains("shop's db"), "{:?}", d.rows);
}
