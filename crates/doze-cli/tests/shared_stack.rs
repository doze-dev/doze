//! `--shared`: the stack in `<doze home>/shared`, from any folder, exactly as `-c <doze home>/shared` names it; what is
//! said when there is no such stack yet; and the refusal of any other stack that calls itself `shared`.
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
use fixture::{FakeHost, Ran, Sandbox};
use std::path::PathBuf;

/// The shared stack's doze.hcl in the sandbox's home.
fn shared_config(sb: &Sandbox) -> PathBuf {
    sb.home().join("shared").join("doze.hcl")
}

/// The project here is `project` (an app called `mine`); the shared stack, when `hcl` is given, says that.
fn world(hcl: Option<&str>) -> (Sandbox, FakeHost) {
    let (sb, host, _) = setup::prepare(&[]);
    std::fs::write(
        sb.project().join("doze.hcl"),
        "app \"mine\" {\n  run = \"x\"\n}\n",
    )
    .unwrap();
    if let Some(hcl) = hcl {
        std::fs::create_dir_all(sb.home().join("shared")).unwrap();
        std::fs::write(shared_config(&sb), hcl).unwrap();
    }
    (sb, host)
}

const OURS: &str = "app \"ours\" {\n  run = \"x\"\n}\n";

fn doze(sb: &Sandbox, host: &FakeHost, args: &[&str]) -> Ran {
    fixture::run(sb, host, Terminals::default(), false, args)
}

/// Before the command's word or after it, `--shared` gives what `-c <doze home>/shared` gives, and it is the shared
/// stack's, not the project's here.
#[test]
fn it_is_the_folder_given_to_c() {
    let (sb, host) = world(Some(OURS));
    let dir = sb.home().join("shared").display().to_string();
    for words in [
        &["status"][..],
        &["lint"],
        &["logs", "ours"],
        &["why", "ours"],
        &["reset", "ours", "-y"],
        &["up", "--dry-run"],
        &["fmt", "--check"],
        &["modules"],
        &["add", "valkey"],
        // No stack of its own to speak of: as with `-c`, it is taken and changes nothing.
        &["version"],
        &["completion", "fish"],
    ] {
        let with = |flags: &[&str], after: bool| {
            let mut args = words.to_vec();
            let at = if after { args.len() } else { 0 };
            args.splice(at..at, flags.iter().copied());
            let r = doze(&sb, &host, &args);
            (r.code, r.stdout, r.stderr)
        };
        let c = with(&["-c", &dir], false);
        let same = |(code, out, err): (u8, String, String)| {
            // A refusal names the flag that was given.
            (code, out, err.replace("--shared names", "-c names"))
        };
        assert_eq!(same(with(&["--shared"], false)), c, "--shared {words:?}");
        assert_eq!(same(with(&["--shared"], true)), c, "{words:?} --shared");
    }
    let status = doze(&sb, &host, &["status", "--shared"]);
    assert!(status.stdout.contains("ours"), "{}", status.stdout);
    assert!(!status.stdout.contains("mine"), "{}", status.stdout);
}

/// The app opens at the shared stack's folder.
#[test]
fn the_app_opens_at_it() {
    let (sb, mut host, _) = setup::prepare(&["app".to_owned()]);
    host.env.insert("DISPLAY".into(), ":0".into());
    std::fs::create_dir_all(sb.home().join("shared")).unwrap();
    std::fs::write(shared_config(&sb), OURS).unwrap();
    let r = doze(&sb, &host, &["open", "--shared"]);
    assert_eq!(r.code, 0, "{}", r.stderr);
    let ran = host.spawned.borrow().last().cloned().unwrap_or_default();
    assert_eq!(
        ran.last().map(PathBuf::from),
        Some(sb.home().join("shared")),
        "{ran:?}"
    );
}

/// With no shared stack yet, a command that needs one says so and what makes it, and writes nothing.
#[test]
fn a_missing_shared_stack_is_said_with_what_makes_it() {
    let (sb, mut host) = world(None);
    host.env.insert("DISPLAY".into(), ":0".into());
    for words in [
        &["status"][..],
        &["up"],
        &["down"],
        &["logs", "db"],
        &["lint"],
        &["fmt"],
        &["add", "valkey"],
        &["init"],
        &["open"],
        &["modules"],
    ] {
        for folder in [false, true] {
            let _ = std::fs::remove_dir_all(sb.home().join("shared"));
            if folder {
                std::fs::create_dir_all(sb.home().join("shared")).unwrap();
            }
            let mut args = words.to_vec();
            args.push("--shared");
            let r = doze(&sb, &host, &args);
            let at = shared_config(&sb).display().to_string();
            assert_eq!(r.code, 6, "{args:?}: {}{}", r.stdout, r.stderr);
            assert!(
                r.stderr.ends_with(&format!(
                    "error[DZ0302]: this machine has no shared stack yet: there is no {at}\n  fix: write {at} by hand, \
                     then doze up --shared\n"
                )),
                "{args:?}: {}",
                r.stderr
            );
            assert_eq!(sb.home().join("shared").exists(), folder, "{args:?}");
        }
    }
}

/// The commands that go on without a project go on, and say which stack is not there.
#[test]
fn doctor_and_bug_go_on_without_it() {
    let (sb, host) = world(None);
    let doctor = doze(&sb, &host, &["doctor", "--look", "--shared"]);
    assert!(
        doctor
            .stdout
            .contains("this machine has no shared stack yet: checking the machine only"),
        "{}",
        doctor.stdout
    );
    let bug = doze(&sb, &host, &["bug", "--shared"]);
    assert_eq!(bug.code, 0, "{}", bug.stderr);
    let report = std::fs::read_dir(sb.home().join("reports"))
        .unwrap()
        .flatten()
        .find(|e| e.path().extension().is_some_and(|x| x == "md"))
        .expect("the report");
    let text = std::fs::read_to_string(report.path()).unwrap();
    assert!(
        text.contains("\nthis machine has no shared stack yet\n"),
        "{text}"
    );
}

/// `--shared` and `-c` are two answers to one question, on every command, whether or not they agree.
#[test]
fn it_does_not_go_with_c() {
    let (sb, host) = world(Some(OURS));
    let dir = sb.home().join("shared").display().to_string();
    for args in [
        &["--shared", "-c", "doze.hcl", "status"][..],
        &["status", "--shared", "--config", &dir],
        &["-c", "doze.hcl", "version", "--shared"],
        &["containers", "--shared", "-c", "doze.hcl"],
    ] {
        let r = doze(&sb, &host, args);
        assert_eq!(r.code, 2, "{args:?}: {}", r.stderr);
        assert_eq!(
            r.stderr, "error[DZ0104]: --shared and -c both say which stack\n  fix: use one\n",
            "{args:?}"
        );
    }
}

/// The names offered after `--shared` are the shared stack's.
#[test]
fn names_complete_from_the_shared_stack() {
    let (sb, mut host) = world(Some(OURS));
    host.env.insert("COMPLETE".into(), "fish".into());
    let ask = |words: &[&str]| {
        let mut args = vec!["--", "doze"];
        args.extend_from_slice(words);
        doze(&sb, &host, &args).stdout
    };
    for words in [&["--shared", "logs", ""][..], &["logs", "--shared", ""]] {
        let got = ask(words);
        assert!(got.contains("ours\tapp"), "{words:?}: {got}");
    }
    assert!(ask(&["status", "--sh"]).contains("--shared"));
    // Words after `--` are another command's.
    let got = ask(&["logs", "", "--", "--shared"]);
    assert!(!got.contains("ours"), "{got}");
}

/// The doze program that starts a daemon whose machine has the sandbox's doze home, whatever this process's environment
/// says (never ~/.doze): the shared stack is that home's.
fn daemon_exe(sb: &Sandbox) -> Option<PathBuf> {
    let path = sb.root.join("doze-daemon.sh");
    let script = format!(
        "#!/bin/sh\nDOZE_HOME='{}' exec '{}' \"$@\"\n",
        sb.home().display(),
        env!("CARGO_BIN_EXE_doze")
    );
    std::fs::write(&path, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    Some(path)
}

/// Stops the stack's daemon when a test ends early.
struct Reap(Option<u32>);

impl Drop for Reap {
    fn drop(&mut self) {
        if let Some(pid) = self.0.filter(|p| doze_os::process::alive(*p)) {
            let _ = doze_os::process::terminate(pid);
        }
    }
}

/// From a project's folder, `up --shared` starts the shared stack's own daemon and `down --shared` stops it.
#[test]
fn up_and_down_reach_the_shared_stacks_daemon() {
    if !std::path::Path::new("/bin/sh").exists() || !setup::sockets() {
        return; // the app's run line goes through `sh -c`
    }
    let (sb, mut host) = world(None);
    host.daemon_exe = daemon_exe(&sb);
    std::fs::create_dir_all(sb.home().join("shared")).unwrap();
    let hcl = "stack = \"shared\"\n\napp \"ours\" {\n  run = \"exec sleep 600\"\n}\n";
    std::fs::write(shared_config(&sb), hcl).unwrap();
    let key = doze_projects::StackKey::for_config(&sb.home(), &sb.home().join("shared"));
    let up = doze(&sb, &host, &["up", "--shared"]);
    let pid = doze_projects::daemon_pid(&key).map(|p| p.pid);
    let _reap = Reap(pid);
    assert_eq!(up.code, 0, "{}\n{}", up.stdout, up.stderr);
    assert!(up.stdout.contains("✓ ours awake"), "{}", up.stdout);
    let status = doze(&sb, &host, &["status", "--shared"]);
    assert!(status.stdout.contains("ours"), "{}", status.stdout);
    let here = doze(&sb, &host, &["status"]);
    assert!(
        here.stdout.contains("doze is not running"),
        "{}",
        here.stdout
    );
    let down = doze(&sb, &host, &["--json", "down", "--shared"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
    assert!(down.stdout.contains("\"stopped\": true"), "{}", down.stdout);
    assert!(pid.is_some_and(|p| !doze_os::process::alive(p)));
}

/// What the person sees of the daemon's refusal: its words, and no stack left running.
#[test]
fn up_of_another_stack_called_shared_says_why_not() {
    if !std::path::Path::new("/bin/sh").exists() || !setup::sockets() {
        return; // the app's run line goes through `sh -c`
    }
    let (sb, mut host) = world(None);
    host.daemon_exe = daemon_exe(&sb);
    let hcl = format!(
        "stack = \"shared\"\nhome = \"{}\"\n\ndefaults {{\n  names = false\n}}\n\napp \"web\" {{\n  run = \"exec sleep 600\"\n}}\n",
        sb.home().display()
    );
    std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
    let key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    let up = doze(&sb, &host, &["up"]);
    let _reap = Reap(doze_projects::daemon_pid(&key).map(|p| p.pid));
    assert_ne!(up.code, 0, "{}", up.stdout);
    let words = up.stderr.split_whitespace().collect::<Vec<_>>().join(" ");
    let said = format!(
        "a stack cannot be called \"shared\": that is the stack whose containers every project can use ({}). Set \
         another stack = \"…\" in this project's doze.hcl",
        sb.home().join("shared").display()
    );
    assert!(words.contains(&said), "{}", up.stderr);
    assert!(!key.socket().exists());
}

/// A project's `use`, with no daemon up: it is listed as the shared container it is, and lint says when this machine
/// has no such container.
#[test]
fn a_projects_use_is_listed_and_checked() {
    let (sb, host) = world(Some("container \"valkey\" {\n  image = \"valkey\"\n}\n"));
    std::fs::write(
        sb.project().join("doze.hcl"),
        "use \"db\" {\n  container = \"postgres\"\n}\nuse \"valkey\" {}\n",
    )
    .unwrap();
    let status = doze(&sb, &host, &["status"]);
    assert_eq!(status.code, 0, "{}", status.stderr);
    for word in ["Shared containers", "shared postgres", "shared valkey"] {
        assert!(status.stdout.contains(word), "{word}: {}", status.stdout);
    }
    let lint = doze(&sb, &host, &["lint"]);
    assert_eq!(lint.code, 0, "{}{}", lint.stdout, lint.stderr);
    let warned = format!(
        "use \"db\": there is no shared container \"postgres\". Add it to {}, or name one of: valkey",
        shared_config(&sb).display()
    );
    assert!(lint.stdout.contains("2 uses"), "{}", lint.stdout);
    assert!(lint.stdout.contains(&warned), "{}", lint.stdout);
    assert!(
        !lint.stdout.contains("container \"valkey\""),
        "{}",
        lint.stdout
    );
}
