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

const DB: &str =
    "container \"db\" {\n  image  = \"postgres:18\"\n  port   = 5432\n  shared = true\n}\n";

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
    assert!(status.stdout.contains("shared as postgres-18"));
    // With names off it is not known which port it is given.
    assert!(!status.stdout.contains(":5432"), "{}", status.stdout);
}

#[test]
fn lint_says_what_cannot_be_shared() {
    for (from, to, said) in [
        ("  port", "  count  = 2\n  port", "count has no place"),
        ("shared = true", "shared = \"analytics\"", "shared_name"),
        (
            "shared = true",
            "shared_name = \"analytics\"",
            "add shared = true, or take shared_name out",
        ),
        (
            "shared = true",
            "shared = true\n  shared_name = \"My db\"",
            "a–z, 0–9",
        ),
    ] {
        for args in [&["lint"][..], &["up"], &["up", "--dry-run"]] {
            let r = doze(&DB.replace(from, to), args);
            assert_eq!(r.code, 5, "{args:?}: {}{}", r.stdout, r.stderr);
            let words = r.stderr.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(words.contains(said), "{args:?}: {said:?} in {}", r.stderr);
        }
    }
}

/// A project whose `db` last ran in a container of its own, and is shared in doze.hcl now.
struct Moved {
    sb: fixture::Sandbox,
    host: fixture::FakeHost,
}

impl Moved {
    fn new() -> Moved {
        let (sb, mut host, _) = setup::prepare(&[]);
        let config = sb.project().join("doze.hcl");
        // Nothing starts here: what comes after the question is the refusal to run no program.
        host.daemon_exe = None;
        let run = doze_projects::StackKey::for_config(&sb.home(), &config);
        let run = doze_daemon::ctl::RunDir::of(run.dir());
        std::fs::create_dir_all(run.path()).unwrap();
        std::fs::write(run.path().join("places.json"), "{\"db\": \"own\"}").unwrap();
        std::fs::write(&config, DB).unwrap();
        Moved { sb, host }
    }

    fn doze(&self, answer: Option<&str>, args: &[&str]) -> Ran {
        let on = answer.is_some();
        let terminals = Terminals {
            stdin: on,
            stdout: on,
            stderr: on,
        };
        self.host
            .answers
            .borrow_mut()
            .extend(answer.map(String::from));
        fixture::run(&self.sb, &self.host, terminals, false, args)
    }

    /// Whether `doze up` would ask again.
    fn asks(&self) -> bool {
        self.doze(None, &["up"]).code == 9
    }
}

const KEPT: &str = "db moves to the shared container postgres-18, and finds there what that has: nothing the first time. What it holds now is kept, in the container of its own";

/// The one question before a project's data is left behind. Nothing starts or is written down until it is answered yes.
#[test]
fn up_asks_before_the_data_is_somewhere_else() {
    let m = Moved::new();
    let r = m.doze(None, &["up"]);
    assert_eq!(r.code, 9, "{}", r.stderr);
    assert!(
        r.stderr.contains(KEPT) && r.stderr.contains("doze up -y"),
        "{}",
        r.stderr
    );
    let r = m.doze(Some("n"), &["up"]);
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert!(
        r.stdout.contains("nothing was changed"),
        "{}{}",
        r.stdout,
        r.stderr
    );
    assert!(m.asks());
    let plan = m.doze(None, &["up", "--dry-run"]);
    assert_eq!(plan.code, 0, "{}", plan.stderr);
    assert!(
        plan.stdout.contains("ask before its data is left behind"),
        "{}",
        plan.stdout
    );
    assert!(m.asks());
    let r = m.doze(Some("y"), &["up"]);
    assert!(
        r.code != 0 && r.code != 9,
        "it went on to start: {}",
        r.stderr
    );
    assert!(!m.asks(), "it was answered");
}

#[test]
fn minus_y_answers_it() {
    let m = Moved::new();
    let r = m.doze(None, &["up", "-y"]);
    assert!(
        r.stderr.contains(KEPT),
        "it is said all the same: {}",
        r.stderr
    );
    assert!(!m.asks());
}

/// What the app runs: `-y` is in every command it makes, and no answer of a person's. It gets what to ask about, and
/// its yes covers what it showed.
#[test]
fn minus_y_of_a_program_does_not_answer_it() {
    let m = Moved::new();
    let r = m.doze(None, &["--json", "-y", "up"]);
    assert_eq!(r.code, 9, "{}{}", r.stdout, r.stderr);
    let v: serde_json::Value = serde_json::from_str(&r.stdout).unwrap();
    assert_eq!(v["error"]["data_asks"], serde_json::json!([KEPT]));
    assert!(m.asks());
    let shown = v["error"]["data_asks"].to_string();
    let started = |args: &[&str]| m.doze(None, args).code != 9;
    let as_shown = ["--json", "-y", "up", "--data-agreed-as"];
    assert!(!started(&[&as_shown[..], &["[\"another\"]"]].concat()));
    let lint = ["--json", "lint", "--to-start", "--data-agreed-as", &shown];
    assert_eq!(m.doze(None, &lint).code, 0);
    assert!(m.asks(), "lint writes nothing down");
    assert!(started(&[&as_shown[..], &[&shown]].concat()));
    assert!(!m.asks());
}

#[test]
fn a_script_says_it_by_name() {
    let m = Moved::new();
    assert_ne!(
        m.doze(None, &["--json", "-y", "up", "--data-agreed"]).code,
        9
    );
    assert!(!m.asks());
}

/// Any other command that would start the stack leaves the question to `doze up`.
#[test]
fn no_other_command_starts_it_unasked() {
    let m = Moved::new();
    // Windows has no daemon to wake anything yet, and says that first.
    let wake = cfg!(unix).then_some(&["wake", "db"][..]);
    for args in wake.into_iter().chain([&["lint", "--to-start"][..]]) {
        let r = m.doze(None, args);
        assert_eq!(r.code, 9, "{args:?}: {}{}", r.stdout, r.stderr);
        assert!(
            r.stderr.contains(KEPT) && r.stderr.contains("doze up, which asks"),
            "{args:?}: {}",
            r.stderr
        );
    }
    assert!(m.asks());
}

#[test]
fn the_first_forms_words_are_gone() {
    let r = doze(DB, &["status", "--shared"]);
    assert_eq!(r.code, 2, "{}", r.stdout);
    let r = doze("use \"db\" {\n  container = \"postgres\"\n}\n", &["lint"]);
    assert_eq!(r.code, 5, "{}", r.stdout);
}
