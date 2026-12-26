//! `doze uninstall` for real, as root, on a whole Linux machine: the names are set up by `doze dns-setup` with systemd's
//! own units, and everything goes. It alters the machine it runs on, so it runs only when asked, in a throwaway Linux
//! container with systemd as its first process (`docker run --privileged --tmpfs /run … /usr/lib/systemd/systemd`; packages
//! sudo, ca-certificates, systemd-resolved, dbus), as root:
//!
//! `DOZE_UNINSTALL_AS_ROOT_UID=<uid> uninstall_as_root --nocapture`
//!
//! The person of that uid has a home whose path contains "e2e", may use sudo without a password, and has the doze to test at
//! `~/.local/bin/doze`.
#![cfg(target_os = "linux")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use std::path::{Path, PathBuf};
use std::process::Command;

const LINK: &str = "/usr/local/bin/doze";
const SOCKET: &str = "/var/run/docker.sock";
const OURS: &str = "/run/doze-containers/docker.sock";
const ENGINE_DATA: &str = "/var/lib/doze-containers";
/// What a set-up leaves on the machine, under these folders, in a file with doze in its name.
const PLACES: [&str; 8] = [
    "/etc/systemd",
    "/etc/sysctl.d",
    "/etc/ssl/certs",
    "/usr/local",
    "/var/log",
    "/var/lib",
    "/run/systemd/resolve",
    "/usr/share/doc",
];

struct Person {
    uid: u32,
    home: PathBuf,
}

fn person() -> Option<Person> {
    let Some(uid) = std::env::var("DOZE_UNINSTALL_AS_ROOT_UID").ok() else {
        eprintln!("uninstall_as_root: skipped (see the top of the file for how it runs)");
        return None;
    };
    let uid: u32 = uid.parse().unwrap();
    assert!(uid != 0 && doze_os::privilege::is_privileged().unwrap());
    let home = doze_os::privilege::home_of(uid).expect("a user of this machine");
    let named = home.to_string_lossy().contains("e2e");
    assert!(named, "never a real home: {}", home.display());
    assert!(
        Path::new("/.dockerenv").exists() || std::env::var_os("container").is_some(),
        "never a real machine: this is no container"
    );
    Some(Person { uid, home })
}

struct Ran {
    code: i32,
    out: String,
}

fn sh(script: &str) -> Ran {
    let out = Command::new("/bin/sh")
        .args(["-c", script])
        .output()
        .unwrap();
    let said = [out.stdout, out.stderr].concat();
    Ran {
        code: out.status.code().unwrap_or(-1),
        out: String::from_utf8_lossy(&said).into_owned(),
    }
}

impl Person {
    /// `doze …` as the person starts it.
    fn doze(&self, args: &str) -> Ran {
        let exe = self.home.join(".local/bin/doze");
        let ran = sh(&format!(
            "cd / && sudo -u '#{}' -H {} {args}",
            self.uid,
            exe.display()
        ));
        println!("$ doze {args}\n{}[exit {}]\n", ran.out, ran.code);
        ran
    }

    fn file(&self, at: &str, text: &str) {
        let at = self.home.join(at);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, text).unwrap();
        assert_eq!(
            sh(&format!(
                "chown -R {0}:{0} {1}",
                self.uid,
                self.home.display()
            ))
            .code,
            0
        );
    }

    /// Everything of doze on the machine: the names by its own command, the rest by hand, each as doze leaves it.
    fn set_up(&self) {
        let exe = std::fs::read(self.home.join(".local/bin/doze")).unwrap();
        assert!(!exe.is_empty());
        let ran = self.doze("dns-setup");
        assert_eq!(ran.code, 0, "{}", ran.out);
        assert_eq!(sh("systemctl is-active doze-netd.service").code, 0);
        std::os::unix::fs::symlink(self.home.join(".local/bin/doze"), LINK).unwrap();
        std::os::unix::fs::symlink(OURS, SOCKET).unwrap();
        self.file(
            ".doze/containers/default-socket.json",
            &format!("{{\"socket\":\"{SOCKET}\",\"was\":null,\"ours\":\"{OURS}\"}}"),
        );
        self.file(".doze/projects/shop-1/clusters/db/base", "precious");
        self.file(
            ".config/autostart/dev.doze.app.desktop",
            "[Desktop Entry]\n",
        );
        let made = sh(
            // With the engine's own `dzc`, and the link its tarball's installer makes for it: neither is a user of the names.
            "set -e; d=$(mktemp -d); mkdir -p $d/p/DEBIAN $d/p/usr/share/doc/doze-containers $d/p/usr/libexec/doze-containers; echo x > $d/p/usr/share/doc/doze-containers/x; \
             printf '#!/bin/sh\\n' > $d/p/usr/libexec/doze-containers/dzc; chmod 755 $d/p/usr/libexec/doze-containers/dzc; ln -s /usr/libexec/doze-containers/dzc $d/p/usr/libexec/doze-containers/link; \
             mkdir -p $d/p/usr/local/bin; mv $d/p/usr/libexec/doze-containers/link $d/p/usr/local/bin/dzc; \
             printf 'Package: doze-containers\\nVersion: 0.1.11\\nArchitecture: all\\nMaintainer: e2e\\nDescription: e2e\\n' > $d/p/DEBIAN/control; \
             dpkg-deb --build $d/p $d/e.deb >/dev/null; dpkg -i $d/e.deb >/dev/null; mkdir -p /var/lib/doze-containers; echo image > /var/lib/doze-containers/layer",
        );
        assert_eq!(made.code, 0, "{}", made.out);
        assert!(!of_doze().is_empty());
    }
}

/// Every file of doze's outside the person's home, and what the machine's own lists say of it.
fn of_doze() -> Vec<String> {
    let mut all: Vec<String> = sh(&format!(
        "find {} -iname '*doze*' 2>/dev/null",
        PLACES.join(" ")
    ))
    .out
    .lines()
    .map(str::to_owned)
    .collect();
    let lists = sh(
        "grep -H doze /etc/hosts /etc/ssl/certs/ca-certificates.crt; systemctl list-units --all --no-legend 'doze*'; \
         dpkg-query -W -f '${Status} ${Package}\\n' doze-containers 2>/dev/null | grep '^install ok'; pgrep -a doze; ls /run/doze* 2>/dev/null",
    );
    all.extend(lists.out.lines().map(str::to_owned));
    all.extend(
        std::fs::read_link(SOCKET)
            .ok()
            .map(|to| to.display().to_string()),
    );
    all
}

#[test]
fn everything_goes_and_the_data_waits_to_be_asked_for() {
    let Some(p) = person() else { return };
    let exe = p.home.join(".local/bin/doze");
    let kept = p.home.join("doze-kept");
    std::fs::copy(&exe, &kept).unwrap();
    let hosts = std::fs::read_to_string("/etc/hosts").unwrap();
    let roots = std::fs::read("/etc/ssl/certs/ca-certificates.crt").unwrap();
    p.set_up();
    let before = of_doze();
    println!("of doze on this machine:\n{}\n", before.join("\n"));

    // Shown, and without a yes: nothing changes.
    assert_eq!(p.doze("uninstall --dry-run").code, 0);
    assert_eq!(p.doze("uninstall </dev/null").code, 9);
    assert_eq!(of_doze(), before);

    // Under sudo too it is the person's run: nothing of root's under the home.
    let under = sh(&format!(
        "cd / && sudo -u '#{}' -H sudo {} uninstall --yes",
        p.uid,
        exe.display()
    ));
    println!(
        "$ sudo doze uninstall --yes\n{}[exit {}]\n",
        under.out, under.code
    );
    assert_eq!(under.code, 0, "{}", under.out);
    let left = of_doze();
    assert!(
        left.iter().all(|l| l.starts_with(ENGINE_DATA)) && !left.is_empty(),
        "{left:?}"
    );
    assert!(
        p.home
            .join(".doze/projects/shop-1/clusters/db/base")
            .is_file()
    );
    let roots_file = sh(&format!("find {} -uid 0", p.home.join(".doze").display()));
    assert_eq!(roots_file.out, "", "root wrote nothing in the home");
    assert!(!exe.exists());

    // The person comes back for the data; then there is nothing.
    std::fs::rename(&kept, &exe).unwrap();
    assert_eq!(p.doze("uninstall --yes --delete-data").code, 0);
    assert_eq!(of_doze(), Vec::<String>::new());
    assert!(!p.home.join(".doze").exists() && !exe.exists());
    assert_eq!(std::fs::read_to_string("/etc/hosts").unwrap(), hosts);
    assert_eq!(
        std::fs::read("/etc/ssl/certs/ca-certificates.crt").unwrap(),
        roots
    );
    assert_ne!(sh("getent hosts api.shop.doze").code, 0);
}
