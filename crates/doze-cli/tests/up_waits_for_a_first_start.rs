//! `doze up` after an edit of doze.hcl has to start the daemon again, and does not while a first start is at work, which
//! that would cut: it says what it waits for, and Ctrl-C leaves everything as it was. The daemon is a scripted one.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;
#[path = "support/setup.rs"]
mod setup;

use doze_cli::Terminals;

const HCL: &str = "file project/doze.hcl stack = \"shop\"\\ncontainer \"db\" {\\n  image = \"postgres:18\"\\n  port = 5432\\n  volume \"data\" { path = \"/var/lib/postgresql\" }\\n}\\n";

fn prepare() -> Option<(
    fixture::Sandbox,
    fixture::FakeHost,
    doze_control::fixture::FixtureDaemon,
)> {
    if !setup::sockets() {
        return None;
    }
    let lines = ["project bare", HCL, "daemon first-start-at-work"].map(str::to_owned);
    let (sb, host, d) = setup::prepare(&lines);
    started_then_edited(&sb);
    Some((sb, host, d.unwrap()))
}

/// The daemon started with doze.hcl as it is, and a block that has nothing to do with the database was added since.
fn started_then_edited(sb: &fixture::Sandbox) {
    let config = sb.project().join("doze.hcl");
    setup::recorded(sb);
    let text = std::fs::read_to_string(&config).unwrap();
    let side = "app \"side\" {\n  run = \"exec sleep 600\"\n}\n";
    std::fs::write(&config, format!("{text}{side}")).unwrap();
}

#[test]
fn an_edit_does_not_cut_a_first_start() {
    let Some((sb, host, d)) = prepare() else {
        return;
    };
    let press = host.interrupt.clone();
    let config = sb.project().join("doze.hcl");
    let key = doze_projects::StackKey::for_config(&sb.home(), &config);
    let run = doze_daemon::ctl::RunDir::of(key.dir());
    let presses = std::thread::spawn(move || {
        // Nobody is held up by it meanwhile.
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let most = Some(std::time::Duration::from_millis(700));
        let lock = doze_daemon::ctl::StackLock::take_saying(&run, most, &mut |_| {});
        press.raise();
        lock.unwrap().is_some()
    });
    let ran = fixture::run(&sb, &host, Terminals::default(), false, &["up"]);
    assert!(presses.join().unwrap(), "it waits with the stack's lock");
    assert_eq!(ran.code, 130, "{}", ran.stderr);
    for it in [
        "would cut the first start of db: waiting for it",
        "db: nothing listens on its port 5432 yet",
        "nothing was stopped or changed",
    ] {
        assert!(ran.stderr.contains(it), "{it}: {}", ran.stderr);
    }
    let asked = d.requests();
    assert!(asked.iter().filter(|r| r.op == "data").count() > 1);
    assert!(!asked.iter().any(|r| r.op == "up"), "{asked:?}");
}

#[test]
fn a_dry_run_says_that_it_would_wait() {
    let Some((sb, host, _d)) = prepare() else {
        return;
    };
    let args = ["up", "--dry-run"];
    let ran = fixture::run(&sb, &host, Terminals::default(), false, &args);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    let at = |what: &str| {
        ran.stdout
            .find(what)
            .unwrap_or_else(|| panic!("{what}: {}", ran.stdout))
    };
    assert!(at("wait for the first start of db") < at("restart the daemon"));
}
