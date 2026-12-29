//! The confirmations against the Go app's goldens (`internal/desk/view/testdata`, doze 23b73d6: `shop-db-sleep`,
//! `shop-db-restart`, `shop-db-reset`, `modules-events-produce`), field for field; and a stack action through a real
//! CLI subprocess (a stand-in `doze` script that answers with the CLI's envelope).
#![allow(clippy::disallowed_methods, reason = "a test draws for nobody")]
#![allow(clippy::unwrap_used, clippy::panic)]

#[path = "common/mod.rs"]
mod common;

use std::path::Path;
use std::sync::Arc;

use doze_desk::act::{self, Cli, StackAction};
use doze_desk::page::console::Action;
use doze_desk::{StackKey, StackView};
use serde_json::Value;

fn golden(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("testdata/go/view/{name}.json"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn shop() -> StackView {
    let s = common::script("shop");
    let mut st = StackView::new(StackKey::new("/x/projects/shop-1"));
    st.name = "shop".into();
    st.running = true;
    st.instances = Arc::new(s.status.instances);
    st
}

#[test]
fn the_dialogs_say_what_go_says() {
    let st = shop();
    for (verb, file) in [
        ("sleep", "shop-db-sleep"),
        ("restart", "shop-db-restart"),
        ("reset", "shop-db-reset"),
    ] {
        let d = act::dialog_of(&st, "db", verb, None);
        assert_eq!(serde_json::to_value(&d).unwrap(), golden(file), "{verb}");
    }
    assert!(
        !act::dialog_of(&st, "web", "sleep", None).needed,
        "nothing uses web; sleeping it never asks"
    );
    let stop = act::dialog_of(&st, "", "down", None);
    assert!(stop.needed && stop.stack);
    assert_eq!(stop.title, "Stop shop?");
    let remove = act::dialog_of(&st, "", "remove", None);
    assert_eq!((remove.needed, remove.default), (true, 1));
}

/// The restart question's buttons are told apart by their place, not by what they read: exactly one restarts and
/// exactly one cancels, and the one that cancels runs nothing.
#[test]
fn the_restart_question_has_one_button_that_restarts_and_one_that_cancels() {
    let d = act::dialog_of(&shop(), "db", "restart", None);
    let buttons = serde_json::to_value(&d.buttons).unwrap();
    let buttons = buttons.as_array().unwrap();
    assert_eq!(buttons.len(), 2);
    let (restart, cancel) = (&buttons[0], &buttons[1]);
    assert_eq!(restart["verb"], "restart");
    assert_eq!(restart["primary"], true);
    assert_ne!(restart["cancel"], true);
    assert_eq!(cancel["cancel"], true);
    assert!(cancel.get("verb").is_none_or(|v| v == ""), "{cancel}");
}

/// A database in its first start: what stops it asks, though nobody uses it, and says what that costs.
#[test]
fn what_cuts_a_first_start_asks_first() {
    let mut st = shop();
    let views = Arc::make_mut(&mut st.instances);
    views.retain(|v| v.name == "web");
    views[0].kind = "container".into();
    let quiet = st.clone();
    Arc::make_mut(&mut st.instances)[0]
        .checks
        .push(doze_control::CheckView {
            id: "first_start".into(),
            name: "nothing listens on its port 5432 yet".into(),
            ..Default::default()
        });
    for verb in ["sleep", "off", "restart"] {
        let d = act::dialog_of(&st, "web", verb, None);
        assert!(d.needed, "{verb}");
        assert_eq!(d.rows[0].k, "First start", "{verb}");
        assert!(d.buttons.iter().any(|b| b.verb == verb), "{verb}");
        assert!(d.buttons.iter().any(|b| b.cancel), "{verb}");
        let d = act::dialog_of(&quiet, "web", verb, None);
        assert!(!d.rows.iter().any(|r| r.k == "First start"), "{verb}");
    }
    for (d, verb) in [
        (act::stop_dialog(&st), "down"),
        (act::restart_stack_dialog(&st), "restart"),
    ] {
        assert!(d.needed && d.stack, "{verb}");
        assert_eq!(d.rows[0].k, "First start", "{verb}");
        assert_eq!(d.buttons[0].verb, verb);
    }
    assert!(!act::restart_stack_dialog(&quiet).needed);
}

#[test]
fn a_module_action_asks_for_its_input_as_go_does() {
    let produce = Action {
        id: "produce".into(),
        label: "Produce a message".into(),
        key: 'P',
        destructive: false,
        hint: "message value".into(),
        resource: "orders".into(),
        row: String::new(),
        fields: Vec::new(),
    };
    let d = act::action_dialog("events", &produce);
    assert_eq!(
        serde_json::to_value(&d).unwrap(),
        golden("modules-events-produce")
    );
    let keep = Action {
        hint: String::new(),
        ..produce
    };
    assert!(
        !act::action_dialog("events", &keep).needed,
        "it takes no input and deletes nothing: it just runs"
    );
}

/// A stand-in `doze` that fails `up` as the CLI does (its progress on stderr, one envelope on stdout) and does `down` and `lint`.
fn fake_doze(dir: &Path) -> std::path::PathBuf {
    let p = dir.join("doze");
    doze_os::fs::write_script(
        &p,
        "#!/bin/sh\necho \"$*\" >> \"$DOZE_HOME/calls\"\ncase \"$*\" in\n  *down*|*lint*) echo '{\"ok\":true}'; exit 0;;\nesac\necho 'starting db…' >&2\necho '{\"schema\":\"doze/v1\",\"ok\":false,\"error\":{\"code\":\"failed\",\"message\":\"port 5432 is taken\",\"exit\":1}}'\nexit 1\n",
    )
    .unwrap();
    p
}

#[test]
fn a_stack_action_runs_the_cli_in_the_folder_and_reads_its_failure() {
    if !Path::new("/bin/sh").exists() {
        return; // the stand-in is a shell script
    }
    let (bin, home, work) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let key = StackKey::for_config(home.path(), &work.path().join("doze.hcl"));
    let cli = Cli {
        program: fake_doze(bin.path()),
        home: home.path().to_path_buf(),
    };
    assert!(
        cli.stack(
            &StackAction::Down,
            ("shop", work.path(), &key),
            &mut Vec::new()
        )
        .is_ok()
    );
    let f = cli
        .stack(
            &StackAction::Restart,
            ("shop", work.path(), &key),
            &mut Vec::new(),
        )
        .unwrap_err();
    assert_eq!(f.what, "Couldn't restart shop");
    assert_eq!(f.problem, "port 5432 is taken");
    assert_eq!(f.lines, ["starting db…", "Error: port 5432 is taken"]);
    let calls = std::fs::read_to_string(home.path().join("calls")).unwrap();
    let down = format!(
        "--json -y down -c {}\n",
        work.path().join("doze.hcl").display()
    );
    assert_eq!(
        calls,
        format!("{down}--json -y lint --to-start\n{down}--json -y up --last\n"),
        "restart asks whether doze.hcl starts, then is down, then up as last time, in the doze home the app shows"
    );
}

/// A project of which the whole folder is read is stopped, asked and started as that, or a part of it would be left out.
#[test]
fn a_project_started_with_its_folder_is_always_named_so() {
    if !Path::new("/bin/sh").exists() {
        return; // the stand-in is a shell script
    }
    let (bin, home, work) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    std::fs::write(work.path().join("doze.hcl"), "").unwrap();
    let key = StackKey::for_config(home.path(), work.path());
    std::fs::create_dir_all(key.dir()).unwrap();
    doze_projects::update(key.dir(), |p| p.is_at(work.path())).unwrap();
    let cli = Cli {
        program: fake_doze(bin.path()),
        home: home.path().to_path_buf(),
    };
    for action in [StackAction::Down, StackAction::UpLast] {
        let _ = cli.stack(&action, ("shop", work.path(), &key), &mut Vec::new());
    }
    let _ = cli.still_runs((work.path(), &key), &doze_desk::act::Halt::default());
    let calls = std::fs::read_to_string(home.path().join("calls")).unwrap();
    let dir = work.path().display();
    assert_eq!(
        calls,
        format!("--json -y down -c {dir}\n--json -y up --last -c {dir}\n--json status -c {dir}\n")
    );
}

/// A container's reset names what the daemon says goes and stays; the name is typed and Cancel is the default, as for
/// any reset. The palette offers it for a container as for a module.
#[test]
fn a_containers_reset_names_its_volumes_and_what_is_left() {
    let item = |what: &str, name: &str, why: &str| doze_display::ResetItem {
        what: what.into(),
        name: name.into(),
        why: why.into(),
        ..doze_display::ResetItem::default()
    };
    let plan = doze_display::Reset {
        deletes: vec![
            item("container", "shop-db", ""),
            item("volume", "shop-db-data", ""),
        ],
        leaves: vec![item("folder", "/seed", "a folder of this machine")],
        again: vec!["migrate".into()],
        restart: vec!["api".into()],
        through: vec!["seed".into()],
        empty: true,
        refused: String::new(),
    };
    let d = act::reset_container_dialog("db", &plan, None);
    let rows: Vec<(String, String)> = d
        .facts
        .iter()
        .map(|f| {
            let text = f.spans.iter().map(|s| s.text.as_str()).collect();
            (f.k.clone(), text)
        })
        .collect();
    let row = |k: &str, v: &str| (k.to_owned(), v.to_owned());
    assert_eq!(
        rows,
        [
            row("deletes", "container shop-db, volume shop-db-data"),
            row("leaves", "folder /seed (a folder of this machine)"),
            row("stops", "db if it is awake"),
            row(
                "then",
                "the next wake starts it empty, and migrate runs again when it is next needed; api is awake already: `doze restart api` runs it now"
            ),
            row(
                "by hand",
                "seed reached its old data through an app, so it does not run again by itself: `doze task seed` runs it"
            ),
            row("way back", "none. There is no snapshot."),
        ]
    );
    assert!(d.needed && d.danger);
    assert_eq!((d.type_name.as_str(), d.default), ("db", 1));
    assert_eq!(d.buttons[0].verb, "reset");
}

/// A doze.hcl the new daemon would refuse: Restart stops at the question, and says the stack was left as it was.
#[test]
fn a_restart_of_a_stack_that_would_not_start_stops_nothing() {
    if !Path::new("/bin/sh").exists() {
        return; // the stand-in is a shell script
    }
    for (error, said) in [
        (
            r#"{"code":"config_invalid","message":"port conflict: app \"a\" and app \"b\" both use 7711","exit":5}"#,
            "Couldn't restart shop: port conflict: app \"a\" and app \"b\" both use 7711; nothing was stopped",
        ),
        (
            r#"{"code":"config_invalid","message":"Unsupported block type","exit":5,"span":{"file":"doze.hcl","line":3,"column":1}}"#,
            "Couldn't restart shop: doze.hcl line 3, Unsupported block type; nothing was stopped",
        ),
    ] {
        let (bin, home, work) = (
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
        );
        let program = bin.path().join("doze");
        let script = format!(
            "#!/bin/sh\necho \"$*\" >> \"$DOZE_HOME/calls\"\ncase \"$*\" in\n  *lint*) cat <<'E'\n{{\"ok\":false,\"error\":{error}}}\nE\n  exit 5;;\nesac\necho '{{\"ok\":true}}'\n"
        );
        doze_os::fs::write_script(&program, &script).unwrap();
        let cli = Cli {
            program,
            home: home.path().to_path_buf(),
        };
        let f = cli
            .stack(
                &StackAction::Restart,
                ("shop", work.path(), &StackKey::new("/x/projects/shop-1")),
                &mut Vec::new(),
            )
            .unwrap_err();
        assert_eq!(f.said(), said);
        let calls = std::fs::read_to_string(home.path().join("calls")).unwrap();
        assert_eq!(calls, "--json -y lint --to-start\n", "nothing was stopped");
    }
}

/// A green dot beside "may be lost" says the opposite: only a row that says what stays has it.
#[test]
fn a_question_marks_what_ends_and_what_is_kept() {
    use doze_desk::act::Mark;
    let marks = |inst: &str, verb: &str| -> Vec<(String, Mark)> {
        let d = act::dialog_of(&shop(), inst, verb, None);
        d.rows.iter().map(|r| (r.k.clone(), r.mark)).collect()
    };
    let is = |k: &str, m: Mark| (k.to_owned(), m);
    let now: Vec<_> = act::stop_now_dialog(&shop())
        .rows
        .iter()
        .map(|r| (r.k.clone(), r.mark))
        .collect();
    assert_eq!(
        marks("", "down"),
        [is("What happens", Mark::Ends), is("Data", Mark::Kept)]
    );
    assert_eq!(
        now,
        [is("What happens", Mark::Ends), is("Data", Mark::Ends)]
    );
    assert!(marks("db", "restart").iter().any(|(_, m)| *m == Mark::Ends));
}
