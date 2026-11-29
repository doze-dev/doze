//! The repairs doze makes with no password, through doze's repair helper (`doze_names::fixd`), end to end in-process:
//! a host whose helper is a stand-in (it records each verb and does to the sandbox's system folder what fixd would do
//! to the machine's) and whose resolver listing is scripted. Nothing reaches the real machine.
//!
//! What is pinned: `doze doctor` repairs a missing zone route and asks to start a stopped network daemon, records
//! only a repair its check confirms and says it as `fixed: …` (then, on the next run, from the record); `--look`
//! changes nothing; a machine with no helper gets the hint to install it, and one never set up gets no repair at all.
//! After `doze trust`, a route macOS has not taken up is reloaded through the helper, recorded and said; one the
//! helper's rate limit held off is checked again without a claim; with no helper the one command and the hint are said.
#![cfg(target_os = "macos")] // WHY: the helper and the routes it repairs are macOS's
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

use doze_cli::{Host, Terminals};
use doze_names::fixd::{Reply, Verb};
use doze_names::fixd_client::{Asked, INSTALL_HINT};
use fixture::{FakeHost, Ran, Sandbox};

const DOMAIN: &str = "dev.selfrepair-cli-test.example";

fn done(verb: Verb) -> Asked {
    Asked::Done(Reply {
        ok: true,
        verb: Some(verb.word().into()),
        said: verb.says().into(),
        refused: None,
        retry_ms: None,
    })
}

/// A project with the zone on, its machine set up by this build (the network daemon's job in place) but for the
/// zone's route, which is missing.
fn machine(answer: Option<Asked>) -> (Sandbox, FakeHost) {
    let (sb, mut host, _) = setup::prepare(&["project pinned".to_owned()]);
    host.env.remove("DOZE_ZONE");
    host.fixd_answer = answer;
    let paths = host.setup_paths();
    // What fixd's zone-route writes, under the sandbox.
    let port = doze_names::resolver_addr()
        .rsplit(':')
        .next()
        .unwrap()
        .to_owned();
    std::fs::create_dir_all(&paths.resolver_dir).unwrap();
    host.fixd_writes = Some((
        paths.resolver_dir.join("doze"),
        format!("nameserver 127.0.0.1\nport {port}\n"),
    ));
    std::fs::create_dir_all(paths.launchd_job.parent().unwrap()).unwrap();
    std::fs::write(
        &paths.launchd_job,
        format!(
            "<key>DOZE_NETD_VERSION</key><string>{}</string>",
            doze_names::netd::VERSION_DARWIN
        ),
    )
    .unwrap();
    (sb, host)
}

fn doze(sb: &Sandbox, host: &FakeHost, args: &[&str]) -> Ran {
    fixture::run(sb, host, Terminals::default(), false, args)
}

fn asked(host: &FakeHost) -> Vec<Verb> {
    host.fixd_asked.borrow().clone()
}

#[test]
fn doctor_repairs_the_zone_route_records_it_and_says_so() {
    let (sb, host) = machine(Some(done(Verb::ZoneRoute)));
    let ran = doze(&sb, &host, &["doctor"]);
    assert!(
        asked(&host).starts_with(&[Verb::ZoneRoute]),
        "{:?}",
        asked(&host)
    );
    assert!(
        host.privileged.borrow().is_empty(),
        "no password: {:?}",
        host.privileged.borrow()
    );
    assert!(
        ran.stdout.contains("fixed: resolver route")
            && ran
                .stdout
                .contains("the zone's route /etc/resolver/doze was missing"),
        "{}",
        ran.stdout
    );
    let fixed = doze_names::fixed::recent(&sb.home());
    assert_eq!(fixed.len(), 1, "only what its check confirmed: {fixed:?}");
    assert!(fixed[0].how.starts_with("fixd zone-route"), "{fixed:?}");
    assert!(
        fixed[0].evidence.contains("check of resolver route passed"),
        "{fixed:?}"
    );
    // The stand-in cannot start a daemon: the kick is said as tried, never as fixed.
    assert!(asked(&host).contains(&Verb::KickNetd));
    assert!(ran.stdout.contains("repair: network"), "{}", ran.stdout);

    // The next run finds the route in place: not asked again, and the record's repair is said.
    host.fixd_asked.borrow_mut().clear();
    let ran = doze(&sb, &host, &["doctor"]);
    assert!(
        !asked(&host).contains(&Verb::ZoneRoute),
        "{:?}",
        asked(&host)
    );
    assert!(
        ran.stdout
            .contains("ago: the zone's route /etc/resolver/doze was missing"),
        "{}",
        ran.stdout
    );
}

#[test]
fn doctor_look_changes_nothing() {
    let (sb, host) = machine(Some(done(Verb::ZoneRoute)));
    let ran = doze(&sb, &host, &["doctor", "--look"]);
    assert!(asked(&host).is_empty(), "{:?}", asked(&host));
    assert!(!host.setup_paths().resolver_dir.join("doze").exists());
    assert!(doze_names::fixed::recent(&sb.home()).is_empty());
    assert!(!ran.stdout.contains("fixed"), "{}", ran.stdout);
    let ran = doze(&sb, &host, &["doctor", "--look", "--fix"]);
    assert_ne!(ran.code, 0, "--look and --fix do not go together");
}

#[test]
fn doctor_without_a_helper_says_how_to_install_it() {
    let (sb, host) = machine(None);
    let ran = doze(&sb, &host, &["doctor"]);
    assert_eq!(asked(&host), [Verb::ZoneRoute], "asked once, then no more");
    assert!(
        ran.stdout.contains("repair helper") && ran.stdout.contains("doze doctor --fix"),
        "{}",
        ran.stdout
    );
    assert!(doze_names::fixed::recent(&sb.home()).is_empty());
    assert!(INSTALL_HINT.starts_with("doze doctor --fix"));
}

#[test]
fn a_machine_never_set_up_gets_no_repair() {
    let (sb, host) = machine(Some(done(Verb::ZoneRoute)));
    std::fs::remove_file(host.setup_paths().launchd_job).unwrap();
    let _ = doze(&sb, &host, &["doctor"]);
    assert!(asked(&host).is_empty(), "{:?}", asked(&host));
    // Nor one set up by an older doze: that is setup's work (it installs the helper too).
    std::fs::write(
        host.setup_paths().launchd_job,
        "<key>DOZE_NETD_VERSION</key><string>5</string>",
    )
    .unwrap();
    let _ = doze(&sb, &host, &["doctor"]);
    assert!(asked(&host).is_empty(), "{:?}", asked(&host));
}

fn record_domain(sb: &Sandbox) {
    let key = doze_doctor::domains::key(&sb.project());
    doze_names::routes::Routes::open(&sb.home())
        .record(&key, &[DOMAIN.to_owned()])
        .unwrap();
}

/// After doze trust, each way the helper can answer a route macOS has not taken up.
#[test]
fn trust_has_the_helper_reload_a_route_macos_has_not_taken_up() {
    let rate = Asked::Refused(Reply {
        ok: false,
        verb: Some("reload".into()),
        said: "done too recently; again in 3000 ms".into(),
        refused: Some("rate".into()),
        retry_ms: Some(3000),
    });
    // (the helper's answer, whether a repair is said and recorded, whether the install hint is said); the by-hand
    // command is said whenever the route is still not taken up.
    let cases = [
        (Some(done(Verb::Reload)), true, false),
        (Some(rate), false, false),
        (None, false, true),
    ];
    for (answer, fixed, manual) in cases {
        let (sb, mut host) = machine(answer.clone());
        host.listed = std::cell::RefCell::new(Some(vec!["doze".into()]));
        host.listed_after_reload = Some(vec!["doze".into(), DOMAIN.into()]);
        if !matches!(answer, Some(Asked::Done(_))) {
            // Without a reload macOS lists it all the same a little later, or (no helper) not at all.
            host.listed_after_reload = None;
        }
        record_domain(&sb);
        let ran = doze(&sb, &host, &["trust"]);
        assert_eq!(asked(&host), [Verb::Reload], "{answer:?}");
        assert_eq!(host.privileged.borrow().len(), 1, "one prompt, no other");
        assert_eq!(
            ran.stdout.contains(&format!(
                "✓ fixed: macOS had not taken up the route for {DOMAIN}"
            )),
            fixed,
            "{answer:?}:\n{}",
            ran.stdout
        );
        assert_eq!(
            doze_names::fixed::recent(&sb.home()).len(),
            usize::from(fixed),
            "{answer:?}"
        );
        assert_eq!(
            ran.stdout.contains(doze_names::trust_store::MANUAL_POKE),
            !fixed,
            "{answer:?}:\n{}",
            ran.stdout
        );
        assert_eq!(
            ran.stdout.contains(INSTALL_HINT),
            manual,
            "{answer:?}:\n{}",
            ran.stdout
        );
    }
}

/// A helper installed for another zone resolver port (the zone's DOZE_ZONE_RESOLVER changed since setup): doctor says
/// so once, as setup's to fix, and never asks it to rewrite the route (it would write its own port, every run).
#[test]
fn a_helper_for_another_port_is_said_and_never_rewrites_the_route() {
    let (sb, host) = machine(Some(done(Verb::ZoneRoute)));
    let job = host.setup_paths().fixd_job;
    std::fs::write(
        &job,
        "<array>\n<string>/x/dev.doze.netd</string>\n<string>--doze-fixd</string>\n<string>501</string>\n\
         <string>1</string>\n</array>",
    )
    .unwrap();
    let ran = doze(&sb, &host, &["doctor"]);
    assert!(
        !asked(&host).contains(&Verb::ZoneRoute),
        "{:?}",
        asked(&host)
    );
    assert!(
        ran.stdout
            .contains("installed for the zone resolver on port 1")
            && ran.stdout.contains("run doze dns-setup"),
        "{}",
        ran.stdout
    );
    assert!(doze_names::fixed::recent(&sb.home()).is_empty());
}
