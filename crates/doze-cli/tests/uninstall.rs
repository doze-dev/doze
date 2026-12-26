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

#[path = "support/fixture.rs"]
mod fixture;

use doze_cli::Terminals;
use doze_cli::ctx::Refused;
use doze_names::setup::{Paths, Plan};
use fixture::{FakeHost, Ran, Sandbox};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

const TERMINAL: Terminals = Terminals {
    stdin: true,
    stdout: true,
    stderr: true,
};
const MAC: bool = cfg!(target_os = "macos");

/// One thing doze leaves on a computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Socket,
    Engine,
    Names,
    Link,
    Context,
    Login,
    Files,
    Data,
    App,
    Program,
}

const PARTS: [Part; 10] = [
    Part::Socket,
    Part::Engine,
    Part::Names,
    Part::Link,
    Part::Context,
    Part::Login,
    Part::Files,
    Part::Data,
    Part::App,
    Part::Program,
];

struct World {
    sb: Sandbox,
    host: FakeHost,
}

fn write(at: &Path, text: &str) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, text).unwrap();
}

fn link(at: &Path, to: &Path) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    symlink(to, at).unwrap();
}

fn is_there(at: &Path) -> bool {
    std::fs::symlink_metadata(at).is_ok()
}

/// `script` as root would run it, on the sandbox at `root`.
fn on_the_sandbox(root: &Path, plan: &Plan) -> Result<(), Refused> {
    let system = root.join("system").display().to_string();
    let mut script = String::new();
    for name in [
        "launchctl",
        "systemctl",
        "killall",
        "dscacheutil",
        "security",
        "sysctl",
        "ip",
        "groupdel",
        "update-ca-certificates",
        "update-ca-trust",
    ] {
        script.push_str(&format!("{} () {{ :; }}\n", name.replace('-', "_")));
    }
    script.push_str(&format!("aptget () {{ rm -f '{system}/package'; }}\n"));
    let body = plan
        .script
        .replace("/usr/sbin/scutil", "cat >/dev/null")
        .replace("apt-get", "aptget")
        .replace("update-ca-certificates", "update_ca_certificates")
        .replace("update-ca-trust", "update_ca_trust")
        .replace("'/var/run/doze-", &format!("'{system}/var/run/doze-"))
        .replace("'/var/log/doze-", &format!("'{system}/var/log/doze-"))
        .replace(
            "/usr/local/share/ca-",
            &format!("{system}/usr/local/share/ca-"),
        )
        .replace("/etc/pki/", &format!("{system}/etc/pki/"));
    // A path that is the sandbox's already was given its prefix twice.
    script.push_str(&body.replace(&format!("{system}{system}"), &system));
    let out = Command::new("/bin/sh")
        .args(["-c", &script])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    if out.status.success() {
        Ok(())
    } else {
        Err(Refused::Failed(said))
    }
}

impl World {
    /// A computer with `parts` of doze on it, and nothing else of it.
    fn new(tag: &str, parts: &[Part]) -> World {
        let sb = Sandbox::new(tag);
        let root = sb.root.clone();
        std::fs::remove_dir_all(sb.home()).unwrap();
        let mut host = FakeHost {
            system: Some(root.join("system")),
            person_home: Some(sb.home()),
            exe: Some(root.join("elsewhere/doze")),
            apps: vec![root.join("Applications")],
            ..FakeHost::default()
        };
        write(&root.join("elsewhere/doze"), "");
        write(&root.join("system/etc/hosts"), "127.0.0.1 localhost\n");
        for (k, v) in [
            ("HOME", "me"),
            ("TMPDIR", "tmp"),
            ("DOZE_CONTAINERS_RUN", "run"),
        ] {
            std::fs::create_dir_all(root.join(v)).unwrap();
            host.env
                .insert(k.into(), root.join(v).display().to_string());
        }
        let system = root.join("system");
        host.programs = Some(Box::new(move |program, args| {
            let first = args.first().map(String::as_str);
            match (program, first) {
                ("id", _) => Some((0, "501\n".into())),
                ("launchctl", _) => Some((113, String::new())),
                ("dpkg-query", Some("-W")) if system.join("package").is_file() => {
                    Some((0, "0.1.11".into()))
                }
                _ => None,
            }
        }));
        let at = root.clone();
        host.root = Some(Box::new(move |plan| on_the_sandbox(&at, plan)));
        let mut w = World { sb, host };
        // Before the link, which leads to it.
        let first = parts.iter().filter(|p| **p == Part::Program);
        for p in first.chain(parts.iter().filter(|p| **p != Part::Program)) {
            w.put(*p);
        }
        w
    }

    fn at(&self, path: &str) -> PathBuf {
        self.sb.root.join(path)
    }

    fn put(&mut self, p: Part) {
        let home = self.sb.home();
        let paths = Paths::under(&self.at("system"));
        match p {
            Part::Socket => {
                let ours = self.at("run/docker.sock");
                let socket = self.at("system/var/run/docker.sock");
                link(&socket, &ours);
                let record = serde_json::json!({"socket": socket, "was": "/other/docker.sock", "ours": ours});
                write(
                    &home.join("containers/default-socket.json"),
                    &record.to_string(),
                );
            }
            Part::Engine if MAC => {
                write(
                    &home.join("containers/engine/0.1.11-abc/doze-containerd"),
                    "",
                );
            }
            Part::Engine => write(&self.at("system/package"), ""),
            Part::Names if MAC => {
                write(
                    &paths.launchd_job,
                    &format!("<string>{}</string>", home.join("names.json").display()),
                );
                write(&paths.helper, "");
                write(&home.join("names.json"), "{}");
            }
            Part::Names => {
                write(&paths.netd_unit, "");
                write(&paths.sysctl, "");
                write(&home.join("names.json"), "{}");
            }
            Part::Link => link(&paths.path_link, self.host.exe.as_ref().unwrap()),
            Part::Context => {
                let host = format!("unix://{}", self.at("run/docker.sock").display());
                let ran = self.doze(Terminals::default(), &["containers", "context"]);
                assert_eq!(ran.code, 0, "{}{} ({host})", ran.stdout, ran.stderr);
            }
            Part::Login => {
                let at = doze_os::autostart::path_in(&self.at("me"), None).unwrap();
                write(&at, "");
            }
            Part::Files => write(&home.join("modules/kafka/doze-kafka"), "x"),
            Part::Data => write(&home.join("projects/shop-1/clusters/db/base"), "precious"),
            Part::App => write(
                &self.at("Applications/Doze.app/Contents/MacOS/doze-app"),
                "",
            ),
            Part::Program => {
                let at = self.at("me/.local/bin/doze");
                write(&at, "");
                self.host.exe = Some(at);
            }
        }
    }

    /// Whether `p` is still on the computer.
    fn has(&self, p: Part) -> bool {
        let home = self.sb.home();
        let paths = Paths::under(&self.at("system"));
        match p {
            Part::Socket => std::fs::read_link(self.at("system/var/run/docker.sock"))
                .is_ok_and(|to| to.starts_with(&self.sb.root)),
            Part::Engine if MAC => is_there(&home.join("containers/engine/0.1.11-abc")),
            Part::Engine => is_there(&self.at("system/package")),
            Part::Names => is_there(&paths.launchd_job) || is_there(&paths.netd_unit),
            Part::Link => is_there(&paths.path_link),
            Part::Context => std::fs::read_dir(self.at("me/.docker/contexts/meta"))
                .is_ok_and(|mut d| d.next().is_some()),
            Part::Login => is_there(&doze_os::autostart::path_in(&self.at("me"), None).unwrap()),
            Part::Files => is_there(&home.join("modules")),
            Part::Data => is_there(&home.join("projects/shop-1/clusters/db/base")),
            Part::App => is_there(&self.at("Applications/Doze.app")),
            Part::Program => is_there(&self.at("me/.local/bin/doze")),
        }
    }

    fn left(&self) -> Vec<Part> {
        PARTS.into_iter().filter(|p| self.has(*p)).collect()
    }

    fn doze(&self, term: Terminals, args: &[&str]) -> Ran {
        fixture::run(&self.sb, &self.host, term, false, args)
    }

    fn types(&self, lines: &[&str]) {
        let mut all = self.host.answers.borrow_mut();
        all.extend(lines.iter().map(|l| (*l).to_owned()));
    }

    fn prompts(&self) -> usize {
        self.host.privileged.borrow().len()
    }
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

const NONE: Terminals = Terminals {
    stdin: false,
    stdout: false,
    stderr: false,
};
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
    assert_eq!(w.left(), PARTS);
}

/// Root's script cannot be run: what the person owns goes, each thing that needs root is said with its command, and what
/// a second run needs is kept. Then it can, and the second run finishes.
#[test]
fn a_step_that_fails_does_not_stop_the_others_and_is_said() {
    let mut w = World::new("fail", &PARTS);
    let root = w.host.root.replace(Box::new(|_| Err(Refused::Unsupported)));
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 10, "{}", ran.stderr);
    for said in [
        "still here, and doze with it",
        "doze containers default --undo",
        "doze dns-setup --uninstall",
        "run doze uninstall again",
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

/// Who else uses the names keeps them, and their files with them.
#[test]
fn the_names_stay_while_somebody_else_uses_them() {
    for who in ["dzc", "doze-aws", "doze-kafka"] {
        let mut w = World::new("others", &[Part::Names, Part::Files, Part::Link]);
        write(&w.at("bin").join(who), "");
        w.host
            .env
            .insert("PATH".into(), w.at("bin").display().to_string());
        let ran = w.doze(NONE, &["--yes", "uninstall"]);
        assert_eq!(ran.code, 0, "{who}: {}", ran.stderr);
        assert_eq!(w.left(), [Part::Names], "{who}");
        assert!(
            ran.stdout.contains(&format!("used by {who}")),
            "{}",
            ran.stdout
        );
        assert!(w.sb.home().join("names.json").is_file(), "{who}");
    }
}

/// What Homebrew installed is Homebrew's to remove, and a program that is not where doze puts one is the person's.
#[test]
fn what_another_tool_installed_is_said_and_stays() {
    let mut w = World::new("brew", &[Part::App, Part::Files]);
    std::fs::create_dir_all(w.at("system/opt/homebrew/Caskroom/doze")).unwrap();
    let brewed = w.at("homebrew/Cellar/doze/0.3.0/bin/doze");
    write(&brewed, "");
    w.host.exe = Some(brewed);
    let ran = w.doze(NONE, &["--yes", "uninstall"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(w.has(Part::App));
    for said in ["brew uninstall --cask doze", "brew uninstall doze "] {
        assert!(ran.stdout.contains(said), "{said}: {}", ran.stdout);
    }
    let w = World::new("hand", &[Part::Files]);
    let ran = w.doze(NONE, &["--yes", "uninstall"]);
    assert!(
        ran.stdout
            .contains(&format!("delete {}", w.at("elsewhere/doze").display())),
        "{}",
        ran.stdout
    );
    assert!(w.at("elsewhere/doze").is_file());
}

/// A `DOZE_HOME` of its own takes nothing with it that there is one of on a computer.
#[test]
fn another_doze_home_goes_alone() {
    let mut w = World::new(
        "home",
        &[
            Part::App,
            Part::Link,
            Part::Login,
            Part::Program,
            Part::Files,
        ],
    );
    write(&w.sb.home().join("somebodys.txt"), "");
    w.host.person_home = Some(w.at("me/.doze"));
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(
        w.left(),
        [Part::Link, Part::Login, Part::App, Part::Program]
    );
    assert_eq!(w.prompts(), 0);
    assert!(
        w.sb.home().join("somebodys.txt").is_file(),
        "not doze's to delete"
    );
}

/// `DOZE_HOME=$HOME`: folders with everyday names in it may be the person's, so none is deleted, asked for or not.
#[test]
fn a_home_with_the_persons_own_files_is_left_alone() {
    let mut w = World::new("mixed", &[]);
    for mine in ["bin/tool", "projects/novel/draft"] {
        write(&w.sb.home().join(mine), "mine");
    }
    let me = w.sb.home().display().to_string();
    w.host.env.insert("HOME".into(), me);
    w.host.person_home = Some(w.sb.home().join(".doze"));
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    for mine in ["bin/tool", "projects/novel/draft"] {
        assert!(w.sb.home().join(mine).is_file(), "{mine}");
    }
    assert!(
        ran.stdout.contains("holds your own files too"),
        "{}",
        ran.stdout
    );
}

/// The app holds its lock: it is asked to quit, and never killed. While it stays open its folder and itself stay.
#[test]
fn an_open_app_is_asked_to_quit() {
    for quits in [true, false] {
        let mut w = World::new("open", &[Part::App, Part::Files, Part::Data]);
        let lock = doze_projects::app::lock(&w.sb.home());
        std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
        let held = std::rc::Rc::new(std::cell::RefCell::new(
            doze_os::fs::try_lock(&lock).unwrap(),
        ));
        let asked = std::rc::Rc::new(std::cell::Cell::new(false));
        let (theirs, was_asked) = (held.clone(), asked.clone());
        w.host.programs = Some(Box::new(move |program, args| {
            if program != "osascript" {
                return None;
            }
            assert_eq!(args[1], "tell application id \"dev.doze.app\" to quit");
            was_asked.set(true);
            if quits {
                theirs.borrow_mut().take();
            }
            Some((0, String::new()))
        }));
        if !MAC && quits {
            continue; // nothing asks it there: the person quits it
        }
        let ran = w.doze(NONE, &["--yes", "uninstall"]);
        assert_eq!(asked.get(), MAC);
        assert_eq!(ran.code, if quits { 0 } else { 10 }, "{}", ran.stderr);
        assert_eq!(w.has(Part::App), !quits);
        assert_eq!(w.has(Part::Files), !quits, "{}", ran.stderr);
        assert!(w.has(Part::Data));
    }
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
    assert_eq!(v["data"]["goes"].as_array().unwrap().len(), 9, "{v}");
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

/// Stops the daemon if a test failed before `uninstall` did.
struct Reap(u32);

impl Drop for Reap {
    fn drop(&mut self) {
        if doze_os::process::alive(self.0) {
            let _ = doze_os::process::terminate(self.0);
        }
    }
}

/// A project that runs, with the real daemon: it is down before anything else goes, its data stands, and one whose daemon
/// was killed has what it left running stopped too.
#[test]
fn a_running_project_is_taken_down_first() {
    for killed in [false, true] {
        let mut w = World::new("up", &[Part::Files, Part::Names]);
        let off = doze_projects::shared::names_off(&w.sb.home());
        write(&off, "");
        w.host.daemon_exe = Some(env!("CARGO_BIN_EXE_doze").into());
        w.host.env.insert("DOZE_ZONE".into(), "off".into());
        let (config, started) = (w.sb.project().join("doze.hcl"), w.at("started"));
        let app = format!(
            "stack = \"shop\"\nhome = \"{}\"\n\ndefaults {{\n  names = false\n}}\n\napp \"api\" {{\n  run = \"echo $$ > {}; exec sleep 600\"\n}}\n",
            w.sb.home().display(),
            started.display()
        );
        // The daemon is a real process with this one's environment: without this line it would use the person's own home.
        assert!(app.contains("home = \"/private/tmp/dz-") || app.contains("home = \"/tmp/dz-"));
        write(&config, &app);
        let up = w.doze(NONE, &["up"]);
        assert_eq!(up.code, 0, "{}{}", up.stdout, up.stderr);
        let key = doze_projects::StackKey::for_config(&w.sb.home(), &config);
        let daemon = doze_projects::daemon_pid(&key).unwrap().pid;
        let _reap = Reap(daemon);
        let api: u32 = std::fs::read_to_string(&started)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let _reap_api = Reap(api);
        if killed {
            // Ours by its exact pid.
            let pid = daemon.to_string();
            assert!(
                Command::new("kill")
                    .args(["-9", &pid])
                    .status()
                    .unwrap()
                    .success()
            );
            while doze_os::process::alive(daemon) {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            // Linux ends a daemon's processes with it.
            assert!(!MAC || doze_os::process::alive(api));
        }
        let ran = w.doze(NONE, &["uninstall", "--dry-run"]);
        assert!(
            ran.stdout.contains("shop: taken down first"),
            "{}",
            ran.stdout
        );
        assert!(
            (killed && !MAC) || doze_os::process::alive(api),
            "a dry run stops nothing"
        );
        let ran = w.doze(NONE, &["--yes", "uninstall"]);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        assert!(!doze_os::process::alive(daemon) && !doze_os::process::alive(api));
        assert_eq!(w.left(), []);
        assert!(key.dir().is_dir(), "the project's data stays");
        assert!(config.is_file());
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
