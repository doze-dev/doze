#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;

#[test]
fn the_published_numbers_never_move() {
    let got: Vec<(u8, &str)> = [
        Exit::Failed,
        Exit::Usage,
        Exit::NotFound,
        Exit::DaemonDown,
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
            (7, "daemon_down"),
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
    // The doze CLI's own "doze is not running it", the same code and class.
    assert_eq!(
        (
            codes::STACK_DOWN.id,
            codes::STACK_DOWN.exit,
            codes::STACK_DOWN.kind
        ),
        ("DZ0701", 7, "daemon_down")
    );
    assert!(codes::NOT_ALL_CHECKED.partial());
}

/// Board cli-02: the one first-run trap on Linux names its fix.
#[test]
fn a_socket_that_is_not_yours_names_the_group_and_the_fix() {
    let p = engine_down(
        "/run/doze-containers/docker.sock",
        &Down::Denied { joined: false },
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

/// A program that is older than the login that has the group: joining again would change nothing.
#[test]
fn a_program_from_before_the_group_is_told_to_log_in_again_and_not_to_join() {
    let socket = "/run/doze-containers/docker.sock";
    let p = engine_down(socket, &Down::Denied { joined: true }, Os::Linux, "x", true);
    assert!(!p.line().contains("usermod"), "{}", p.line());
    assert_eq!(
        p.line(),
        "the engine's socket is not open to this login: /run/doze-containers/docker.sock: you are in the group doze-containers, and this program was started before you were. To mend it: log in again (or `newgrp doze-containers`); a stack that was up before: doze down, then doze up"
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

/// A Mac's engine is started by its launchd job once installed: the fix is the front door's own `install`, and a
/// program that carries no engine says where one comes from.
#[test]
fn no_engine_on_a_mac_is_installed_by_its_own_front_door() {
    for inv in [Invocation::dzc(), Invocation::doze()] {
        let daemon = "/opt/homebrew/opt/doze-containers/libexec/doze-containers/doze-containerd";
        let start = start_engine(Os::Mac, Some(daemon), "/Users/a/.doze", &inv);
        let want = match inv == Invocation::DOZE {
            true => "open the Doze app once, or: doze containers install".to_owned(),
            false => inv.cmd("install"),
        };
        assert_eq!(start, want);
        let p = engine_down("/x/engine.sock", &Down::Missing, Os::Mac, &start, true);
        // In one line too, as a stack's status has it, it is what is missing and what to do.
        assert_eq!(
            p.line(),
            format!("containers need doze's engine, which isn't installed yet. To mend it: {want}")
        );
        let p = engine_down(
            "/x/engine.sock",
            &Down::Dead("refused".into()),
            Os::Mac,
            &start,
            false,
        );
        assert!(p.notes[2].contains("carries no engine"), "{:?}", p.notes);
        // On a Mac too: the install switches it to this program's engine.
        let p = other_protocol("another protocol", &inv);
        assert_eq!(p.fix, Some(inv.cmd("install")));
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
