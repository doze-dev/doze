//! A computer with doze on it, or with some of it, in a sandbox: what the `uninstall` tests take doze off. The files are the
//! sandbox's; root's script runs for real by `/bin/sh` as this user with every path of the machine's moved under the
//! sandbox and the machine's own programs replaced by nothing. Its home has `shared/names-off` before doze runs in it, and
//! the only processes doze is told of are the ones a test gives.
#![allow(dead_code)]

#[path = "fixture.rs"]
pub(crate) mod fixture;

use doze_cli::Terminals;
use doze_cli::ctx::{Process, Refused};
use doze_containers_client::fake::FakeEngine;
use doze_names::setup::{Paths, Plan};
use fixture::{FakeHost, Ran, Sandbox};
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) const NONE: Terminals = Terminals {
    stdin: false,
    stdout: false,
    stderr: false,
};
pub(crate) const TERMINAL: Terminals = Terminals {
    stdin: true,
    stdout: true,
    stderr: true,
};
pub(crate) const MAC: bool = cfg!(target_os = "macos");

/// One thing doze leaves on a computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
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

pub(crate) const PARTS: [Part; 10] = [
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

/// A module as doze unpacks it.
pub(crate) const MODULE: &str = "modules/doze/kafka/0.2.10-aarch64-apple-darwin";

/// Doze's record of a project.
pub(crate) const RECORD: &str = r#"{"schema": 1, "config": "/w/shop/doze.hcl"}"#;

pub(crate) struct World {
    pub(crate) sb: Sandbox,
    pub(crate) host: FakeHost,
}

pub(crate) fn write(at: &Path, text: &str) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, text).unwrap();
}

pub(crate) fn link(at: &Path, to: &Path) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    symlink(to, at).unwrap();
}

pub(crate) fn is_there(at: &Path) -> bool {
    std::fs::symlink_metadata(at).is_ok()
}

/// `script` as root would run it, on the sandbox at `root`.
pub(crate) fn on_the_sandbox(root: &Path, plan: &Plan) -> Result<(), Refused> {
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
    // As the machine's lists are now, where a test wrote them; else there is no such group.
    script.push_str(&format!(
        "getent () {{ [ -e '{system}/getent-'$1 ] || return 2; cat '{system}/getent-'$1; }}\n"
    ));
    script.push_str(&format!("aptget () {{ rm -f '{system}/package'; }}\n"));
    script.push_str(&format!(
        "gpasswd () {{ : > '{system}/left-the-group'; }}\n"
    ));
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
    pub(crate) fn new(tag: &str, parts: &[Part]) -> World {
        let sb = Sandbox::new(tag);
        let root = sb.root.clone();
        // Only what the parts put there, and what keeps doze off the machine's own names.
        std::fs::remove_dir_all(sb.home()).unwrap();
        write(&doze_projects::shared::names_off(&sb.home()), "");
        let mut host = FakeHost {
            system: Some(root.join("system")),
            person_home: Some(sb.home()),
            exe: Some(root.join("elsewhere/doze")),
            apps: vec![root.join("Applications")],
            ..FakeHost::default()
        };
        write(&root.join("elsewhere/doze"), "");
        write(&root.join("system/etc/hosts"), "127.0.0.1 localhost\n");
        write(&root.join("system/proc/mounts"), "proc /proc proc rw 0 0\n");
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
                ("getent", Some("group")) => Some((0, "doze-containers:x:990:\n".into())),
                ("getent", Some("passwd")) => Some((0, "root:x:0:0::/root:/bin/sh\n".into())),
                ("dpkg-query", Some("-W")) if system.join("package").is_file() => {
                    Some((0, "installed 0.1.11".into()))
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

    pub(crate) fn at(&self, path: &str) -> PathBuf {
        self.sb.root.join(path)
    }

    pub(crate) fn put(&mut self, p: Part) {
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
                let session = doze_os::after_restart::Session {
                    systemd: true,
                    desktop: false,
                };
                let after = doze_os::after_restart::place(&self.at("me"), None, session);
                if let Some(after) = after {
                    after.put(self.host.exe.as_ref().unwrap()).unwrap();
                }
            }
            Part::Files => write(&home.join(MODULE).join("bin/doze-kafka"), "x"),
            Part::Data => {
                write(&home.join("projects/shop-1/project.json"), RECORD);
                write(&home.join("projects/shop-1/clusters/db/base"), "precious");
            }
            Part::App => {
                write(
                    &self.at("Applications/Doze.app/Contents/MacOS/doze-app"),
                    "",
                );
                self.app_says("dev.doze.app");
            }
            Part::Program => {
                let at = self.at("me/.local/bin/doze");
                write(&at, "");
                self.host.exe = Some(at);
            }
        }
    }

    /// The Doze.app of this computer says it is `id`.
    pub(crate) fn app_says(&self, id: &str) {
        write(
            &self.at("Applications/Doze.app/Contents/Info.plist"),
            &format!(
                "<dict>\n  <key>CFBundleName</key>\n  <string>Doze</string>\n  <key>CFBundleIdentifier</key>\n  <string>{id}</string>\n</dict>\n"
            ),
        );
    }

    /// The engine answers, and has a volume of each project in `stacks`, until what this gives back is dropped.
    pub(crate) fn engine_with_volumes_of(&self, stacks: &[&str]) -> FakeEngine {
        let volumes = stacks.iter().map(|s| (format!("{s}-db-data"), Some(*s)));
        self.engine_with(&volumes.collect::<Vec<_>>())
    }

    /// The same with these volumes: the name of each, and the project that made it.
    pub(crate) fn engine_with(&self, volumes: &[(String, Option<&str>)]) -> FakeEngine {
        let volume = |(name, of): &(String, Option<&str>)| {
            let labels: std::collections::BTreeMap<_, _> =
                of.iter().map(|s| ("dev.doze.stack", s)).collect();
            serde_json::json!({"name": name, "bytes": 7, "used_by": [], "anonymous": false, "labels": labels})
        };
        let volumes: Vec<_> = volumes.iter().map(volume).collect();
        let answer = serde_json::json!({"on": "volume.list", "repeat": true, "frames": [{"ok": {"volumes": volumes}}]});
        let script = format!(
            "{}\n{{\"on\": \"container.list\", \"repeat\": true, \"frames\": [{{\"ok\": {{\"containers\": []}}}}]}}\n{answer}",
            r#"{"hello": {"proto": 1, "version": "0.1.11"}}"#
        );
        FakeEngine::start(&self.at("run"), &script).unwrap()
    }

    /// Another doze home of the person's, with the project `blog`, whose daemon does not run.
    pub(crate) fn another_home(&self) -> PathBuf {
        let other = self.at("other");
        write(&other.join("projects/blog-1/project.json"), RECORD);
        write(
            &self.sb.home().join("homes"),
            &format!("{}\n", other.display()),
        );
        other
    }

    /// The home is not the person's own from here on: theirs is in their folder.
    pub(crate) fn of_a_doze_home(&mut self) {
        self.host.person_home = Some(self.at("me/.doze"));
    }

    /// What `getent` answers from here on, by the list it is asked for; `None`: there is no such program. The person (501) is
    /// in the group's list until they leave the group.
    pub(crate) fn getent(&mut self, says: impl Fn(&str) -> Option<(i32, &'static str)> + 'static) {
        let before = self.host.programs.take().unwrap();
        let left = self.at("system/left-the-group");
        self.host.programs = Some(Box::new(move |program, args| match program {
            "getent" => says(args.first()?).map(|(code, out)| {
                let out = match left.exists() {
                    true => out.replace(":501,", ":").replace(":501\n", ":\n"),
                    false => out.to_owned(),
                };
                (code, out)
            }),
            _ => before(program, args),
        }));
    }

    /// A `dzc` of the person's own, on their `PATH`.
    pub(crate) fn with_dzc(&mut self) {
        write(&self.at("bin/dzc"), "");
        let path = self.at("bin").display().to_string();
        self.host.env.insert("PATH".into(), path);
    }

    /// Whether the last run's words, wherever it put them, have `said`.
    pub(crate) fn says(ran: &Ran, said: &str) -> bool {
        ran.stdout.contains(said) || ran.stderr.contains(said)
    }

    /// `up` starts the real daemon, whose folder and doze home are this sandbox's whatever its doze.hcl says: a daemon takes
    /// the environment of the process that starts it, which is the person's.
    pub(crate) fn with_the_daemon(&mut self) {
        let at = self.at("daemon/doze");
        let text = format!(
            "#!/bin/sh\nexec /usr/bin/env DOZE_UNDER_TEST=1 HOME='{}' DOZE_HOME='{}' DOZE_ZONE=off '{}' \"$@\"\n",
            self.at("me").display(),
            self.sb.home().display(),
            fixture::program::BUILT
        );
        write(&at, &text);
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
        self.host.daemon_exe = Some(at);
        self.host.env.insert("DOZE_ZONE".into(), "off".into());
    }

    /// Whether `p` is still on the computer.
    pub(crate) fn has(&self, p: Part) -> bool {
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
            Part::Login => {
                is_there(&doze_os::autostart::path_in(&self.at("me"), None).unwrap())
                    || !doze_os::after_restart::there(&self.at("me"), None).is_empty()
            }
            Part::Files => is_there(&home.join("modules")),
            Part::Data => is_there(&home.join("projects/shop-1/clusters/db/base")),
            Part::App => is_there(&self.at("Applications/Doze.app")),
            Part::Program => is_there(&self.at("me/.local/bin/doze")),
        }
    }

    pub(crate) fn left(&self) -> Vec<Part> {
        PARTS.into_iter().filter(|p| self.has(*p)).collect()
    }

    pub(crate) fn doze(&self, term: Terminals, args: &[&str]) -> Ran {
        fixture::run(&self.sb, &self.host, term, false, args)
    }

    pub(crate) fn types(&self, lines: &[&str]) {
        let mut all = self.host.answers.borrow_mut();
        all.extend(lines.iter().map(|l| (*l).to_owned()));
    }

    pub(crate) fn prompts(&self) -> usize {
        self.host.privileged.borrow().len()
    }
}

/// Stops the daemon if a test failed before `uninstall` did.
pub(crate) struct Reap(pub(crate) u32);

impl Drop for Reap {
    fn drop(&mut self) {
        if doze_os::process::alive(self.0) {
            let _ = doze_os::process::terminate(self.0);
        }
    }
}

/// The process `pid` as doze sees it on a machine: what the system says of it.
pub(crate) fn process(pid: u32) -> Process {
    Process {
        pid,
        args: doze_os::identity::arguments(pid).unwrap(),
        env: doze_os::identity::environment(pid).unwrap(),
    }
}
