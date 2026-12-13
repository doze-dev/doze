#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use doze_display::State;

fn check(id: &str, level: Unwell) -> Check {
    Check {
        id: id.into(),
        title: format!("{id} is wrong"),
        level,
        ..Check::default()
    }
}

fn inst(state: &str, checks: Vec<Check>) -> Instance {
    Instance {
        name: "events".into(),
        state: State::parse(state),
        checks,
        ..Instance::default()
    }
}

/// Each state, with a bad and a warn condition: items only while it runs, red for bad, yellow for warn.
#[test]
fn a_running_instances_conditions_are_items_red_when_bad() {
    for (state, runs) in [
        ("active", true),
        ("idle", true),
        ("booting", true),
        ("reaped", false),
        ("crashing", false),
        ("failed", false),
    ] {
        let v = inst(
            state,
            vec![check("offline", Unwell::Bad), check("large", Unwell::Warn)],
        );
        let items = health_items("shop", "/h/shop", &v);
        if !runs {
            assert!(items.is_empty(), "{state}");
            continue;
        }
        assert_eq!(
            items
                .iter()
                .map(|i| (i.id.as_str(), i.red, i.title.as_str()))
                .collect::<Vec<_>>(),
            [
                (
                    "health:/h/shop/events/offline",
                    true,
                    "events: offline is wrong"
                ),
                (
                    "health:/h/shop/events/large",
                    false,
                    "events: large is wrong"
                ),
            ],
            "{state}"
        );
        assert_eq!(items[0].kind, "health");
        assert_eq!(items[0].show.as_ref().unwrap().page, "instance");
    }
    assert!(health_items("shop", "k", &inst("active", vec![])).is_empty());
}

#[test]
fn the_fixes_are_the_modules_action_or_a_restart_then_docs_then_the_page() {
    let mut c = check("offline", Unwell::Bad);
    c.restart = true;
    c.doc = "https://doze-dev.com/docs/kafka".into();
    let kinds = |c: &Check| {
        fixes(c)
            .iter()
            .map(|f| (f.kind, f.label.clone(), f.primary))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        kinds(&c),
        [
            (FixKind::Do, "Restart".to_owned(), true),
            (FixKind::Open, "Docs".to_owned(), false),
            (FixKind::Show, "Open".to_owned(), false),
        ]
    );
    assert_eq!(fixes(&c)[0].verb, "restart");
    assert_eq!(fixes(&c)[1].path, "https://doze-dev.com/docs/kafka");
    c.fix = "run_recovery".into();
    let f = fixes(&c);
    assert_eq!(
        (f[0].kind, f[0].label.as_str(), f[0].text.as_str()),
        (FixKind::Action, "Run recovery", "run_recovery"),
        "the module's own fix wins over a restart"
    );
    let bare = check("x", Unwell::Warn);
    assert_eq!(kinds(&bare), [(FixKind::Show, "Open".to_owned(), false)]);
}

#[test]
fn a_changed_title_or_level_shows_an_item_put_aside_again() {
    let v = inst("active", vec![check("offline", Unwell::Warn)]);
    let before = health_items("s", "k", &v)[0].print.clone();
    let mut worse = v.clone();
    worse.checks[0].level = Unwell::Bad;
    assert_ne!(health_items("s", "k", &worse)[0].print, before);
    let mut detail = v.clone();
    detail.checks[0].detail = "orders-0".into();
    assert_eq!(
        health_items("s", "k", &detail)[0].print,
        before,
        "a detail alone does not"
    );
}
