//! `doze uninstall` for real, as root, on a whole Linux machine: the names are set up by `doze dns-setup` with systemd's
//! own units, and everything goes. It alters the machine it runs on, so it runs only when asked, as root in a throwaway Linux
//! container with systemd as its first process. `.github/ci/uninstall-as-root.sh` makes one, runs it there and removes it; CI
//! does so on its Linux runner.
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
use std::sync::{Mutex, MutexGuard, PoisonError};

const LINK: &str = "/usr/local/bin/doze";
const SOCKET: &str = "/var/run/docker.sock";
const OURS: &str = "/run/doze-containers/docker.sock";
const ENGINE_DATA: &str = "/var/lib/doze-containers";
const GROUP: &str = "doze-containers";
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

/// The person, and the machine for this test alone: the tests alter the same one.
struct Person {
    uid: u32,
    name: String,
    home: PathBuf,
    _alone: MutexGuard<'static, ()>,
}

static MACHINE: Mutex<()> = Mutex::new(());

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
    let name = sh(&format!("id -un {uid}")).out.trim().to_owned();
    let _alone = MACHINE.lock().unwrap_or_else(PoisonError::into_inner);
    Some(Person {
        uid,
        name,
        home,
        _alone,
    })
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

    /// How often this person became root so far.
    fn passwords(&self) -> usize {
        let log = sh("journalctl --sync; journalctl -q --no-pager -t sudo");
        let own = format!(" {} : ", self.name);
        let asked =
            |l: &&str| l.contains(&own) && l.contains("USER=root") && l.contains("COMMAND=");
        log.out.lines().filter(asked).count()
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
        // dpkg takes an empty folder with the package that had a file in it.
        std::fs::create_dir_all("/usr/local/bin").unwrap();
        std::os::unix::fs::symlink(self.home.join(".local/bin/doze"), LINK).unwrap();
        std::os::unix::fs::symlink(OURS, SOCKET).unwrap();
        self.file(
            ".doze/containers/default-socket.json",
            &format!("{{\"socket\":\"{SOCKET}\",\"was\":null,\"ours\":\"{OURS}\"}}"),
        );
        let record = r#"{"schema": 1, "config": "/w/shop/doze.hcl"}"#;
        self.file(".doze/projects/shop-1/project.json", record);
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
             printf '#!/bin/sh\\n[ \"$1\" != purge ] || rm -rf /var/lib/doze-containers\\n' > $d/p/DEBIAN/postrm; chmod 755 $d/p/DEBIAN/postrm; \
             dpkg-deb --build $d/p $d/e.deb >/dev/null; dpkg -i $d/e.deb >/dev/null; mkdir -p /var/lib/doze-containers; echo image > /var/lib/doze-containers/layer",
        );
        assert_eq!(made.code, 0, "{}", made.out);
        let group = sh(&format!(
            "groupadd -r {GROUP} && usermod -aG {GROUP} {}",
            self.name
        ));
        assert_eq!(group.code, 0, "{}", group.out);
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
    let asked = p.passwords();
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
    assert!(!under.out.contains("still here"), "{}", under.out);
    // The `sudo` that was typed, and doze's one for all of root's work: it gave root up to go on as the person.
    assert_eq!(p.passwords(), asked + 2);
    // A package that was removed and not purged is still in dpkg's own list, for its data's sake.
    let mut left = of_doze();
    left.retain(|l| !l.starts_with("/var/lib/dpkg/"));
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
    std::fs::copy(&kept, &exe).unwrap();
    assert_eq!(p.doze("uninstall --yes --delete-data").code, 0);
    assert_eq!(of_doze(), Vec::<String>::new());
    assert!(!p.home.join(".doze").exists() && !exe.exists());
    assert!(!is_group(), "the group goes with the engine");
    assert_eq!(std::fs::read_to_string("/etc/hosts").unwrap(), hosts);
    assert_eq!(
        std::fs::read("/etc/ssl/certs/ca-certificates.crt").unwrap(),
        roots
    );
    assert_ne!(sh("getent hosts api.shop.doze").code, 0);
    // For the next test.
    std::fs::rename(&kept, &exe).unwrap();
}

/// The person may not use sudo any more: it exits 1, and nothing is deleted, however much was asked for. Once they may, all goes.
#[test]
fn a_sudo_that_refuses_deletes_nothing() {
    let Some(p) = person() else { return };
    let exe = p.home.join(".local/bin/doze");
    let kept = p.home.join("doze-kept");
    std::fs::copy(&exe, &kept).unwrap();
    p.set_up();
    let before = of_doze();
    assert_eq!(sh("mv /etc/sudoers.d/e2e /root/").code, 0);
    let ran = p.doze("uninstall --yes --delete-data </dev/null");
    let back = sh("mv /root/e2e /etc/sudoers.d/");
    assert_eq!(back.code, 0, "{}", back.out);
    assert_eq!(ran.code, 10, "{}", ran.out);
    let said = "nothing was done as an administrator";
    assert!(ran.out.contains(said), "{}", ran.out);
    assert_eq!(of_doze(), before);
    let data = p.home.join(".doze/projects/shop-1/clusters/db/base");
    assert!(data.is_file() && exe.exists() && is_group());
    assert!(
        p.home
            .join(".config/autostart/dev.doze.app.desktop")
            .is_file()
    );
    assert_eq!(p.doze("uninstall --yes --delete-data").code, 0);
    assert_eq!(of_doze(), Vec::<String>::new());
    assert!(!p.home.join(".doze").exists() && !exe.exists());
    std::fs::rename(&kept, &exe).unwrap();
}

fn is_group() -> bool {
    // By its own path: a test puts one that fails before it.
    sh(&format!("/usr/bin/getent group {GROUP}")).code == 0
}

fn in_group(who: &str) -> bool {
    let groups = sh(&format!("id -nG {who}")).out;
    groups.split_whitespace().any(|g| g == GROUP)
}

/// Another user of the machine's one engine: `come` and `go` are what root does to make and end it.
struct Other {
    what: &'static str,
    said: &'static str,
    come: &'static str,
    go: &'static str,
    /// The person leaves the group: their own `dzc` would need it, and a list that fails does not say that they are in it.
    leaves: bool,
    /// Other people use it, or may, so `doze containers uninstall` keeps the data too.
    people: bool,
}

const OTHERS: [Other; 5] = [
    // Nothing answers here as the engine, so the container does not start; its home is one that uses the engine all the same.
    Other {
        what: "another doze home with a container",
        said: "the doze home ~/other",
        come: "cd ~e2e && mkdir blog && printf 'container \"web\" {\n  image = \"nginx\"\n}\n' > blog/doze.hcl && chown -R e2e: blog
            cd blog && sudo -u e2e -H env DOZE_HOME=~e2e/other timeout 60 ../.local/bin/doze up
            sudo -u e2e -H env DOZE_HOME=~e2e/other ../.local/bin/doze down",
        go: "rm -r ~e2e/other ~e2e/blog",
        leaves: false,
        people: false,
    },
    Other {
        what: "in the group's list",
        said: "the user anna",
        come: "useradd -m anna && usermod -aG doze-containers anna",
        go: "userdel -r anna",
        leaves: true,
        people: true,
    },
    Other {
        what: "by their primary group",
        said: "the user anna",
        come: "useradd -m -g doze-containers anna",
        go: "userdel -r anna",
        leaves: true,
        people: true,
    },
    Other {
        what: "a dzc of the person's own",
        said: "dzc (",
        come: "printf '#!/bin/sh\n' > ~e2e/.local/bin/dzc && chmod 755 ~e2e/.local/bin/dzc",
        go: "rm ~e2e/.local/bin/dzc",
        leaves: false,
        people: false,
    },
    Other {
        what: "a getent that fails",
        said: "who else uses it cannot be told",
        come: "printf '#!/bin/sh\\nexit 1\\n' > /usr/local/sbin/getent && chmod 755 /usr/local/sbin/getent",
        go: "rm /usr/local/sbin/getent",
        leaves: false,
        people: true,
    },
];

/// The engine's own uninstall: never their data, and not the engine for a plain yes.
fn the_engines_own_uninstall_refuses(p: &Person, other: &Other) {
    let asked = p.passwords();
    for args in ["--delete-data -y --force", "-y"] {
        let ran = p.doze(&format!("containers uninstall {args}"));
        let who = other.said.trim_start_matches("the user ");
        let refused = ran.code != 0 && ran.out.contains(who);
        assert!(refused, "{}: {}", other.what, ran.out);
    }
    assert_eq!(p.passwords(), asked, "{}: root is not asked", other.what);
}

/// Finding 4 of the review: the engine is the whole machine's. While somebody else uses it, one person's uninstall leaves it,
/// its data, its group and the others' place in that; once nobody does, it goes.
#[test]
fn the_engine_stays_while_others_use_it() {
    let Some(p) = person() else { return };
    let exe = p.home.join(".local/bin/doze");
    let kept = p.home.join("doze-kept");
    for other in OTHERS {
        println!("== {}", other.what);
        let what = other.what;
        std::fs::copy(&exe, &kept).unwrap();
        p.set_up();
        let came = sh(&other.come.replace("~e2e", &p.home.display().to_string()));
        println!("{}", came.out);
        assert_eq!(came.code, 0, "{what}: {}", came.out);
        let anna = other.said.contains("anna");
        assert!(in_group(&p.name) && (!anna || in_group("anna")), "{what}");

        if other.people {
            the_engines_own_uninstall_refuses(&p, &other);
        }
        let asked = p.passwords();
        let ran = p.doze("uninstall --yes --delete-data");
        assert_eq!(ran.code, 0, "{what}: {}", ran.out);
        assert!(ran.out.contains(other.said), "{what}: {}", ran.out);
        assert_eq!(p.passwords(), asked + 1, "{what}");
        let engine = sh("dpkg-query -W -f '${Status}' doze-containers").out;
        assert_eq!(engine, "install ok installed", "{what}");
        let layer = std::fs::read_to_string(Path::new(ENGINE_DATA).join("layer"));
        assert_eq!(layer.unwrap(), "image\n", "{what}");
        assert!(is_group() && (!anna || in_group("anna")), "{what}");
        assert_eq!(in_group(&p.name), !other.leaves, "{what}");
        assert!(!p.home.join(".doze/projects").exists(), "{what}");
        // Docker's place is the engine's, which stays, and the way back is said.
        assert_eq!(
            std::fs::read_link(SOCKET).unwrap(),
            Path::new(OURS),
            "{what}"
        );
        assert!(
            ran.out.contains("sudo rm '/var/run/docker.sock'"),
            "{what}: {}",
            ran.out
        );

        // Again, with nobody else: now it goes, and all that stayed for them.
        let gone = sh(&other.go.replace("~e2e", &p.home.display().to_string()));
        assert_eq!(gone.code, 0, "{what}: {}", gone.out);
        std::fs::rename(&kept, &exe).unwrap();
        std::fs::copy(&exe, &kept).unwrap();
        assert_eq!(p.doze("uninstall --yes --delete-data").code, 0, "{what}");
        assert_eq!(of_doze(), Vec::<String>::new(), "{what}");
        assert!(!is_group(), "{what}");
        std::fs::rename(&kept, &exe).unwrap();
    }
}

/// Finding 8 on Linux: a key that is broken does not keep the trust in the certificate, in the store that programs read.
#[test]
fn a_broken_key_does_not_keep_the_trust() {
    let Some(p) = person() else { return };
    let exe = p.home.join(".local/bin/doze");
    let kept = p.home.join("doze-kept");
    let store = || std::fs::read("/etc/ssl/certs/ca-certificates.crt").unwrap();
    let before = store();
    std::fs::copy(&exe, &kept).unwrap();
    assert_eq!(p.doze("dns-setup").code, 0);
    assert_ne!(store(), before, "it is trusted");
    p.file(".doze/ca/root.key", "garbage");
    let ran = p.doze("uninstall --yes");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert_eq!(store(), before);
    assert_eq!(of_doze(), Vec::<String>::new());
    std::fs::rename(&kept, &exe).unwrap();
}

/// Point 1: another disk is mounted under the engine's data. Neither uninstall empties it, not even by the package's own
/// purge, which looks at no mounts: nothing of the engine goes until it is unmounted.
#[test]
fn a_disk_mounted_under_the_data_is_never_emptied() {
    let Some(p) = person() else { return };
    let exe = p.home.join(".local/bin/doze");
    let kept = p.home.join("doze-kept");
    std::fs::copy(&exe, &kept).unwrap();
    p.set_up();
    let disk = format!("{ENGINE_DATA}/disk");
    let film = Path::new(&disk).join("film");
    let mounted = sh(&format!(
        "mkdir -p {disk} && mount -t tmpfs none {disk} && echo mine > {disk}/film"
    ));
    assert_eq!(mounted.code, 0, "{}", mounted.out);
    let installed =
        || sh("dpkg-query -W -f '${Status}' doze-containers").out == "install ok installed";
    for args in [
        "containers uninstall --delete-data -y --force",
        "uninstall --yes --delete-data",
    ] {
        let ran = p.doze(args);
        assert_ne!(ran.code, 0, "{args}: {}", ran.out);
        assert!(film.is_file(), "{args}: {}", ran.out);
        assert!(Path::new(ENGINE_DATA).join("layer").is_file(), "{args}");
        assert!(
            installed() && is_group(),
            "{args}: nothing of it is removed"
        );
        assert!(ran.out.contains("mounted"), "{args}: {}", ran.out);
    }
    assert_eq!(sh(&format!("umount {disk}")).code, 0);
    assert_eq!(p.doze("uninstall --yes --delete-data").code, 0);
    assert_eq!(of_doze(), Vec::<String>::new());
    std::fs::rename(&kept, &exe).unwrap();
}

/// Point 3 on Linux: the file that was kept of a rotated-out root is broken, and the root is still in the store.
#[test]
fn a_rotated_root_whose_file_is_broken_is_no_longer_trusted() {
    let Some(p) = person() else { return };
    let exe = p.home.join(".local/bin/doze");
    let kept = p.home.join("doze-kept");
    let store = || std::fs::read("/etc/ssl/certs/ca-certificates.crt").unwrap();
    let before = store();
    std::fs::copy(&exe, &kept).unwrap();
    assert_eq!(p.doze("dns-setup").code, 0);
    let ca = p.home.join(".doze/ca");
    let old = std::fs::read_to_string(ca.join("root.crt")).unwrap();
    let sum = sh(&format!(
        "openssl x509 -in {}/root.crt -outform der | sha256sum | cut -d' ' -f1",
        ca.display()
    ));
    let fp = sum.out.trim();
    assert_eq!(fp.len(), 64, "{fp}");
    p.file("shop/doze.hcl", "");
    let stack = p.home.join("shop/doze.hcl");
    let rotated = p.doze(&format!("-c {} trust --rotate", stack.display()));
    assert_eq!(rotated.code, 0, "{}", rotated.out);
    // Trusted again, as after a rotation whose password was refused.
    let held = "/usr/local/share/ca-certificates/doze-local-ca.crt";
    std::fs::write(held, &old).unwrap();
    assert_eq!(sh("update-ca-certificates").code, 0);
    assert!(String::from_utf8_lossy(&store()).contains(old.trim()));
    p.file(".doze/ca/previous.json", &format!("[\"{fp}\"]"));
    p.file(&format!(".doze/ca/previous/{fp}.crt"), "garbage");
    let ran = p.doze("uninstall --yes");
    assert_eq!(ran.code, 0, "{}", ran.out);
    let now = String::from_utf8_lossy(&store()).into_owned();
    assert!(!now.contains(old.trim()), "{}", ran.out);
    assert_eq!(now, String::from_utf8_lossy(&before));
    assert_eq!(of_doze(), Vec::<String>::new());
    std::fs::rename(&kept, &exe).unwrap();
}

/// Finding 5: the record of Docker's default is the person's file, so any program of theirs may write it. Nothing of it runs as
/// root, neither in `doze uninstall` nor in `default --undo`.
#[test]
fn nothing_of_a_forged_record_runs_as_root() {
    let Some(p) = person() else { return };
    let exe = p.home.join(".local/bin/doze");
    let kept = p.home.join("doze-kept");
    let run = |n: u32| {
        format!("$(touch /var/tmp/ran-{n})`touch /var/tmp/ran-{n}`'\"; touch /var/tmp/ran-{n}; #")
    };
    let clean = || sh("rm -f /var/tmp/ran-* /var/run/docker.sock").code;
    // Both paths forged; the link as the record says; and only what was there before, with the rest true.
    let forged = [
        (run(1), Some(run(2)), run(3), OURS.to_owned()),
        (run(1), None, run(3), run(3)),
        (SOCKET.to_owned(), None, run(3), run(3)),
        (
            SOCKET.to_owned(),
            Some(run(2)),
            OURS.to_owned(),
            OURS.to_owned(),
        ),
    ];
    for (n, (socket, was, ours, link)) in forged.into_iter().enumerate() {
        for args in ["containers default --undo --yes", "uninstall --yes"] {
            println!("== forged {n}: {args}");
            clean();
            std::fs::copy(&exe, &kept).unwrap();
            std::os::unix::fs::symlink(&link, SOCKET).unwrap();
            let record = serde_json::json!({"socket": socket, "was": was, "ours": ours});
            p.file(".doze/containers/default-socket.json", &record.to_string());
            let ran = p.doze(args);
            let ls = sh("ls /var/tmp/ran-* 2>/dev/null");
            assert_eq!(ls.out, "", "forged {n}, {args}: {}", ran.out);
            // Only a record that is true gives anything back, and then the very text.
            let to = std::fs::read_link(SOCKET).unwrap();
            let want = if n == 3 {
                was.clone().unwrap()
            } else {
                link.clone()
            };
            assert_eq!(to, PathBuf::from(want), "forged {n}, {args}: {}", ran.out);
            std::fs::rename(&kept, &exe).unwrap();
        }
    }
    clean();
}
