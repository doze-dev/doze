//! `shared = true` on a container, as the commands that start nothing read it.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;
// No daemon runs here, so what asks for one's socket is not used.
#[allow(dead_code)]
#[path = "support/setup.rs"]
mod setup;

use doze_cli::Terminals;
use fixture::Ran;

/// `doze <args>` in a project whose doze.hcl says `hcl`, with no daemon.
fn doze(hcl: &str, args: &[&str]) -> Ran {
    let (sb, host, _) = setup::prepare(&[]);
    std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
    fixture::run(&sb, &host, Terminals::default(), false, args)
}

const DB: &str = "container \"db\" {\n  image  = \"postgres:18\"\n  shared = true\n}\n";

#[test]
fn it_checks_and_is_listed_with_its_image() {
    let lint = doze(DB, &["lint"]);
    assert_eq!(lint.code, 0, "{}{}", lint.stdout, lint.stderr);
    assert!(lint.stdout.contains("1 container"), "{}", lint.stdout);
    let status = doze(DB, &["status"]);
    assert_eq!(status.code, 0, "{}", status.stderr);
    for word in ["Containers", "db", "postgres:18"] {
        assert!(status.stdout.contains(word), "{word}: {}", status.stdout);
    }
    // It has no address in this stack.
    assert!(!status.stdout.contains(":5432"), "{}", status.stdout);
}

#[test]
fn lint_says_what_cannot_be_shared() {
    for (from, to, said) in [
        (
            "shared",
            "port   = 5432\n  shared",
            "port has no place beside shared = true",
        ),
        (
            "postgres:18",
            "postgres",
            "does not say which version the data is for",
        ),
        (
            "postgres:18",
            "mysql:8",
            "It shares postgres (16 and later) and valkey/valkey",
        ),
    ] {
        for args in [&["lint"][..], &["up"], &["up", "--dry-run"]] {
            let r = doze(&DB.replace(from, to), args);
            assert_eq!(r.code, 5, "{args:?}: {}{}", r.stdout, r.stderr);
            let words = r.stderr.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(words.contains(said), "{args:?}: {said:?} in {}", r.stderr);
            assert!(words.contains("leave shared out"), "{}", r.stderr);
        }
    }
}

/// With no daemon to stop, `up` refuses it all the same, and a new daemon is asked nothing.
#[test]
fn up_does_not_start_a_stack_with_one() {
    for args in [&["up"][..], &["up", "--dry-run"], &["lint", "--to-start"]] {
        let r = doze(DB, args);
        assert_ne!(r.code, 0, "{args:?}: {}", r.stdout);
        assert!(
            r.stderr.contains(
                "container \"db\": this doze cannot run one container for several projects yet"
            ),
            "{args:?}: {}",
            r.stderr
        );
    }
}

#[test]
fn the_first_forms_words_are_gone() {
    let r = doze(DB, &["status", "--shared"]);
    assert_eq!(r.code, 2, "{}", r.stdout);
    let r = doze("use \"db\" {\n  container = \"postgres\"\n}\n", &["lint"]);
    assert_eq!(r.code, 5, "{}", r.stdout);
}
