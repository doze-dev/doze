use super::*;

fn view(name: &str, needs: &[&str]) -> InstanceView {
    InstanceView {
        name: name.into(),
        needs: needs.iter().map(|n| (*n).to_owned()).collect(),
        ..InstanceView::default()
    }
}

const WHY: &str = "the first start of db was not finished: it ended by itself with exit code 3\nfix: after correcting that, `doze reset db` deletes what is there and begins again\nit said: ERROR: syntax error";

fn refused() -> Refused {
    let mut r = Refused::default();
    assert!(r.takes("db", &refusal(WHY)));
    r
}

#[test]
fn only_what_needs_it_waits_for_it_through_others_too() {
    let all = [
        view("db", &[]),
        view("api", &["db"]),
        view("web", &["api"]),
        view("cache", &[]),
        // Two that need each other end the look.
        view("a", &["b"]),
        view("b", &["a"]),
    ];
    let r = refused();
    for (name, waits) in [
        ("api", Some("db")),
        ("web", Some("db")),
        ("cache", None),
        ("a", None),
        ("not-there", None),
    ] {
        assert_eq!(r.needed_by(name, &all).as_deref(), waits, "{name}");
    }
}

#[test]
fn another_failure_is_not_taken_for_it() {
    let mut r = Refused::default();
    assert!(!r.takes("db", &refusal("db not ready: exited (1)")));
    assert!(r.is_empty() && r.said().is_none());
}

#[test]
fn it_says_the_programs_error_the_way_out_and_who_waits() {
    let mut r = refused();
    r.waits.push(("api".into(), "db".into()));
    let d = r.said().unwrap();
    assert!(
        d.fix
            .as_deref()
            .unwrap_or_default()
            .contains("doze reset db"),
        "{d:?}"
    );
    let notes = d.notes.join("\n");
    assert!(notes.contains("ERROR: syntax error"), "{notes}");
    assert!(
        notes.contains("api was not started: it needs db"),
        "{notes}"
    );
}

#[test]
fn another_failure_does_not_hide_it() {
    let d = Diagnostic::new(ids::DAEMON_REFUSED, "web: exited (1)");
    let d = refused().noted(d);
    assert_eq!(d.message, "web: exited (1)");
    let note = "db: the first start of db was not finished: it ended by itself with exit code 3";
    assert_eq!(d.notes, [note]);
}
