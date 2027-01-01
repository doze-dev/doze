use super::*;

fn view(name: &str, needs: &[&str]) -> InstanceView {
    InstanceView {
        name: name.into(),
        needs: needs.iter().map(|n| (*n).to_owned()).collect(),
        ..InstanceView::default()
    }
}

const WHY: &str = "the first start of db was not finished: it ended by itself with exit code 3\nfix: `doze logs db` says why; after correcting that, `doze reset db` deletes what is there and begins again\nits volume shop-db-data may be only partly set up";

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
fn it_says_what_is_there_the_way_out_and_who_waits() {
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
    assert!(notes.contains("its volume shop-db-data"), "{notes}");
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

/// Whoever stops it has to know first; of one that sleeps, or was finished, nothing is said.
#[test]
fn stopping_a_first_start_that_is_under_way_is_said() {
    let dir = std::env::temp_dir().join(format!("dz-cut-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let block = |n: &str| {
        format!(
            "container {n:?} {{\n  image = \"postgres:18\"\n  port = 5432\n  volume \"data\" {{\n    path = \"/var/lib/postgresql\"\n  }}\n}}\n"
        )
    };
    // A job on a database's image, which sets nothing up: how it ended is said already.
    let job = block("job").replace("  port = 5432\n", "  command = [\"pg_dump\"]\n");
    let src = format!("stack = \"cut\"\n{}{}{job}", block("db"), block("old"));
    let mut cfg = crate::config::Loader::process(&dir)
        .parse_shape(&src, &dir.join("doze.hcl"))
        .unwrap();
    cfg.data_dir = dir.join("state").to_string_lossy().into_owned();
    for (name, settled) in [("db", false), ("old", true), ("job", false)] {
        let folder = std::path::PathBuf::from(cfg.cluster_dir(name));
        std::fs::create_dir_all(&folder).unwrap();
        let volume = format!("cut-{name}-data");
        let noted = serde_json::json!({volume: {
            "id": "v1", "settled": settled, "first": "begun", "keeps": "sets-up",
            "another": name == "job",
        }});
        std::fs::write(folder.join("first-start.json"), noted.to_string()).unwrap();
    }
    let runs = |state: &str| Snapshot {
        instances: ["db", "old", "job"]
            .map(|n| InstanceView {
                state: state.into(),
                ..view(n, &[])
            })
            .into(),
        ..Snapshot::default()
    };
    let cut = |snap: Option<&Snapshot>, names: &[&str]| {
        let names: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
        cut_by(Some(&cfg), snap, &names)
    };
    assert_eq!(cut(Some(&runs("starting")), &[]), ["db", "job"]);
    assert_eq!(cut(Some(&runs("awake")), &["old", "db"]), ["db"]);
    assert_eq!(
        cut(None, &[]),
        ["db", "job"],
        "a daemon that does not answer"
    );
    assert!(cut(Some(&runs("starting")), &["old"]).is_empty());
    for ended in ["reaped", "failed", "", "stopped"] {
        let snap = runs(ended);
        assert!(cut(Some(&snap), &[]).is_empty(), "{ended}");
        assert_eq!(cut_off(&cfg, &snap.instances), ["db"], "{ended}");
        // What still runs of it without a daemon is not cut yet.
        for left in [false, true] {
            let mut r = crate::cmd::status::Report::of(&snap, std::time::SystemTime::UNIX_EPOCH);
            r.views.clone_from(&snap.instances);
            if left {
                r.left.insert("db".into(), "left running (pid 9)".into());
            }
            r.first_starts(&cfg);
            assert_eq!(r.unfinished.contains_key("db"), !left, "{ended}");
        }
    }
    for runs_on in [
        "booting", "active", "idle", "crashing", "unknown", "running",
    ] {
        assert!(
            cut_off(&cfg, &runs(runs_on).instances).is_empty(),
            "{runs_on}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
