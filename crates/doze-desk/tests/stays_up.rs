//! An instance's page says why it never sleeps, as the daemon said it.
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
