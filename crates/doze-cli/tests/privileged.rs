//! The privileged commands (`dns-setup`, `trust`, `doctor --fix`) end to end in-process, with the machine's files
//! under the sandbox and a host that records each script it is handed and runs none (the Lima VM runs them for real:
//! scripts/core-privileged-e2e-linux.sh; on macOS, tools/machine-test/ on the owner's Mac, since the Go-based
//! macOS script was retired with the Go doze).
//!
//! What is pinned: `--dry-run` shows the script and hands nothing over; a run hands over exactly one script (one
//! prompt), the system's prompt only when the app asked for it (`DOZE_ADMIN_PROMPT=1`); a cancelled prompt says the
//! words the app looks for; `doctor --fix` puts the zone and the stack's domains in the same script.
#![cfg(any(target_os = "macos", target_os = "linux"))] // WHY: the sh scripts; Windows' are doze-names' and CI's
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;
#[path = "support/setup.rs"]
#[allow(dead_code)] // WHY: the transcripts' daemon helpers are not used here
mod setup;

use doze_cli::Terminals;
use doze_cli::ctx::Refused;
use fixture::{FakeHost, Ran, Sandbox};

const DOMAIN: &str = "dev.p1-cli-test.example";

/// A project with the zone on, the machine's files under the sandbox (a hosts file, as Linux setup reads one).
fn machine() -> (Sandbox, FakeHost) {
    let (sb, mut host, _) = setup::prepare(&["project pinned".to_owned()]);
    host.env.remove("DOZE_ZONE");
    let etc = sb.root.join("system/etc");
    std::fs::create_dir_all(&etc).unwrap();
    std::fs::write(etc.join("hosts"), "127.0.0.1 localhost\n").unwrap();
    (sb, host)
}

/// The domain recorded for the project, as its daemon does when the stack comes up.
fn record_domain(sb: &Sandbox) {
    let key = doze_doctor::domains::key(&sb.project());
    doze_names::routes::Routes::open(&sb.home())
        .record(&key, &[DOMAIN.to_owned()])
        .unwrap();
}

fn doze(sb: &Sandbox, host: &FakeHost, args: &[&str]) -> Ran {
    fixture::run(sb, host, Terminals::default(), false, args)
}

fn handed(host: &FakeHost) -> Vec<(String, String, bool)> {
    host.privileged.borrow().clone()
}

#[test]
fn dry_run_shows_the_script_and_hands_nothing_over() {
    let (sb, host) = machine();
    for args in [
        &["dns-setup", "--dry-run"][..],
        &["dns-setup", "--print"],
        &["doctor", "--print-fix"],
        &["doctor", "--fix", "--dry-run"],
    ] {
        let ran = doze(&sb, &host, args);
        assert_eq!(ran.code, 0, "{args:?}: {}", ran.stderr);
        assert!(ran.stdout.starts_with("# "), "{args:?}: {}", ran.stdout);
        assert!(
            ran.stdout.contains("sudo sh <<'DOZE_SETUP'"),
            "{}",
            ran.stdout
        );
        assert!(
            ran.stdout
                .contains(&sb.root.join("system").display().to_string())
        );
    }
    let ran = doze(&sb, &host, &["dns-setup", "--dry-run", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&ran.stdout).unwrap();
    assert_eq!(v["data"]["dry_run"], true);
    assert_eq!(v["data"]["applies_with"], "doze dns-setup");
    assert_eq!(v["data"]["shell"], "sh");
    assert!(v["data"]["script"].as_str().unwrap().contains("set -e"));
    assert!(handed(&host).is_empty());
}

/// One script, under sudo from a terminal; the setup is then checked, and with no real daemon behind the fake runner
/// it says the setup ran but is not in place (exit 10, the machine's problem), never "set up".
#[test]
fn a_run_hands_over_one_script_then_checks() {
    let (sb, host) = machine();
    let ran = doze(&sb, &host, &["dns-setup"]);
    let got = handed(&host);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(
        !got[0].2,
        "a terminal run asks sudo, not the system's prompt"
    );
    assert_eq!(ran.code, 10, "{}\n{}", ran.stdout, ran.stderr);
    assert!(ran.stderr.contains("setup ran, but"), "{}", ran.stderr);
    assert!(ran.stdout.contains("names: "), "{}", ran.stdout);
}

#[test]
fn the_app_gets_the_system_prompt_and_a_cancel_in_its_words() {
    let (sb, mut host) = machine();
    host.env.insert("DOZE_ADMIN_PROMPT".into(), "1".into());
    host.refuse = Some(Refused::Cancelled);
    let ran = doze(&sb, &host, &["dns-setup"]);
    let got = handed(&host);
    assert_eq!(got.len(), 1);
    assert!(got[0].2, "the app asked for the system's prompt");
    assert_eq!(ran.code, 1);
    // The app's doze_outcome looks for these words in what the command printed.
    assert!(
        ran.stderr
            .contains("the administrator prompt was cancelled"),
        "{}",
        ran.stderr
    );
    host.refuse = Some(Refused::Failed("launchctl: no such file".into()));
    let ran = doze(&sb, &host, &["dns-setup"]);
    assert_eq!(ran.code, 10);
    assert!(
        ran.stderr.contains("launchctl: no such file"),
        "{}",
        ran.stderr
    );
}

#[test]
fn check_reports_each_part_and_the_fix() {
    let (sb, host) = machine();
    let ran = doze(&sb, &host, &["dns-setup", "--check"]);
    assert_eq!(ran.code, 1, "{}", ran.stdout);
    assert!(ran.stdout.contains("names: "), "{}", ran.stdout);
    assert!(
        ran.stderr.contains("doze dns-setup (one sudo)"),
        "{}",
        ran.stderr
    );
    let ran = doze(&sb, &host, &["doctor", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&ran.stdout).unwrap();
    let names: Vec<&serde_json::Value> = v["data"]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["name"].as_str().unwrap().starts_with("names: "))
        .collect();
    assert!(!names.is_empty());
    // The machine contract the app reads: `ok` on every check, the fix on a failing one.
    assert!(names.iter().all(|c| c["ok"].is_boolean()));
    assert!(names.iter().filter(|c| c["ok"] == false).all(|c| {
        // https for the names is set up with them, by the one-password repair.
        let fix = if c["name"] == "names: https" {
            "doze doctor --fix"
        } else {
            "doze dns-setup"
        };
        c["fix"] == fix
    }));
    let https = names.iter().find(|c| c["name"] == "names: https").unwrap();
    assert_eq!(https["ok"], false, "a fresh home has no authority: {https}");
    assert!(
        https["detail"]
            .as_str()
            .unwrap()
            .contains("https:// names are refused until doze doctor --fix"),
        "{https}"
    );
    assert!(handed(&host).is_empty());
}

/// `doctor --fix` with the zone missing and a recorded domain: one script for both, one prompt.
#[test]
fn the_repair_is_one_prompt_for_the_zone_and_the_domains() {
    let (sb, host) = machine();
    record_domain(&sb);
    let ran = doze(&sb, &host, &["doctor", "--fix", "--dry-run"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    let first = ran.stdout.lines().next().unwrap();
    assert!(first.contains("; and "), "{first}");
    assert!(first.contains(DOMAIN), "{first}");
    // Nothing really ran behind the recorder: the parts still missing make it exit 10, never a pass.
    let ran = doze(&sb, &host, &["doctor", "--fix"]);
    assert_eq!(ran.code, 10, "{}\n{}", ran.stdout, ran.stderr);
    assert!(ran.stderr.contains("setup ran, but"), "{}", ran.stderr);
    let got = handed(&host);
    assert_eq!(got.len(), 1, "one prompt: {got:?}");
    assert!(got[0].1.contains(DOMAIN));
    let ran = doze(&sb, &host, &["doctor"]);
    assert!(
        ran.stdout.contains(&format!("domains: route {DOMAIN}")),
        "{}",
        ran.stdout
    );
}

#[test]
fn trust_routes_the_recorded_domains() {
    let (sb, host) = machine();
    record_domain(&sb);
    let ran = doze(&sb, &host, &["trust", "--check"]);
    assert_eq!(ran.code, 1, "{}", ran.stdout);
    assert!(
        ran.stdout.contains(&format!("route {DOMAIN}")),
        "{}",
        ran.stdout
    );
    assert!(
        ran.stderr.contains("doze trust (one sudo)"),
        "{}",
        ran.stderr
    );

    let ran = doze(&sb, &host, &["trust", "--dry-run"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(ran.stdout.contains(DOMAIN), "{}", ran.stdout);
    assert!(handed(&host).is_empty());

    // Nothing really ran behind the recorder, so the route is still missing: said, exit 10.
    let ran = doze(&sb, &host, &["trust"]);
    assert_eq!(ran.code, 10, "{}", ran.stderr);
    assert!(
        ran.stderr.contains("is still not in place"),
        "{}",
        ran.stderr
    );
    assert_eq!(handed(&host).len(), 1);
    assert!(
        ran.stdout
            .contains(&format!("✓ https://{DOMAIN}  once the stack is up")),
        "{}",
        ran.stdout
    );

    let ran = doze(&sb, &host, &["trust", "--remove", "--dry-run"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(ran.stdout.contains(DOMAIN), "{}", ran.stdout);
    assert_eq!(handed(&host).len(), 1, "a dry run hands nothing over");

    let ran = doze(&sb, &host, &["trust", "--remove"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    let scripts = handed(&host);
    assert_eq!(scripts.len(), 2, "one prompt for the removal");
    // macOS keeps using a resolver file written, or listing one removed, until mDNSResponder is told (seen on macOS
    // 27 for both): the HUP follows the write and the removal, in the same script.
    if cfg!(target_os = "macos") {
        const HUP: &str = "killall -HUP mDNSResponder 2>/dev/null || true";
        let file = format!("'/etc/resolver/{DOMAIN}'");
        for (script, change) in [
            (
                &scripts[0].1,
                format!("mv -f '/etc/.doze-resolver-{DOMAIN}.tmp' {file}"),
            ),
            (&scripts[1].1, format!("rm -f {file}")),
        ] {
            let (at, hup) = (script.find(&change), script.find(HUP));
            assert!(
                at.is_some() && hup.is_some() && at < hup,
                "{change:?} then the HUP:\n{script}"
            );
        }
    }
}

/// After root's part, as the person and with no second prompt, doze trust looks at what macOS has taken up
/// (`scutil --dns`): a route it wrote that the listing lacks is said, with the one command that has macOS read it;
/// one that is listed is not mentioned; and with no listing to read, nothing is judged.
#[cfg(target_os = "macos")]
#[test]
fn trust_says_when_macos_has_not_taken_up_a_route_it_wrote() {
    let unlisted = "macOS has not taken up the route for";
    for (listed, said) in [
        (Some(vec!["doze".to_owned()]), true),
        (Some(vec!["doze".to_owned(), DOMAIN.to_owned()]), false),
        (None, false),
    ] {
        let (sb, mut host) = machine();
        host.listed = std::cell::RefCell::new(listed.clone());
        record_domain(&sb);
        let ran = doze(&sb, &host, &["trust"]);
        assert_eq!(
            handed(&host).len(),
            1,
            "one prompt, no other: {}",
            ran.stderr
        );
        assert_eq!(
            ran.stdout.contains(&format!("{unlisted} {DOMAIN} yet")),
            said,
            "{listed:?}:\n{}",
            ran.stdout
        );
        assert_eq!(
            ran.stdout
                .contains("printf 'notify State:/Network/PrivateDNS\\n' | sudo /usr/sbin/scutil"),
            said,
            "the one command that fixes it, only when needed:\n{}",
            ran.stdout
        );
    }
}

#[test]
fn uninstall_shows_and_runs_one_script() {
    let (sb, host) = machine();
    let ran = doze(&sb, &host, &["dns-setup", "--uninstall", "--dry-run"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(ran.stdout.starts_with("# "), "{}", ran.stdout);
    let ran = doze(&sb, &host, &["dns-setup", "--uninstall"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(handed(&host).len(), 1);
    assert!(ran.stdout.contains("✓ removed"));
}

/// The network daemon dns-setup installs is this program, and a word the app's argv dispatch hands to the CLI.
#[test]
fn the_daemon_word_is_a_command() {
    assert!(doze_cli::is_command(doze_names::HELPER_ARG));
}

/// A look or a dry run never makes an authority: `--rotate` with either is refused before anything happens.
#[test]
fn rotate_never_runs_with_check_or_dry_run() {
    let (sb, host) = machine();
    record_domain(&sb);
    for extra in ["--check", "--dry-run", "--print"] {
        let ran = doze(&sb, &host, &["trust", "--rotate", extra]);
        assert_eq!(ran.code, 2, "{extra}: {}", ran.stderr);
    }
    assert!(!sb.home().join("ca").exists(), "no authority was made");
    assert!(handed(&host).is_empty());
}

/// The domains' part trusts the authority only when a domain is served from it: with the stack down it routes the
/// domain alone, even with an authority on disk. The rest of the repair (one password heals everything) still trusts
/// it for the .doze names, as its own part, when the names are on; with them off, nothing trusts it.
#[test]
fn an_authority_no_domain_uses_is_not_trusted() {
    let (sb, host) = machine();
    record_domain(&sb);
    doze_names::ca::Ca::load_or_create(&doze_names::ca::ca_dir(&sb.home())).unwrap();
    let ran = doze(&sb, &host, &["trust", "--dry-run"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(ran.stdout.contains(DOMAIN), "{}", ran.stdout);
    assert!(
        !ran.stdout
            .contains(&format!("route {DOMAIN} to doze; trust")),
        "{}",
        ran.stdout
    );
    let mut off = host;
    off.env.insert("DOZE_ZONE".into(), "off".into());
    let ran = doze(&sb, &off, &["trust", "--dry-run"]);
    assert!(
        !ran.stdout.contains("certificate authority"),
        "{}",
        ran.stdout
    );
}

/// With no domain the authority still serves the stack's .doze names: `--check` says how https stands for them,
/// `--rotate` makes a new authority and trusts it under one prompt (what doctor's broken-authority line names), and
/// `--remove` leaves it while the zone is on.
#[test]
fn trust_without_domains_checks_rotates_and_keeps_https_for_the_names() {
    let (sb, host) = machine();
    let ran = doze(&sb, &host, &["trust", "--check"]);
    assert_eq!(ran.code, 1, "{}", ran.stdout);
    assert!(ran.stdout.contains("names: https"), "{}", ran.stdout);
    assert!(
        ran.stderr.contains("doze doctor --fix (one sudo)"),
        "{}",
        ran.stderr
    );
    assert!(handed(&host).is_empty());

    let ran = doze(&sb, &host, &["trust", "--rotate"]);
    assert_ne!(ran.code, 2, "{}", ran.stderr);
    assert!(
        ran.stdout.contains("new certificate authority"),
        "{}",
        ran.stdout
    );
    let root = doze_names::ca::ca_dir(&sb.home()).join("root.crt");
    assert!(root.is_file(), "the new authority was made");
    let scripts = handed(&host);
    assert_eq!(scripts.len(), 1, "one prompt");
    assert!(
        scripts[0].1.contains(&root.display().to_string()),
        "it trusts the new root: {}",
        scripts[0].1
    );

    let ran = doze(&sb, &host, &["trust", "--remove"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(root.is_file(), "the zone's authority stays: {}", ran.stdout);
    assert!(
        ran.stdout
            .contains("the certificate authority stays: it serves the .doze names"),
        "said: {}",
        ran.stdout
    );

    // The last stack with a domain leaves while the names are on: its route goes, the authority and its trust stay.
    record_domain(&sb);
    let before = handed(&host).len();
    let ran = doze(&sb, &host, &["trust", "--remove"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(root.is_file(), "the zone's authority stays: {}", ran.stdout);
    assert!(
        ran.stdout.contains("the certificate authority stays"),
        "{}",
        ran.stdout
    );
    let scripts = handed(&host);
    let as_you = host.as_you.borrow().clone();
    assert_eq!(scripts.len(), before + 1, "one prompt, for the route");
    let last = (&scripts[before].1, &as_you[before]);
    assert!(
        !last.0.contains("delete-certificate")
            && !last.0.contains("certutil")
            && last.1.0.is_empty()
            && last.1.1.is_empty(),
        "the authority's trust is not touched: {last:?}"
    );
}

/// A cancelled `trust --remove` leaves the record as it was, so the routes are not taken for stale.
#[test]
fn a_cancelled_remove_keeps_the_record() {
    let (sb, mut host) = machine();
    record_domain(&sb);
    host.refuse = Some(Refused::Cancelled);
    let ran = doze(&sb, &host, &["trust", "--remove"]);
    assert_eq!(ran.code, 1, "{}", ran.stderr);
    let stack = doze_doctor::domains::StackDomains::recorded(&sb.home(), &sb.project());
    assert_eq!(stack.domains, [DOMAIN]);
}

#[test]
fn doctor_dry_run_needs_fix() {
    let (sb, host) = machine();
    let ran = doze(&sb, &host, &["doctor", "--dry-run"]);
    assert_eq!(ran.code, 2, "{}", ran.stderr);
}
