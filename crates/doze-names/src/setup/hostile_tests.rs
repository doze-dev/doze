//! Every root script this crate makes, run by a real shell with folders whose names a shell, a job's file or a systemd unit
//! would act on: `$(…)`, backquotes, both quotes, a space, and line breaks around the word that once ended a job's text.
//! Nothing of such a name may run, and each path must reach its command whole. The machine's commands are stand-ins that
//! write down what they were given, and the shell can start no program of its own.

#![allow(clippy::unwrap_used, clippy::panic)]

use super::*;
use crate::ca::{Ca, ca_dir};
use crate::resolvconf::Manager;
use crate::trust_store::Orphan;
use std::process::Command;

/// The commands the scripts use.
const COMMANDS: [&str; 25] = [
    "launchctl",
    "systemctl",
    "rm",
    "mkdir",
    "cp",
    "mv",
    "chown",
    "chmod",
    "cat",
    "security",
    "shasum",
    "cut",
    "sysctl",
    "ip",
    "cmp",
    "killall",
    "dscacheutil",
    "ln",
    "sleep",
    "resolvectl",
    "scutil",
    "openssl",
    "touch",
    "grep",
    "sync",
];

struct Hostile {
    top: PathBuf,
    /// The machine's root and the doze home, both with the name.
    root: PathBuf,
    home: PathBuf,
}

impl Hostile {
    fn new(tag: &str) -> Hostile {
        let top = std::env::temp_dir().join(format!("dz-hostile-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        // What would run, runs in the folder the shell is started in.
        let name =
            "a $(touch ran) `touch ran` 'q' \"d\" %h\nPLIST\ntouch ran\nUser=root\nExecStartPre=x";
        let (root, home) = (top.join(format!("m {name}")), top.join(format!("h {name}")));
        for dir in [&root, &home] {
            std::fs::create_dir_all(dir).unwrap();
        }
        Hostile { top, root, home }
    }

    fn setup(&self, os: Os) -> Setup {
        let paths = Paths::under(&self.root);
        for file in [
            &paths.launchd_job,
            &paths.fixd_job,
            &paths.sysctl,
            &paths.hosts,
            &paths.zone_unit,
            &paths.netd_unit,
            &paths.dnsmasq_dir.join("doze.conf"),
        ] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        }
        std::fs::write(&paths.hosts, "127.0.0.1 localhost\n").unwrap();
        Setup {
            os,
            paths,
            home: self.home.clone(),
            daemon: Daemon {
                program: self.home.join("bin/doze"),
                args: vec![crate::HELPER_ARG.into()],
            },
            user: Some((501, 20)),
            by: By::Doze,
            leaves_older: false,
        }
    }

    /// Runs `script` and gives every argument its commands got.
    fn run(&self, script: &str) -> Vec<String> {
        let log = self.top.join("log");
        std::fs::write(&log, "").unwrap();
        let mut all = String::from("PATH=/nowhere\n");
        for name in COMMANDS {
            let code = if name == "cmp" { "; return 1" } else { "" };
            all.push_str(&format!(
                "{name} () {{ printf '%s\\0' \"$@\" >> \"$LOG\"{code}; }}\n"
            ));
        }
        // They only read, and what they say decides what the script does.
        for name in ["sha256sum", "readlink"] {
            all.push_str(&format!(
                "{name} () {{ /usr/bin/env PATH=/usr/bin:/bin:/sbin {name} \"$@\"; }}\n"
            ));
        }
        // The one program that is named by its folder, and the ones no function can be named after.
        all.push_str(
            &script
                .replace("/usr/sbin/scutil", "scutil")
                .replace("update-ca-certificates", "true")
                .replace("update-ca-trust", "true"),
        );
        let out = Command::new("/bin/sh")
            .args(["-c", &all])
            .current_dir(&self.top)
            .env("LOG", &log)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(!self.top.join("ran").exists(), "it ran:\n{script}");
        let given = std::fs::read_to_string(&log).unwrap();
        let given: Vec<String> = given.split('\0').map(str::to_owned).collect();
        assert!(
            !given.iter().any(|a| a == "ran") && !said.contains("not found"),
            "{said}\n{given:?}\n{script}"
        );
        given
    }
}

impl Drop for Hostile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.top);
    }
}

fn text(p: &Path) -> String {
    p.display().to_string()
}

#[test]
fn the_macs_scripts_run_nothing_of_a_folders_name() {
    let h = Hostile::new("mac");
    let s = h.setup(Os::Mac);
    let (plist, fixd) = (mac::launchd_plist(&s, 501, 20), mac::fixd_plist(&s, 501));
    let given = h.run(&mac::plan_for(&s, &plist, &fixd).script);
    assert!(given.contains(&text(&s.daemon.program)), "{given:?}");
    // The job's file is what doze wrote, to the last byte.
    assert_eq!(
        std::fs::read_to_string(&s.paths.launchd_job).unwrap(),
        plist
    );
    assert_eq!(std::fs::read_to_string(&s.paths.fixd_job).unwrap(), fixd);
    assert_eq!(crate::here::home_in(&plist).as_deref(), Some(&*h.home));

    let ca = Ca::load_or_create(&ca_dir(&h.home)).unwrap();
    std::fs::write(
        h.home.join(crate::ROUTES_FILE),
        r#"{"shop.example": ["/x"], "$(touch ran)": ["/x"], "../../etc/passwd": ["/x"]}"#,
    )
    .unwrap();
    let plan = s.uninstall_plan().unwrap();
    let given = h.run(&plan.script);
    for path in [&s.paths.launchd_job, &s.paths.helper, &s.paths.helper_log] {
        assert!(given.contains(&text(path)), "{}: {given:?}", path.display());
    }
    assert!(given.contains(&ca.fingerprint()), "{given:?}");
    assert!(!given.iter().any(|a| a.contains("passwd")), "{given:?}");
    let given = h.run(&plan.as_user_before);
    assert!(given.contains(&text(&ca.root_path())), "{given:?}");
    let own = s.home_plan().unwrap();
    h.run(&own.script);
    h.run(&own.as_user_before);

    let old = Orphan {
        fingerprint: ca.fingerprint(),
        common_name: "doze local CA · $(touch ran)".into(),
        valid_from: String::new(),
        pem: "x".into(),
    };
    let plan = forget::plan(Os::Mac, &h.home, &[old]).unwrap();
    h.run(&plan.script);
    h.run(&plan.as_user_before);
}

#[test]
fn linuxs_scripts_run_nothing_of_a_folders_name() {
    let h = Hostile::new("linux");
    let s = h.setup(Os::Linux);
    for manager in [Manager::Resolved, Manager::NetworkManager] {
        let facts = linux::Facts {
            manager,
            dnsmasq: true,
            // As the run before left it: the script goes by that.
            hosts: std::fs::read_to_string(&s.paths.hosts).ok(),
        };
        let given = h.run(&linux::install_plan(&s, &facts).unwrap().script);
        assert!(given.contains(&text(&s.paths.netd_program)), "{given:?}");
    }
    let unit = std::fs::read_to_string(&s.paths.netd_unit).unwrap();
    assert_eq!(unit.matches("\nUser=").count(), 1, "{unit}");
    assert!(!unit.contains("\nExecStartPre="), "{unit}");
    let registry = s.registry().display().to_string();
    assert_eq!(crate::here::unit_serves(&unit), Some(registry), "{unit}");

    Ca::load_or_create(&ca_dir(&h.home)).unwrap();
    let given = h.run(&s.uninstall_plan().unwrap().script);
    assert!(given.contains(&text(&s.paths.netd_unit)), "{given:?}");
    h.run(&s.home_plan().unwrap().script);
}
