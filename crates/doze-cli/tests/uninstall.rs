//! `doze uninstall` in a sandbox: what is found times what is asked, run twice, stopped after every step, with no terminal,
//! and with a step that fails. The files are the sandbox's; root's script runs for real by `/bin/sh` as this user with
//! every path of the machine's moved under the sandbox and the machine's own programs (`launchctl`, `systemctl`,
//! `security`) replaced by nothing. As root for real it runs in a throwaway Linux container (tests/uninstall_as_root.rs).
#![cfg(any(target_os = "macos", target_os = "linux"))] // WHY: the engine, the link and the sh script
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/uninstall_world.rs"]
mod world;

use doze_cli::Terminals;
use doze_cli::ctx::Refused;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::Path;
use world::fixture::Ran;
use world::{MAC, NONE, PARTS, Part, TERMINAL, World, link, on_the_sandbox, write};

/// Root's script ran, and did nothing.
fn failed() -> Refused {
    Refused::Failed("the script exited with exit status: 1".into())
}

/// How it is asked.
struct Ask {
    args: &'static [&'static str],
    term: Terminals,
    types: &'static [&'static str],
    /// Whether doze goes, whether the data goes, and the exit code.
    goes: bool,
    data: bool,
    code: u8,
}

const fn ask(
    args: &'static [&'static str],
    term: Terminals,
    types: &'static [&'static str],
    (goes, data, code): (bool, bool, u8),
) -> Ask {
    Ask {
        args,
        term,
        types,
        goes,
        data,
        code,
    }
}

const ASKS: [Ask; 13] = [
    ask(
        &["uninstall", "--dry-run"],
        TERMINAL,
        &[],
        (false, false, 0),
    ),
    ask(
        &["uninstall", "--dry-run", "--delete-data"],
        NONE,
        &[],
        (false, false, 0),
    ),
    ask(&["uninstall"], NONE, &[], (false, false, 9)),
    ask(
        &["uninstall", "--delete-data"],
        NONE,
        &[],
        (false, false, 9),
    ),
    ask(
        &["--json", "uninstall"],
        TERMINAL,
        &["y"],
        (false, false, 9),
    ),
    ask(&["--yes", "uninstall"], NONE, &[], (true, false, 0)),
    ask(
        &["--yes", "uninstall"],
        TERMINAL,
        &["delete"],
        (true, false, 0),
    ),
    ask(
        &["--yes", "uninstall", "--delete-data"],
        NONE,
        &[],
        (true, true, 0),
    ),
    ask(&["uninstall"], TERMINAL, &["n"], (false, false, 0)),
    ask(&["uninstall"], TERMINAL, &["y", ""], (true, false, 0)),
    ask(&["uninstall"], TERMINAL, &["y", "delete"], (true, true, 0)),
    ask(
        &["uninstall", "--delete-data"],
        TERMINAL,
        &["y", "delete"],
        (true, true, 0),
    ),
    ask(
        &["uninstall", "--delete-data"],
        TERMINAL,
        &["y", "yes"],
        (false, false, 0),
    ),
];

/// Everything, and each part alone, against every way of asking: what was asked to go is gone, everything else stands, at
/// most one password was asked for, and a second run finds nothing.
#[test]
fn what_is_found_times_what_is_asked() {
    let mut machines: Vec<Vec<Part>> = PARTS.iter().map(|p| vec![*p, Part::Data]).collect();
    machines.push(PARTS.to_vec());
    for parts in &machines {
        for (i, a) in ASKS.iter().enumerate() {
            let w = World::new("un", parts);
            let before = w.left();
            w.types(a.types);
            let ran = w.doze(a.term, a.args);
            let what = format!(
                "{parts:?} {:?} {:?} (row {i})\n{}{}",
                a.args, a.types, ran.stdout, ran.stderr
            );
            // Only data, not asked for: there is nothing to do, so nothing is asked and nothing fails.
            let only_data = before == [Part::Data] && !a.args.contains(&"--delete-data");
            let code = if only_data { 0 } else { a.code };
            assert_eq!(ran.code, code, "{what}");
            let mut stands = before.clone();
            if a.goes {
                stands.retain(|p| *p == Part::Data && (!a.data || only_data));
            }
            assert_eq!(w.left(), stands, "{what}");
            assert!(w.prompts() <= 1, "{what}");
            if !a.goes {
                assert_eq!(w.prompts(), 0, "{what}");
                continue;
            }
            assert_eq!(w.sb.home().exists(), !stands.is_empty(), "{what}");
            let prompts = w.prompts();
            let again = w.doze(
                NONE,
                a.args
                    .iter()
                    .copied()
                    .chain(["--yes"])
                    .collect::<Vec<_>>()
                    .as_slice(),
            );
            assert_eq!(again.code, 0, "{what}\nagain: {}", again.stderr);
            assert!(
                again.stdout.contains("nothing of doze here"),
                "{what}\nagain: {}",
                again.stdout
            );
            assert_eq!(
                w.prompts(),
                prompts,
                "a second run asks for no password: {what}"
            );
        }
    }
}

/// Ctrl-C after each step in turn: the run says it was stopped, and the next one finishes with nothing left behind.
#[test]
fn a_run_stopped_after_any_step_is_finished_by_the_next() {
    for args in [
        &["--yes", "uninstall"][..],
        &["--yes", "uninstall", "--delete-data"],
    ] {
        for steps in 0.. {
            assert!(steps < 30, "it ends");
            let w = World::new("stop", &PARTS);
            w.host.stop_after.set(Some(steps));
            let ran = w.doze(NONE, args);
            let done = ran.code == 0;
            assert!(done || ran.code == 130, "{steps}: {}", ran.stderr);
            if !done {
                assert!(
                    w.has(Part::Program),
                    "{steps}: the program is there to finish it"
                );
                says_what_is_gone(&w, &ran.stderr);
            }
            w.host.stop_after.set(None);
            let ran = w.doze(NONE, args);
            assert_eq!(ran.code, 0, "{steps}: {}", ran.stderr);
            let data = args.len() == 2;
            assert_eq!(w.left().contains(&Part::Data), data, "{steps}");
            assert_eq!(w.left().len(), usize::from(data), "{steps}: {:?}", w.left());
            if done {
                // On Linux the engine is a part of root's script, not a step of its own.
                let least = if MAC { 7 } else { 6 };
                assert!(steps >= least, "every step was stopped before: {steps}");
                break;
            }
        }
    }
}

/// A run that was stopped says of each part whether it went, as the computer is now.
fn says_what_is_gone(w: &World, stderr: &str) {
    let said = stderr
        .split("done before that: ")
        .nth(1)
        .unwrap_or_default();
    let said = said.lines().next().unwrap_or_default();
    for (part, words) in [
        (Part::Socket, "Docker's place is given back"),
        (Part::Engine, "the container engine is gone"),
        (Part::Names, "the .doze names are off this computer"),
        (Part::Link, "the link on your PATH is gone"),
        (Part::Context, "the Docker context is gone"),
        (Part::Login, "doze no longer starts at login"),
        (Part::Files, "doze's own files are gone"),
        (Part::Data, "the data in doze's folder is deleted"),
        (Part::App, "the Doze app is gone"),
    ] {
        assert_eq!(said.contains(words), !w.has(part), "{part:?}: {stderr}");
    }
    let nothing = w.left() == PARTS;
    assert_eq!(stderr.contains("nothing was changed"), nothing, "{stderr}");
}

#[test]
fn a_closed_password_prompt_is_a_no_and_takes_nothing() {
    let mut w = World::new("closed", &PARTS);
    w.host.refuse = Some(Refused::Cancelled);
    w.host.root = None;
    let ran = w.doze(NONE, &["--yes", "uninstall"]);
    assert_eq!(ran.code, 1, "{}", ran.stderr);
    assert!(
        ran.stderr
            .contains("the administrator prompt was cancelled"),
        "{}",
        ran.stderr
    );
    says_what_is_gone(&w, &ran.stderr);
    assert_eq!(w.left(), PARTS);
}

/// sudo refuses: three wrong passwords, Ctrl-D, or somebody who may not use it. It exits 1, as a script may that failed halfway,
/// and it is a no all the same: nothing is deleted, by this or by any other command that needs root, and the next run
/// does all of it.
#[test]
fn a_sudo_that_refuses_is_a_no_and_takes_nothing() {
    if doze_os::privilege::is_privileged().unwrap() {
        return; // root asks no sudo, and would run the script on this machine
    }
    for refuses in [true, false] {
        for args in [
            &["--yes", "uninstall", "--delete-data"][..],
            &["--yes", "uninstall"],
            &["dns-setup", "--uninstall"],
        ] {
            let mut w = World::new("sudo", &PARTS);
            // One that is not there says no either.
            let sudo = w.at("bin/sudo");
            if refuses {
                write(
                    &sudo,
                    "#!/bin/sh\necho 'sudo: 3 incorrect password attempts' >&2\nexit 1\n",
                );
                let mode = std::fs::Permissions::from_mode(0o755);
                std::fs::set_permissions(&sudo, mode).unwrap();
            }
            let root = w.host.root.replace(Box::new(move |plan| {
                doze_cli::ctx::root_part(plan, false, &sudo)
            }));
            let before = files_of(&w.sb.home());
            let ran = w.doze(NONE, args);
            assert_eq!(ran.code, 10, "{args:?}: {}", ran.stderr);
            assert_eq!(w.left(), PARTS, "{args:?}: {}", ran.stderr);
            assert_eq!(files_of(&w.sb.home()), before, "{args:?}");
            for said in [
                "nothing was done as an administrator",
                "nothing more was changed",
            ] {
                assert!(ran.stderr.contains(said), "{args:?}: {}", ran.stderr);
            }
            w.host.root = root;
            let ran = w.doze(NONE, args);
            assert_eq!(ran.code, 0, "{args:?}: {}", ran.stderr);
        }
    }
}

/// Every file under `dir`.
fn files_of(dir: &Path) -> Vec<std::path::PathBuf> {
    let (mut all, mut dirs) = (Vec::new(), vec![dir.to_path_buf()]);
    while let Some(dir) = dirs.pop() {
        for at in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
            match at.is_dir() && !at.is_symlink() {
                true => dirs.push(at),
                false => all.push(at),
            }
        }
    }
    // The locks of this very run.
    all.retain(|at| !at.parent().unwrap().ends_with("locks"));
    all.sort();
    all
}

/// Root's script fails: what the person owns goes, each thing that needs root is said with its command, and what
/// a second run needs is kept. Then it can, and the second run finishes.
#[test]
fn a_step_that_fails_does_not_stop_the_others_and_is_said() {
    let mut w = World::new("fail", &PARTS);
    let root = w.host.root.replace(Box::new(|_| Err(failed())));
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 10, "{}", ran.stderr);
    for said in [
        "still here, and doze with it",
        "doze containers default --undo",
        "doze dns-setup --uninstall",
        "run doze uninstall --delete-data again",
    ] {
        assert!(ran.stderr.contains(said), "{said}: {}", ran.stderr);
    }
    let left = w.left();
    for stays in [
        Part::Socket,
        Part::Names,
        Part::Link,
        Part::App,
        Part::Program,
    ] {
        assert!(left.contains(&stays), "{stays:?}: {left:?}");
    }
    for goes in [Part::Context, Part::Login, Part::Files, Part::Data] {
        assert!(!left.contains(&goes), "{goes:?}: {left:?}");
    }
    let record = w.sb.home().join("containers/default-socket.json");
    assert!(record.is_file(), "what gives Docker's place back is kept");
    w.host.root = root;
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(w.left(), []);
    let was = std::fs::read_link(w.at("system/var/run/docker.sock")).unwrap();
    assert_eq!(was, Path::new("/other/docker.sock"));
}

/// One part of root's script fails: the others of it are done all the same, and the link stays for the next run.
#[test]
fn one_part_of_roots_script_that_fails_leaves_the_others_done() {
    let w = World::new("part", &PARTS);
    // Something took Docker's socket between the look and the script.
    let socket = w.at("system/var/run/docker.sock");
    let root = w.sb.root.clone();
    let mut w = w;
    w.host.root = Some(Box::new(move |plan| {
        std::fs::remove_file(&socket).unwrap();
        symlink("/another/engine.sock", &socket).unwrap();
        on_the_sandbox(&root, plan)
    }));
    let ran = w.doze(NONE, &["--yes", "uninstall"]);
    // The socket is no longer doze's, so there is nothing of it left to give back; the names went.
    assert!(
        !w.has(Part::Names) && !w.has(Part::Socket),
        "{}",
        ran.stderr
    );
    let to = std::fs::read_link(w.at("system/var/run/docker.sock")).unwrap();
    assert_eq!(to, Path::new("/another/engine.sock"));
    assert!(w.has(Part::Link), "{}", ran.stderr);
    assert_eq!(ran.code, 10, "{}", ran.stderr);
    let ran = w.doze(NONE, &["--yes", "uninstall"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(w.left(), [Part::Data]);
}

/// Lines in a shell's start-up file that run doze are named; a comment is none.
#[test]
fn shell_lines_that_run_doze_are_named() {
    let w = World::new("shell", &[Part::Files]);
    write(&w.at("me/.zshrc"), "source <(doze completion zsh)\n");
    write(&w.at("me/.bashrc"), "# doze completion bash\n");
    let ran = w.doze(NONE, &["uninstall", "--dry-run"]);
    assert!(ran.stdout.contains("~/.zshrc"), "{}", ran.stdout);
    assert!(!ran.stdout.contains(".bashrc"), "{}", ran.stdout);
}

#[test]
fn the_json_says_the_same() {
    let w = World::new("json", &PARTS);
    let read = |ran: &Ran| -> serde_json::Value { serde_json::from_str(&ran.stdout).unwrap() };
    let v = read(&w.doze(NONE, &["--json", "uninstall", "--dry-run"]));
    assert_eq!(v["data"]["did"], "dry_run");
    assert_eq!(v["data"]["goes"].as_array().unwrap().len(), 10, "{v}");
    assert!(
        v["data"]["root_script"]
            .as_str()
            .unwrap()
            .contains("readlink")
    );
    let v = read(&w.doze(NONE, &["--json", "--yes", "uninstall"]));
    assert_eq!(v["data"]["did"], "done", "{v}");
    assert_eq!(v["data"]["stays"][0]["data"], true);
    let v = read(&w.doze(NONE, &["--json", "uninstall"]));
    assert_eq!(v["data"]["did"], "nothing");
}

/// `doze dns-setup --uninstall` takes the link it made, and no other.
#[test]
fn dns_setup_uninstall_takes_its_own_link() {
    for ours in [true, false] {
        let w = World::new("dns", &[Part::Names, Part::Link]);
        if !ours {
            let at = w.at("system/usr/local/bin/doze");
            std::fs::remove_file(&at).unwrap();
            write(&w.at("another/doze"), "");
            link(&at, &w.at("another/doze"));
        }
        let ran = w.doze(NONE, &["dns-setup", "--uninstall"]);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        assert_eq!((w.has(Part::Names), w.has(Part::Link)), (false, !ours));
        assert_eq!(w.prompts(), 1);
    }
}

/// The whole of it as a person reads it, in a terminal: the list, the two questions, each step, and the end.
#[test]
fn as_a_person_reads_it() {
    let mut w = World::new("read", &PARTS);
    write(&w.at("system/opt/homebrew/bin/doze"), "");
    w.host.env.insert("NO_COLOR".into(), "1".into());
    w.types(&["y", ""]);
    let ran = w.doze(TERMINAL, &["uninstall"]);
    println!("{}\n--- stdout\n{}", ran.stderr, ran.stdout);
    let mut rest = ran.stderr.as_str();
    for said in [
        "This goes\n",
        "  the link on your PATH ",
        "  the doze program ",
        "\nThis stays\n  your projects' data ",
        "\nYours to do\n  brew uninstall doze ",
        "\nTake doze off this computer? [y/N] ",
        "\nYour data stays:\n",
        "\nType delete to delete it too, or press Enter to keep it: ",
        "✓ Docker's place is given back\n",
        "✓ the .doze names are off this computer\n",
        "✓ doze's own files are gone\n",
        "✓ the doze program is gone\n",
    ] {
        let at = rest
            .find(said)
            .unwrap_or_else(|| panic!("{said:?} is not in:\n{rest}"));
        rest = &rest[at + said.len()..];
    }
    let end = ran.stdout;
    assert!(
        end.starts_with("\nDoze is off this computer.\n\nStill here\n"),
        "{end}"
    );
    assert!(
        end.contains("doze.hcl and .doze/ in your projects' folders stay"),
        "{end}"
    );
}

/// The harness itself: a run whose home, or whose person's home, is that of the person who runs the tests never starts.
#[test]
fn no_test_runs_in_the_persons_own_home() {
    let own = doze_names::known_homes::person_home().unwrap();
    let person = own.parent().unwrap().to_path_buf();
    for (name, at) in [("HOME", &person), ("DOZE_HOME", &own)] {
        let mut w = World::new("real", &[]);
        w.host.env.insert(name.into(), at.display().to_string());
        let run = std::panic::AssertUnwindSafe(|| w.doze(NONE, &["--version"]));
        assert!(std::panic::catch_unwind(run).is_err(), "{name}");
    }
    let mut w = World::new("real", &[]);
    w.host.daemon_exe = Some(world::fixture::program::BUILT.into());
    write(&w.sb.project().join("doze.hcl"), "stack = \"shop\"\n");
    let run = std::panic::AssertUnwindSafe(|| w.doze(NONE, &["--version"]));
    assert!(
        std::panic::catch_unwind(run).is_err(),
        "a daemon in no home"
    );
}

/// Nobody is asked with `--yes`, so what goes is listed before it does. A program that reads the document gets that alone.
#[test]
fn a_yes_on_the_command_line_is_told_what_goes_first() {
    for (args, lists) in [
        (&["--yes", "uninstall", "--delete-data"][..], true),
        (&["--yes", "uninstall"], true),
        (&["--yes", "--json", "uninstall", "--delete-data"], false),
        (&["--yes", "--quiet", "uninstall", "--delete-data"], false),
    ] {
        let w = World::new("told", &[Part::Files, Part::Data]);
        // What it said by the time the first thing goes.
        w.host.stop_after.set(Some(1));
        let ran = w.doze(NONE, args);
        assert!(w.has(Part::Data), "{args:?}: {}", ran.stderr);
        let has = |said: &str| ran.stderr.contains(said);
        assert_eq!(
            has("This goes") && has("modules"),
            lists,
            "{args:?}: {}",
            ran.stderr
        );
        let data = lists && args.contains(&"--delete-data");
        let goes = ran.stderr.split("This stays").next().unwrap();
        assert_eq!(
            goes.contains("your projects' data"),
            data,
            "{args:?}: {}",
            ran.stderr
        );
        if args.contains(&"--json") {
            serde_json::from_str::<serde_json::Value>(&ran.stdout).unwrap();
        }
        w.host.stop_after.set(None);
    }
}
