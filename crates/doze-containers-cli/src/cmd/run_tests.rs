#![allow(clippy::unwrap_used)]
use super::*;
use doze_containers_view::problem::codes;
use serde_json::json;

fn publishing(name: &str, phase: &str, host: u16) -> Container {
    serde_json::from_value::<doze_containers_client::control::ContainerView>(json!({
        "id": format!("{name:0<64}"), "name": name, "image": "postgres", "phase": phase,
        "image_digest": format!("sha256:{}", "ab".repeat(32)),
        "created_ms": 1, "sleep": {"rule": "default"},
        "request": {"ports": [{"host_port": {"Fixed": host}, "container_port": 5432, "protocol": "Tcp"}]},
    }))
    .unwrap()
    .into()
}

fn refused() -> Problem {
    Problem::new(
        codes::BUG,
        "Bind for 0.0.0.0:5432 failed: port is already allocated",
    )
}

#[test]
fn a_taken_port_names_who_has_it_and_a_port_nothing_publishes() {
    let made = publishing("new", "created", 5432);
    let others = [
        publishing("db", "asleep", 5432),
        publishing("spare", "exited", 5433),
        made.clone(),
    ];
    let p = said(refused(), &made, &others, false, &Invocation::DZC);
    assert_eq!(p.message, "0.0.0.0:5432 is taken already, by db");
    assert_eq!(
        p.fix.as_deref(),
        Some("dzc rm new   (then run it with -p 5434:5432)")
    );
}

#[test]
fn a_port_something_else_on_the_machine_has_is_said_without_a_holder() {
    let made = publishing("new", "created", 5432);
    let p = said(refused(), &made, &[], true, &Invocation::DZC);
    assert_eq!(p.message, "0.0.0.0:5432 is taken already");
    assert_eq!(p.fix.as_deref(), Some("run it again with -p 5433:5432"));
}

#[test]
fn a_taken_port_is_read_from_either_wording() {
    let engine = "failed to set up container networking: driver failed programming external connectivity \
                  on endpoint web (14ef): failed to bind host port 127.0.0.1:38092/tcp: address already in use";
    assert_eq!(taken_port(engine), Some("127.0.0.1:38092"));
    let other = "Bind for 0.0.0.0:80 failed: port is already allocated";
    assert_eq!(taken_port(other), Some("0.0.0.0:80"));
    assert_eq!(taken_port("no such image"), None);
}

use crate::cmd::scripted::{
    Scripted, always, container as scripted, ended, ended_after, known, refuses,
};

/// A run of `web`, whose record is gone once it was started, with these other lines.
fn attached(tag: &str, more: &[String]) -> (u8, String) {
    let web = scripted("web", "running", json!({}));
    let mut script = more.to_vec();
    for op in ["container.create", "container.start"] {
        script.push(always(op, json!({"container": web})));
    }
    script.push(always("container.attach", json!({"stream": "T1"})));
    let out =
        json!({"on": "stream", "when": {"stream": "T1"}, "repeat": true, "frames": [[1, "hi\n"]]});
    script.push(out.to_string());
    let (code, _, err) = Scripted::new(tag, &script).dzc(&["run", "--rm", "alpine", "x"]);
    (code, err)
}

#[test]
fn a_container_that_is_gone_as_it_ends_still_says_its_code() {
    assert_eq!(attached("rm-6", &[ended("web", 6)]), (6, String::new()));
    assert_eq!(attached("rm-0", &[ended("web", 0)]), (0, String::new()));
}

#[test]
fn a_code_that_was_not_heard_is_an_error_and_never_0() {
    let (code, err) = attached("rm-mute", &[]);
    assert_eq!(code, 126, "{err}");
    assert!(
        err.contains("the engine did not say how web ended") && err.contains("may have failed"),
        "{err}"
    );
    // The record of one that is kept says it too.
    let kept = scripted("web", "exited", json!({"exit_code": 3}));
    assert_eq!(attached("kept", &known(&kept)).0, 3);
}

/// `docker kill`: the program ends of a signal, and its code is that signal's, whatever the record says meanwhile.
#[test]
fn a_run_that_was_killed_ends_with_the_signals_code() {
    assert_eq!(attached("killed", &[ended("web", 137)]).0, 137);
    let stale = scripted("web", "running", json!({"exit_code": 0}));
    let lines = [vec![ended("web", 137)], known(&stale).to_vec()].concat();
    assert_eq!(attached("killed-stale", &lines).0, 137);
}

/// The machine's helper was killed: the engine hangs up, or goes on and knows no code, or has 255 for one it lost.
#[test]
fn a_run_whose_machine_was_killed_never_ends_with_0() {
    let record = |code: Value, phase| scripted("web", phase, json!({"exit_code": code}));
    for (tag, kept) in [
        ("vm-none", record(Value::Null, "exited")),
        ("vm-stale", record(json!(0), "running")),
    ] {
        let (code, err) = attached(tag, &known(&kept));
        assert_eq!(code, 126, "{tag}: {err}");
        assert!(err.contains("did not say how web ended"), "{tag}: {err}");
    }
    let lost = record(json!(255), "exited");
    assert_eq!(attached("vm-lost", &known(&lost)).0, 255);
}

/// Output that broke off, of a program that ended well.
#[test]
fn a_run_of_which_not_all_came_never_ends_with_0() {
    let half =
        json!({"on": "stream", "when": {"stream": "T1"}, "raw": "\u{1}\0\0\0\0\0\0\u{9}half"});
    let (code, err) = attached("half-0", &[half.to_string(), ended("web", 0)]);
    assert_eq!(code, 126, "{err}");
    assert!(err.contains("not all of web's output came"), "{err}");
    assert_eq!(
        attached("half-6", &[half.to_string(), ended("web", 6)]).0,
        6
    );
}

#[test]
fn a_name_that_is_taken_says_by_what_and_how_to_free_it() {
    for (phase, says, frees) in [
        ("running", "awake", "dzc rm -f web"),
        ("exited", "stopped", "dzc rm web"),
    ] {
        let mut script = known(&scripted("web", phase, json!({}))).to_vec();
        script.push(refuses(
            "container.create",
            "conflict",
            "Conflict. The name \"/web\" is in use",
        ));
        let s = Scripted::new(&format!("name-{phase}"), &script);
        let (code, _, err) = s.dzc(&["run", "-d", "--name", "web", "alpine"]);
        assert_eq!(code, 125, "nothing ran");
        let first = format!("there is a container named web already, {says}\n");
        assert!(err.contains(&first), "{err}");
        assert!(
            err.contains(&format!("remove it first: {frees}\n")),
            "{err}"
        );
        assert!(
            err.contains("files written in a container go with it"),
            "{err}"
        );
        assert!(
            err.contains("fix: run it again with another --name"),
            "{err}"
        );
    }
}

#[test]
fn a_folder_that_v_makes_is_said() {
    let web = scripted("web", "created", json!({}));
    let mut script = known(&web).to_vec();
    for op in ["container.create", "container.start"] {
        script.push(crate::cmd::scripted::always(op, json!({"container": web})));
    }
    let s = Scripted::new("typo", &script);
    let here = std::env::temp_dir().display().to_string();
    let here = here.trim_end_matches('/');
    let (there, typo) = (format!("{here}:/a"), format!("{here}/dz-no-such:/b"));
    let (code, _, err) = s.dzc(&[
        "run", "-d", "-v", &there, "-v", &typo, "-v", "data:/c", "alpine",
    ]);
    assert_eq!(code, 0, "{err}");
    let said = format!("{here}/dz-no-such was not there, so it was made, empty\n");
    assert!(
        err.contains(&said) && err.matches("was made").count() == 1,
        "{err}"
    );
}

/// A run of `web`, whose program writes to a file of its own (`exec >/log 2>&1`): its output is over at once, and it runs.
fn writes_elsewhere(tag: &str, more: &[String]) -> Scripted {
    let web = scripted("web", "running", json!({}));
    let mut script = [more, &known(&web)].concat();
    for op in ["container.create", "container.start"] {
        script.push(always(op, json!({"container": web})));
    }
    script.push(always("container.signal", json!({"done": {}})));
    script.push(always("container.attach", json!({"stream": "T1"})));
    let none = json!({"on": "stream", "when": {"stream": "T1"}, "repeat": true, "frames": []});
    script.push(none.to_string());
    Scripted::new(tag, &script)
}

/// Docker's events of a container of which nothing is heard.
fn no_end() -> String {
    json!({"on": "docker", "when": {"path": "/events"}, "repeat": true, "frames": []}).to_string()
}

fn at(ms: u64, signal: Signal) -> (Duration, Signal) {
    (Duration::from_millis(ms), signal)
}

fn passed_on(s: &Scripted) -> Vec<Value> {
    let all = s.asked("container.signal").into_iter();
    all.map(|mut r| r["signal"].take()).collect()
}

#[test]
fn a_program_that_writes_elsewhere_gets_each_signal_and_its_code_is_the_runs() {
    for signal in [Signal::Interrupt, Signal::Terminate] {
        let ends = [ended_after("container.signal", "web", 5)];
        let mut s = writes_elsewhere(&format!("else-{}", signal.number()), &ends);
        // Later than a wait for the engine would be said.
        s.told = vec![at(2600, signal)];
        let (code, _, err) = s.dzc(&["run", "--rm", "alpine", "x"]);
        assert_eq!((code, err.as_str()), (5, ""), "{signal:?}");
        assert_eq!(passed_on(&s), [signal.name()]);
    }
}

#[test]
fn a_program_that_writes_elsewhere_is_told_that_the_terminal_closed_and_the_run_ends() {
    let mut s = writes_elsewhere("else-hup", &[no_end()]);
    s.told = vec![at(300, Signal::HangUp)];
    let (code, _, err) = s.dzc(&["run", "--rm", "alpine", "x"]);
    assert_eq!(code, 129, "{err}");
    assert_eq!(err, "  web still runs. End it: dzc stop web\n");
    assert_eq!(passed_on(&s), ["SIGHUP"]);
}

#[test]
fn a_program_that_writes_elsewhere_and_ignores_the_signal_is_left_at_the_second() {
    let still = "  web still runs. End it: dzc stop web\n";
    let ignores =
        "  web was told to end (Ctrl-C) and has not yet. Press it again to leave it running\n";
    for (signal, said) in [
        (Signal::Interrupt, format!("{ignores}{still}")),
        (Signal::Terminate, still.to_owned()),
    ] {
        let tag = format!("else-twice-{}", signal.number());
        let mut s = writes_elsewhere(&tag, &[no_end()]);
        s.told = vec![at(300, signal), at(1800, signal)];
        let (code, _, err) = s.dzc(&["run", "alpine", "x"]);
        assert_eq!((code, err), (130, said));
        assert_eq!(passed_on(&s), [signal.name()]);
    }
}

/// The keys that leave a session, in data that is not typed: they mean nothing, and all of it arrives.
#[test]
fn input_that_is_no_terminal_leaves_nothing_whatever_is_in_it() {
    let web = scripted("web", "running", json!({}));
    // Its code comes late, and the record has it awake until then.
    let late = ended_after("container.inspect", "web", 5);
    let mut script = [vec![late], known(&web).to_vec()].concat();
    for op in ["container.create", "container.start"] {
        script.push(always(op, json!({"container": web})));
    }
    script.push(always("container.attach", json!({"stream": "T1"})));
    script.push(
        json!({"on": "stream", "when": {"stream": "T1"}, "repeat": true, "takes": true})
            .to_string(),
    );
    let mut s = Scripted::new("keys-in-data", &script);
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed.to_le_bytes()
    };
    let mut much: Vec<u8> = (0..1 << 17).flat_map(|_| random()).collect();
    much[8191..8193].copy_from_slice(&[0x10, 0x11]);
    for input in [b"a\x10\x11b\n".to_vec(), much] {
        s.input = input;
        let (code, _, err) = s.dzc(&["run", "--rm", "-i", "alpine", "x"]);
        assert_eq!((code, err.as_str()), (5, ""));
        assert!(s.engine.taken() == s.input, "all of it, as it was");
    }
}

/// With a terminal, output that is over is no sign that the session was left: only the keys for it are.
#[test]
fn a_session_is_left_by_its_keys_and_not_by_a_program_that_writes_elsewhere() {
    let ends = [ended_after("container.inspect", "web", 5)];
    let s = writes_elsewhere("else-tty", &ends);
    assert_eq!(s.dzc(&["run", "-t", "alpine", "x"]).0, 5);
    let by_keys = |tag: &str, end: String| {
        let mut script = known(&scripted("web", "running", json!({}))).to_vec();
        for op in ["container.create", "container.start"] {
            script.push(always(
                op,
                json!({"container": scripted("web", "running", json!({}))}),
            ));
        }
        script.push(always("container.attach", json!({"stream": "T9"})));
        script.push(end);
        let mut s = Scripted::new(tag, &script);
        s.term.stdin = true;
        s.typed = [16, 17]
            .map(|key| (Duration::from_millis(100), key))
            .to_vec();
        s.dzc(&["run", "-it", "alpine", "x"])
    };
    // A program that ended just then, or that read the keys itself: its code, though the record still has it awake.
    assert_eq!(by_keys("ends-by-keys", ended("web", 5)).0, 5);
    let (code, _, err) = by_keys("left-by-keys", no_end());
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("dzc logs -f web"), "{err}");
}

/// Its program has ended as far as the engine knows, and the engine is late to say with what.
#[test]
fn an_engine_that_is_late_to_say_the_code_is_what_is_waited_for() {
    let gone = refuses("container.inspect", "not_found", "No such container: web");
    let s = writes_elsewhere("late-code", &[no_end(), gone]);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(3000));
            s.engine.hang_up();
        });
        let (code, _, err) = s.dzc(&["run", "--rm", "alpine", "x"]);
        assert_eq!(code, 126, "{err}");
        assert!(err.contains("to say how web ended…"), "{err}");
    });
}
