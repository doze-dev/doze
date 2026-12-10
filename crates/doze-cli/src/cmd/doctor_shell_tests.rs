#![allow(clippy::unwrap_used, clippy::panic)]

use super::shell_path;
use doze_doctor::State;
use doze_os::shell_env::{Found, Why};
use std::collections::BTreeMap;

fn never() -> Option<Found> {
    panic!("the shell must not be asked when the app passed its note")
}

#[test]
fn the_apps_note_is_reported_without_asking_the_shell() {
    let ok = shell_path(
        Some("ok: from your login shell (/bin/zsh): 9 folders on PATH"),
        never,
    )
    .unwrap();
    assert_eq!((ok.name.as_str(), ok.state), ("shell PATH", State::Ok));
    assert_eq!(
        ok.detail,
        "from your login shell (/bin/zsh): 9 folders on PATH"
    );
    let warn = shell_path(Some("warn: your login shell (/bin/zsh) was asked …"), never).unwrap();
    assert_eq!(warn.state, State::Warn);
    assert!(warn.ok, "a warning still works");
    assert_eq!(shell_path(Some("junk"), never).unwrap().state, State::Warn);
}

#[test]
fn from_a_terminal_the_shell_is_asked_and_a_test_host_says_nothing() {
    let vars = BTreeMap::from([("PATH".to_owned(), "/a:/b".to_owned())]);
    let shell = Found::Shell {
        shell: "/bin/zsh".into(),
        vars: vars.clone(),
    };
    let ok = shell_path(None, || Some(shell)).unwrap();
    assert_eq!(ok.state, State::Ok);
    assert_eq!(
        ok.detail,
        "apps the Doze app starts get PATH from your login shell (/bin/zsh): 2 folders on PATH"
    );
    let slow = Found::Fallback {
        shell: "/bin/zsh".into(),
        why: Why::Slow(std::time::Duration::from_secs(3)),
        vars,
    };
    let warn = shell_path(None, || Some(slow)).unwrap();
    assert_eq!(warn.state, State::Warn);
    assert!(
        warn.detail.contains("did not answer within 3 s"),
        "{}",
        warn.detail
    );
    assert!(shell_path(None, || None).is_none());
}
