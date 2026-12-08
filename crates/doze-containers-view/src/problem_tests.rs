#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;

#[test]
fn the_published_numbers_never_move() {
    let got: Vec<(u8, &str)> = [
        Exit::Failed,
        Exit::Usage,
        Exit::NotFound,
        Exit::NeedsConfirmation,
        Exit::Machine,
        Exit::Partial,
        Exit::Interrupted,
    ]
    .iter()
    .map(|e| (e.code(), e.kind()))
    .collect();
    assert_eq!(
        got,
        [
            (1, "failed"),
            (2, "usage"),
            (4, "not_found"),
            (9, "needs_confirmation"),
            (10, "machine"),
            (11, "partial"),
            (130, "interrupted"),
        ]
    );
    assert_eq!(
        (codes::ENGINE_DOWN.id, codes::ENGINE_DOWN.exit),
        ("DZ0409", 10)
    );
    assert_eq!(codes::CONTAINERS_RUNNING.exit, 9);
    assert!(codes::NOT_ALL_CHECKED.partial());
}

/// Board cli-02: the one first-run trap on Linux names its fix.
#[test]
fn a_socket_that_is_not_yours_names_the_group_and_the_fix() {
    let p = engine_down(
        "/run/doze-containers/docker.sock",
        &Down::Denied,
        Os::Linux,
        "dzc install",
        true,
    );
    assert_eq!(p.code.id, "DZ0409");
    assert_eq!(
        p.message,
        "the engine's socket is not yours to open: /run/doze-containers/docker.sock"
    );
    assert_eq!(
        p.notes,
        ["it belongs to the group doze-containers, and you are not in it yet"]
    );
    assert_eq!(
        p.fix.as_deref(),
        Some("sudo usermod -aG doze-containers $USER   then log in again")
    );
}

#[test]
fn no_engine_on_linux_names_the_install_of_the_door_that_was_used() {
    let start = start_engine(Os::Linux, None, "/home/a/.doze", &Invocation::doze());
    let p = engine_down(
        "/x/engine.sock",
        &Down::Dead("connection refused".into()),
        Os::Linux,
        &start,
        true,
    );
    assert_eq!(p.fix.as_deref(), Some("doze containers install"));
    assert!(p.notes[0].contains("connection refused"));
    assert_eq!(p.notes.len(), 1);
    assert_eq!(
        start_engine(Os::Linux, None, "/h", &Invocation::dzc()),
        "dzc install"
    );
}

/// A Mac has no install command and no activation yet: never a Linux-only fix, but the daemon by hand.
#[test]
fn no_engine_on_a_mac_is_started_by_hand_never_installed() {
    for inv in [Invocation::dzc(), Invocation::doze()] {
        let daemon = "/opt/homebrew/opt/doze-containers/libexec/doze-containers/doze-containersd";
        let start = start_engine(Os::Mac, Some(daemon), "/Users/a/.doze", &inv);
        assert_eq!(
            start,
            format!("{daemon} --home /Users/a/.doze --idle-exit-secs never &")
        );
        let p = engine_down("/x/engine.sock", &Down::Missing, Os::Mac, &start, true);
        assert_eq!(p.fix.as_deref(), Some(start.as_str()));
        assert_eq!(
            p.notes,
            [
                "the engine is not running for this Doze home",
                "nothing starts the engine on a Mac yet (its launchd activation is not built): start it by hand"
            ]
        );
        let unknown = start_engine(Os::Mac, None, "/d", &inv);
        assert_eq!(
            unknown,
            "doze-containersd --home /d --idle-exit-secs never &"
        );
        let p = engine_down(
            "/x/engine.sock",
            &Down::Dead("refused".into()),
            Os::Mac,
            &unknown,
            false,
        );
        assert!(
            p.notes[2].contains("libexec/doze-containers"),
            "{:?}",
            p.notes
        );
        let said = format!("{:?}", (&p.notes, &p.fix));
        assert!(!said.contains("install"), "{said}");
        let p = other_protocol("another protocol", Os::Mac, &inv);
        assert_eq!(p.fix, None);
        assert!(!format!("{:?}", p.notes).contains(&inv.cmd("install")));
    }
}

#[test]
fn a_fault_keeps_the_engines_words_and_takes_the_cli_class() {
    let mut f = Fault::new(ErrorCode::NotFound, "no such volume: x");
    assert_eq!(fault(&f).code.exit, 4);
    f.code = ErrorCode::WakeFailed;
    f.hint = Some("free some disk".into());
    let p = fault(&f);
    assert_eq!(
        (p.code.exit, p.fix.as_deref()),
        (10, Some("free some disk"))
    );
    assert_eq!(Problem::declined("nothing changed").code.exit, 1);
}
