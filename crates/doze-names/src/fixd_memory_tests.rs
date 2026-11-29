use super::*;

/// The limits fail closed: a state file emptied or corrupted between asks, or one that cannot be saved, does not
/// reset them (the process's own memory is the floor), and a failed save is logged.
#[test]
fn the_limits_hold_when_the_state_file_is_lost_or_cannot_be_saved() {
    let m = Fake::default();
    let mut mem = Memory::default();
    for (name, keep) in [
        ("emptied", Mem::default()),
        (
            "cannot be saved",
            Mem {
                full: true,
                ..Mem::default()
            },
        ),
    ] {
        let first = handle(
            &Verb::Reload.request().into_bytes(),
            PEER,
            &cfg(),
            (&m, &keep),
            &mut mem,
            at(0),
        );
        assert!(first.ok, "{name}: {first:?}");
        *keep.state.borrow_mut() = "garbage\0\nreload x\n".into();
        let again = handle(
            &Verb::Reload.request().into_bytes(),
            PEER,
            &cfg(),
            (&m, &keep),
            &mut mem,
            at(1),
        );
        assert_eq!(again.refused.as_deref(), Some("rate"), "{name}: {again:?}");
        if keep.full {
            assert!(
                keep.log
                    .borrow()
                    .iter()
                    .any(|l| l.contains("the limits were not saved: no space left")),
                "{:?}",
                keep.log.borrow()
            );
        }
        mem = Memory::default();
    }
}

/// A flood of refusals writes one line per kind per window, with how many were held back; done verbs always get a
/// line; what is still held back is said when fixd exits.
#[test]
fn refusals_are_coalesced_and_the_rest_said_at_exit() {
    let (m, keep, mut mem) = (Fake::default(), Mem::default(), Memory::default());
    let bad = b"{\"verb\":\"shell\"}\n";
    for i in 0..25u64 {
        let _ = handle(bad, PEER, &cfg(), (&m, &keep), &mut mem, at(i / 5));
    }
    // 25 asks over 5 s: one line.
    assert_eq!(keep.log.borrow().len(), 1, "{:?}", keep.log.borrow());
    let _ = handle(bad, PEER, &cfg(), (&m, &keep), &mut mem, at(11));
    assert!(
        keep.log.borrow()[1].contains("refused=unknown-verb")
            && keep.log.borrow()[1].contains("(+24 like it held back)")
    );
    let _ = handle(
        &Verb::Reload.request().into_bytes(),
        PEER,
        &cfg(),
        (&m, &keep),
        &mut mem,
        at(12),
    );
    let _ = handle(bad, PEER, &cfg(), (&m, &keep), &mut mem, at(13));
    let _ = handle(b"[]", PEER, &cfg(), (&m, &keep), &mut mem, at(13));
    let _ = handle(b"[]", PEER, &cfg(), (&m, &keep), &mut mem, at(14));
    assert_eq!(
        keep.log.borrow().len(),
        4,
        "the reload and the first malformed: {:?}",
        keep.log.borrow()
    );
    farewell(&mut mem, &keep, at(15));
    let log = keep.log.borrow();
    assert_eq!(log.len(), 6, "{log:?}");
    assert!(
        log.iter()
            .all(|l| l.ends_with('\n') && l.matches('\n').count() == 1),
        "{log:?}"
    );
    assert!(
        log[4..]
            .iter()
            .any(|l| l.contains("1 more refused=unknown-verb held back")),
        "{log:?}"
    );
    assert!(
        log[4..]
            .iter()
            .any(|l| l.contains("1 more refused=malformed held back")),
        "{log:?}"
    );
}

/// The real files: the state file is 0600 and never written through a symlink; the log rolls to `.1` past
/// [`LOG_MAX`], one generation; a failed command's stderr never breaks a log line.
#[cfg(unix)]
#[test]
fn the_files_roll_refuse_links_and_keep_one_line_per_answer() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("dz-fixd-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let files = Files {
        state: dir.join("state"),
        log: dir.join("log"),
    };
    files.save("reload 1\n").unwrap();
    assert_eq!(files.load(), "reload 1\n");
    assert_eq!(
        std::fs::metadata(&files.state)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    // A link put where the state file's temporary goes is refused, and what it points at is untouched.
    let target = dir.join("elsewhere");
    std::fs::write(&target, "keep").unwrap();
    std::os::unix::fs::symlink(&target, files.state.with_extension("tmp")).unwrap();
    // The link is removed first, then the open refuses to follow any new one.
    files.save("reload 2\n").unwrap();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep");
    std::os::unix::fs::symlink(&target, &files.log).unwrap();
    files.log("through a link\n");
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "keep",
        "the log is never written through a link"
    );
    std::fs::remove_file(&files.log).unwrap();
    std::fs::write(&files.log, vec![b'x'; usize::try_from(LOG_MAX).unwrap()]).unwrap();
    files.log("after the roll\n");
    assert_eq!(
        std::fs::read_to_string(&files.log).unwrap(),
        "after the roll\n"
    );
    assert_eq!(std::fs::metadata(dir.join("log.1")).unwrap().len(), LOG_MAX);
    let line = audit_line(
        at(0),
        PEER,
        Some(Verb::Reload),
        &Err(Refusal::Failed("killall: no\nsuch\rprocess".into())),
    );
    assert_eq!(line.matches('\n').count(), 1, "{line:?}");
    assert!(line.contains("killall: no such process"), "{line:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_refused_peer_changes_nothing_and_is_logged() {
    let m = Fake::default();
    let keep = Mem::default();
    let r = handle(
        &Verb::Reload.request().into_bytes(),
        (Some(502), Some(7)),
        &cfg(),
        (&m, &keep),
        &mut Memory::default(),
        at(0),
    );
    assert!(!r.ok);
    assert_eq!(r.refused.as_deref(), Some("peer"));
    assert_eq!(
        r.verb, None,
        "a peer that may not ask has its request unread"
    );
    assert!(m.ran.borrow().is_empty());
    assert!(
        keep.state.borrow().is_empty(),
        "nor does it use up anyone's limit"
    );
    let log = keep.log.borrow();
    assert_eq!(log.len(), 1);
    assert!(
        log[0].starts_with("2027-01-15T08:00:00Z uid=502 pid=7 verb=? refused=peer"),
        "{log:?}"
    );
}

#[test]
fn a_failed_verb_counts_against_its_limit_and_says_why() {
    let m = Fake {
        fail: Some("/usr/bin/killall"),
        ..Fake::default()
    };
    let keep = Mem::default();
    let r = handle(
        &Verb::Reload.request().into_bytes(),
        PEER,
        &cfg(),
        (&m, &keep),
        &mut Memory::default(),
        at(0),
    );
    assert_eq!(r.refused.as_deref(), Some("failed"), "{r:?}");
    assert!(r.said.contains("/usr/bin/killall failed"));
    // The flush is not run when the HUP failed; the next ask within 5 s is held off.
    assert_eq!(
        *m.ran.borrow(),
        [
            "/usr/sbin/scutil <<< notify State:/Network/PrivateDNS",
            "/usr/bin/killall -HUP mDNSResponder"
        ]
    );
    let r = handle(
        &Verb::Reload.request().into_bytes(),
        PEER,
        &cfg(),
        (&m, &keep),
        &mut Memory::default(),
        at(2),
    );
    assert_eq!(r.refused.as_deref(), Some("rate"));
    assert_eq!(r.retry_ms, Some(3000));
    assert!(
        keep.log.borrow()[1].contains("verb=reload refused=rate"),
        "{:?}",
        keep.log.borrow()
    );
    // A flush that fails does not fail the reload.
    let m = Fake {
        fail: Some("/usr/bin/dscacheutil"),
        ..Fake::default()
    };
    let r = handle(
        &Verb::Reload.request().into_bytes(),
        PEER,
        &cfg(),
        (&m, &Mem::default()),
        &mut Memory::default(),
        at(0),
    );
    assert!(r.ok, "{r:?}");
}
