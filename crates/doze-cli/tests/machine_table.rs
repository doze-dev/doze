//! One verdict and one fix per machine state, on every surface: for each state, staged
//! in a sandbox's system files and a stand-in keychain, `doze doctor` (its table) and `doze doctor --json`, the app's
//! Settings row and Needs you item (`doze_desk::settings::machine`), its Fix everything plan
//! (`doze_desk::settings::repair`) and, for a stack's domains, the stack page's banner (`machine_names::setup_of`)
//! say the same thing: whether the part is in place, and the command that puts it there. The app only reads
//! doctor's answer, so a surface that words its own verdict or fix fails here.
//!
//! The daemon-older-than-the-app state is the hello's (`doze_control::skew`), checked across `doze status` and the
//! app's banner in tests/skew.rs and the app's `overview/skew_tests.rs`.
#![cfg(target_os = "macos")] // WHY: the machine's names checks are macOS's here (trust_table.rs says why)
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
use doze_desk::library::parse_doctor;
use doze_desk::settings::{machine, repair};
use doze_names::ca::{Ca, ca_dir};
use doze_names::trust_store::fake::{self, Store};
use fixture::{FakeHost, Sandbox};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    ResolverMissing,
    ResolverWrongPort,
    CaUntrusted,
    CaRotated,
    NetdOld,
    HelperMissing,
    PathShadowed,
    NamesOff,
    StackDomains,
}

/// What a state should read as: the doctor line it is about, whether that line is a failure or a warning, the fix
/// it names (a prefix), and the word Fix everything's plan must carry.
struct Want {
    line: &'static str,
    failing: bool,
    fix: &'static str,
    plan: &'static str,
}

fn want(s: State) -> Want {
    let names = |line| Want {
        line,
        failing: true,
        fix: "doze dns-setup",
        plan: "dns-setup",
    };
    match s {
        State::ResolverMissing | State::ResolverWrongPort => names("names: resolver route"),
        State::NetdOld | State::HelperMissing => names("names: network"),
        State::CaUntrusted => Want {
            fix: "doze doctor --fix",
            ..names("names: https")
        },
        State::CaRotated => Want {
            line: "names: earlier certificate",
            failing: false,
            fix: "doze trust --forget ",
            plan: "dns-setup",
        },
        State::PathShadowed => Want {
            line: "path: doze on PATH",
            failing: false,
            fix: "sudo ln -sf ",
            plan: "--link-path",
        },
        State::StackDomains => Want {
            line: "domains: route shop.test",
            failing: true,
            fix: "doze trust",
            plan: "--all-stacks",
        },
        State::NamesOff => Want {
            line: "names",
            failing: false,
            fix: "",
            plan: "",
        },
    }
}

/// Stages `s` on the sandbox: its system files, its keychain, its doze home, the program doctor runs as.
fn stage(s: State, sb: &Sandbox, host: &mut FakeHost) -> Store {
    let system = host.system.clone().unwrap();
    let file = |p: &str, text: &str| {
        let at = system.join(p);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    };
    let mut store = Store::default();
    match s {
        State::ResolverMissing | State::CaUntrusted => {}
        State::ResolverWrongPort => file("etc/resolver/doze", "nameserver 127.0.0.1\nport 9999\n"),
        State::NetdOld => file(
            "Library/LaunchDaemons/dev.doze.netd.plist",
            "<plist>an older doze's job</plist>",
        ),
        State::HelperMissing => file("Library/LaunchDaemons/dev.doze.netd.plist", "<plist/>"),
        State::CaRotated => {
            // The root this home used before a rotation: still trusted, its key gone with its home.
            let gone = sb.root.join("gone");
            Ca::load_or_create(&ca_dir(&gone)).unwrap();
            let pem = std::fs::read_to_string(ca_dir(&gone).join("root.crt")).unwrap();
            store.admin.insert(fake::fingerprint(&pem).unwrap());
            store.certs.push(pem);
            std::fs::remove_dir_all(&gone).unwrap();
        }
        State::PathShadowed => {
            let own = sb.root.join("Doze.app/Contents/MacOS/doze-app");
            std::fs::create_dir_all(own.parent().unwrap()).unwrap();
            std::fs::write(&own, "").unwrap();
            host.exe = Some(own);
            file("opt/homebrew/bin/doze", "Homebrew's doze");
        }
        State::NamesOff => drop(host.env.insert("DOZE_ZONE".into(), "off".into())),
        State::StackDomains => {
            let routes = doze_names::routes::Routes::open(&sb.home());
            routes
                .record(&dir(&sb.project()), &["shop.test".to_owned()])
                .unwrap();
            // A second stack, elsewhere (a stack counts while its folder has a doze.hcl).
            let other = sb.root.join("other");
            std::fs::create_dir_all(&other).unwrap();
            std::fs::write(other.join("doze.hcl"), "").unwrap();
            routes
                .record(&dir(&other), &["other.test".to_owned()])
                .unwrap();
        }
    }
    if matches!(s, State::CaUntrusted) {
        Ca::load_or_create(&ca_dir(&sb.home())).unwrap();
    }
    store
}

fn dir(p: &Path) -> String {
    std::fs::create_dir_all(p).unwrap();
    p.canonicalize().unwrap().display().to_string()
}

/// The stack of the project in `p`, as the app has it.
fn stack_in(p: &Path) -> doze_desk::StackView {
    let mut st = doze_desk::StackView::new(doze_desk::StackKey::new(p));
    st.dir = dir(p);
    st
}

#[test]
fn every_surface_says_the_same_verdict_and_fix_for_every_machine_state() {
    for s in [
        State::ResolverMissing,
        State::ResolverWrongPort,
        State::CaUntrusted,
        State::CaRotated,
        State::NetdOld,
        State::HelperMissing,
        State::PathShadowed,
        State::NamesOff,
        State::StackDomains,
    ] {
        let (sb, mut host, _) = setup::prepare(&["project pinned".to_owned()]);
        host.env.remove("DOZE_ZONE");
        host.person_home = Some(sb.root.join("person/.doze"));
        let store = stage(s, &sb, &mut host);
        fake::install(store);
        agree(s, &sb, &host);
        fake::take();
    }
}

fn agree(s: State, sb: &Sandbox, host: &FakeHost) {
    let w = want(s);
    let run = |args: &[&str]| fixture::run(sb, host, Terminals::default(), false, args);
    let json = run(&["doctor", "--look", "--json"]).stdout;
    let (name, fix) = doctor_says(s, &w, &json);
    table_says(s, &w, &run(&["doctor", "--look"]).stdout, &name, &fix);
    app_says(s, &w, sb, &json, &name, &fix);
}

/// Doctor's `--json` line for the state: its name and its fix.
fn doctor_says(s: State, w: &Want, json: &str) -> (String, String) {
    let v: serde_json::Value = serde_json::from_str(json).unwrap();
    let lines = v["data"]["checks"].as_array().unwrap().clone();
    let line = lines
        .iter()
        .find(|c| c["name"].as_str().is_some_and(|n| n.starts_with(w.line)))
        .unwrap_or_else(|| panic!("{s:?}: no {} line in {json}", w.line));
    let fix = line["fix"].as_str().unwrap_or_default().to_owned();
    assert_eq!(
        line["state"].as_str() == Some("fail"),
        w.failing,
        "{s:?}: {line}"
    );
    assert!(fix.starts_with(w.fix), "{s:?}: doctor's fix {fix:?}");
    (line["name"].as_str().unwrap().to_owned(), fix)
}

/// The table: the same mark, and the same command under the line (or in its words).
fn table_says(s: State, w: &Want, table: &str, name: &str, fix: &str) {
    let row = table
        .lines()
        .position(|l| l.contains(name))
        .unwrap_or_else(|| panic!("{s:?}: {name} not in\n{table}"));
    let mark = match (w.failing, fix.is_empty()) {
        (true, _) => "✗",
        (false, true) => "✓",
        (false, false) => "!",
    };
    assert!(
        table.lines().nth(row).unwrap().contains(mark),
        "{s:?}:\n{table}"
    );
    if !fix.is_empty() {
        assert!(
            table.lines().skip(row).take(6).any(|l| l.contains(fix)),
            "{s:?}: the table names {fix:?}\n{table}"
        );
    }
}

/// The app: Settings, Needs you, Fix everything and the stack's banner read doctor's answer and nothing else.
fn app_says(s: State, w: &Want, sb: &Sandbox, json: &str, name: &str, fix: &str) {
    let doctor = parse_doctor(json).unwrap();
    let parts = machine::parts(&doctor);
    if s == State::NamesOff {
        // Switched off: nothing for the names on any surface (the app draws its own neutral row, `names_off`).
        assert!(
            parts
                .iter()
                .all(|p| p.section != "names" || p.fix.is_empty()),
            "{s:?}"
        );
        let plan = repair::steps_with(&parts, None, true);
        assert!(
            plan.iter()
                .all(|p| p.args.first().is_none_or(|a| a != "dns-setup")),
            "{s:?}"
        );
        return;
    }
    let short = name.split_once(": ").map_or(name, |(_, n)| n);
    let part = parts.iter().find(|p| p.name == short).unwrap();
    assert_eq!(
        (part.ok, part.fix.as_str()),
        (!w.failing, fix),
        "{s:?}: Settings"
    );
    let needs = machine::attention_parts(&doctor);
    let item = needs.iter().find(|p| p.name == short).unwrap();
    assert_eq!(
        (item.ok, item.fix.as_str()),
        (!w.failing, fix),
        "{s:?}: Needs you"
    );
    let own = PathBuf::from("/Applications/Doze.app/Contents/MacOS/doze");
    let plan = repair::steps_with(&parts, Some(&own), false);
    let words: Vec<&str> = plan
        .iter()
        .flat_map(|p| p.args.iter())
        .map(String::as_str)
        .collect();
    assert!(words.contains(&w.plan), "{s:?}: Fix everything: {words:?}");
    if s == State::StackDomains {
        let banner = doze_desk::machine_names::setup_of(&stack_in(&sb.project()), &doctor).unwrap();
        assert_eq!(banner.command, fix, "{s:?}: the stack page's banner");
        assert_eq!(banner.text, "shop.test is not reachable here yet");
        let other = stack_in(&sb.root.join("other"));
        let other = doze_desk::machine_names::setup_of(&other, &doctor);
        assert!(
            other.is_some(),
            "{s:?}: every stack doctor reports on has its own verdict"
        );
    }
}
