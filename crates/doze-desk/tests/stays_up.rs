//! An instance's page says when it sleeps, or why it does not, as the daemon said it.
#![allow(clippy::disallowed_methods, reason = "a test draws for nobody")]

use doze_control::{InstanceView, words};
use std::time::Duration;

#[test]
fn a_page_says_the_true_reason_it_never_sleeps() {
    for (word, says) in [
        ("told", "doze.hcl says sleep = \"never\""),
        ("no_port", "it has no port"),
        ("own_port", "it holds its port itself"),
    ] {
        let v = InstanceView {
            name: "orders".into(),
            state: "active".into(),
            always_on: true,
            stays: word.into(),
            ..Default::default()
        };
        let (_, said) =
            doze_desk::page::parts::holders(&words::instance(&v), Duration::from_secs(120));
        assert!(
            said.starts_with("It runs until stopped: ") && said.contains(says),
            "{said}"
        );
        assert_eq!(said.contains("no port"), word == "no_port", "{said}");
    }
}

#[test]
fn a_page_says_what_a_first_start_means_for_it() {
    let check = doze_control::CheckView {
        id: doze_display::FIRST_START.into(),
        name: "nothing listens on its port 5432 yet".into(),
        status: "warn".into(),
        ..Default::default()
    };
    let mut db = words::instance(&InstanceView {
        name: "db".into(),
        state: "idle".into(),
        checks: vec![check],
        first_start: "unfinished".into(),
        ..Default::default()
    });
    db.idle_since = Some(std::time::SystemTime::now());
    let idle = Duration::from_secs(120);
    let (_, said) = doze_desk::page::parts::holders(&db, idle);
    assert_eq!(
        said,
        "Its first start may still be at work, so it stays awake until that is done."
    );
    let at_work = doze_display::Instance {
        first_start: doze_display::FirstStart::AtWork,
        ..db.clone()
    };
    let (_, said) = doze_desk::page::parts::holders(&at_work, idle);
    assert_eq!(
        said,
        "It is setting itself up for the first time: nothing listens on its port 5432 yet. It stays awake until that is done."
    );
    let left = doze_desk::page::parts::countdown(&db, idle, std::time::SystemTime::now());
    assert!(left.is_none(), "nothing is counted down");
    let mut api = words::instance(&InstanceView {
        name: "api".into(),
        state: "booting".into(),
        ..Default::default()
    });
    api.doing = Some(doze_display::Pulling {
        said: "db may still be setting itself up".into(),
        since: None,
    });
    let (_, said) = doze_desk::page::parts::holders(&api, idle);
    assert_eq!(said, "It is starting: db may still be setting itself up.");
}
