//! A plain `doze up` of a project with a block that `doze off` turned off: the built `doze` with its real daemon.
#![cfg(unix)] // WHY: the computer of the tests that restart it is one with a login item
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[allow(dead_code)]
#[path = "support/computer.rs"]
mod computer;
#[path = "support/program.rs"]
mod program;

use computer::{Computer, On, until};

/// `api` needs `db`, and `zz` comes last.
fn with_needs(c: &Computer) -> On<'_> {
    let p = c.project("shop");
    let app = |name: &str, more: &str| {
        format!("app \"{name}\" {{\n  run = \"echo up > {name}.ran && exec sleep 600\"\n{more}}}\n")
    };
    p.write(
        &[
            app("db", ""),
            app("api", "  after = [app.db]\n"),
            app("zz", ""),
        ]
        .concat(),
    );
    p
}

/// Its start is a person's own, and the one after a restart: both keep what is off.
#[test]
fn an_up_passes_over_what_is_off_and_starts_the_rest() {
    let c = Computer::new("over");
    let p = with_needs(&c);
    p.up();
    assert!(p.doze(&["off", "db"]).ok);
    for after_a_restart in [false, true] {
        match after_a_restart {
            true => {
                p.power_loss();
                c.restarts();
            }
            false => assert!(p.doze(&["sleep"]).ok),
        }
        for name in ["db", "api", "zz"] {
            let _ = std::fs::remove_file(p.dir.join(format!("{name}.ran")));
        }
        let plan = p.doze(&["up", "--dry-run"]);
        let ran = p.doze(&["up"]);
        for said in [plan, ran] {
            let db = "db is off, so up does not start it: doze on db switches it on";
            let api = "api does not start: it needs db, which is off";
            assert!(said.ok, "{}", said.said);
            assert_eq!(said.said.matches(db).count(), 1, "{}", said.said);
            assert_eq!(said.said.matches(api).count(), 1, "{}", said.said);
        }
        until("the last one ran", || p.ran("zz"));
        assert!(!p.ran("db") && !p.ran("api"));
        assert!(p.is("db", "off"));
    }
    // One that is asked for by its name is no such thing.
    for name in ["db", "api"] {
        let ran = p.doze(&["up", name]);
        assert!(!ran.ok && ran.said.contains("db is off"), "{}", ran.said);
    }
    assert!(p.doze(&["on", "db"]).ok);
    let ran = p.doze(&["up"]);
    assert!(ran.ok && !ran.said.contains("is off"), "{}", ran.said);
    until("they ran", || p.ran("db") && p.ran("api"));
}
