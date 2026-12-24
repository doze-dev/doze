use super::{LIMIT, Whose, ask_within, cli_skew, daemon_skew, is_older, read, replaces};
use crate::Build;
use std::path::Path;
use std::time::{Duration, Instant};

fn v(version: &str, protocol: u16) -> Build {
    Build {
        version: version.into(),
        protocol,
        commit: String::new(),
    }
}

#[test]
fn the_envelope_is_read_and_anything_else_is_not() {
    let rust = r#"{"schema":"doze/v1","command":"doze version","ok":true,"data":{"arch":"arm64","os":"darwin","protocol":2,"version":"dev"}}"#;
    assert_eq!(read(rust), Some(v("dev", 2)));
    let with_commit = r#"{"ok":true,"data":{"version":"v0.3.0","protocol":2,"commit":"abc123"}}"#;
    assert_eq!(read(with_commit).map(|d| d.commit), Some("abc123".into()));
    let null_commit = r#"{"ok":true,"data":{"version":"dev","protocol":2,"commit":null}}"#;
    assert_eq!(
        read(null_commit),
        Some(v("dev", 2)),
        "a build that named no commit"
    );
    assert_eq!(read(""), None, "the Go doze prints nothing on stdout");
    assert_eq!(read("doze 0.1.1 (darwin/arm64, go1.26.4)"), None);
    assert_eq!(read(r#"{"ok":false,"error":{"message":"x"}}"#), None);
}

#[test]
fn of_two_dozes_at_most_one_replaces_the_other() {
    let mut all = Vec::new();
    for version in ["", "dev", "v0.2.9", "v0.3.0", "v0.3.0-rc.1", "v0.10.0"] {
        all.extend([0, 1, 2].map(|p| v(version, p)));
    }
    for a in &all {
        for b in &all {
            assert!(!(replaces(a, b) && replaces(b, a)), "{a:?} {b:?}");
        }
    }
    assert!(replaces(&v("v0.3.0", 2), &v("v0.2.9", 2)));
    assert!(!replaces(&v("v0.2.9", 2), &v("v0.3.0", 2)));
    assert!(!replaces(&v("dev", 2), &v("dev", 2)));
}

#[test]
fn older_is_no_answer_an_older_protocol_or_an_older_release() {
    let own = v("v0.3.0", 2);
    assert!(is_older(None, &own), "the Go doze cannot say");
    assert!(
        is_older(Some(&Build::default()), &own),
        "a daemon whose hello predates the field"
    );
    assert!(is_older(Some(&v("v0.3.0", 1)), &own));
    assert!(is_older(Some(&v("v0.2.9", 2)), &own));
    assert!(is_older(Some(&v("v0.3.0", 0)), &own), "names no protocol");
    assert!(!is_older(Some(&v("v0.3.0", 2)), &own));
    assert!(!is_older(Some(&v("v0.4.0", 2)), &own), "newer is not skew");
    assert!(
        !is_older(Some(&v("dev", 2)), &v("dev", 2)),
        "two dev builds"
    );
    assert!(
        !is_older(Some(&v("v0.1.0", 2)), &v("dev", 2)),
        "a dev app has no number to compare"
    );
}

/// The in-place update the banner exists for: the file on disk is new, the daemon's hello says the old build.
#[test]
fn a_daemon_left_running_by_an_older_build_is_named_from_its_hello() {
    let own = v("v0.3.0", 2);
    let said = v("v0.2.0", 2);
    let d = daemon_skew(Some(&said), &own, "the app's").unwrap_or_else(|| panic!("no skew"));
    assert_eq!(d.whose, Whose::Daemon);
    assert_eq!(
        d.text,
        "This stack's daemon runs doze v0.2.0, older than the app's v0.3.0"
    );
    assert!(d.detail.contains("doze down && doze up"), "{}", d.detail);
    let old = daemon_skew(None, &own, "this doze's").unwrap_or_else(|| panic!("no skew"));
    assert_eq!(
        old.text,
        "This stack's daemon runs an older doze than this doze's v0.3.0"
    );
    assert_eq!(daemon_skew(Some(&own), &own, "the app's"), None);
}

#[test]
fn a_stand_in_cli_is_named_with_its_program() {
    let own = v("v0.3.0", 2);
    let c = cli_skew(Path::new("/x/doze"), Some(&v("v0.2.0", 2)), &own)
        .unwrap_or_else(|| panic!("no skew"));
    assert_eq!(
        c.text,
        "The app runs doze v0.2.0 at /x/doze, older than its own v0.3.0"
    );
    assert!(c.detail.contains("DOZE_APP_CLI"));
    assert_eq!(cli_skew(Path::new("/x/doze"), Some(&own), &own), None);
}

/// A doze that never answers does not hold up the update or the app that asks it: it is ended at the limit.
#[test]
fn a_doze_that_does_not_say_its_version_is_not_waited_for() {
    if !Path::new("/bin/sh").exists() {
        return; // the stand-in is a shell script
    }
    let asked = |tag: &str, body: &str, limit: Duration| {
        let dir = std::env::temp_dir().join(format!("doze-skew-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("doze");
        doze_os::fs::write_executable(&exe, body.as_bytes()).unwrap();
        let said = ask_within(&exe, limit);
        let _ = std::fs::remove_dir_all(&dir);
        said
    };
    let start = Instant::now();
    assert_eq!(
        asked("slow", "#!/bin/sh\nexec sleep 20\n", Duration::from_secs(1)),
        None
    );
    assert!(start.elapsed() < Duration::from_secs(15), "waited for it");
    let says = "#!/bin/sh\necho '{\"ok\":true,\"data\":{\"version\":\"dev\",\"protocol\":2}}'\n";
    assert_eq!(asked("quick", says, LIMIT), Some(v("dev", 2)));
}
