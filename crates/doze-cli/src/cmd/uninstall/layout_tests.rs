//! Each file doze writes in its home, against files of a person's own in the same places.
#![allow(clippy::unwrap_used)]

use super::*;

/// A folder of its own, removed when dropped.
struct Home(PathBuf);

impl Home {
    fn new(tag: &str) -> Home {
        let at = std::env::temp_dir().join(format!("dz-layout-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(&at).unwrap();
        Home(at)
    }

    fn file(&self, at: &str, text: &str) {
        let at = self.0.join(at);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        // A folder of a Mac's or a Linux's is no whole path on Windows.
        let text = match cfg!(windows) {
            true => text.replace("/w/", "C:/w/").replace("/usr/", "C:/usr/"),
            false => text.to_owned(),
        };
        std::fs::write(&at, &text).unwrap();
        // As `doze bug` leaves one.
        if text.starts_with("# doze bug report") {
            let f = std::fs::File::options().write(true).open(&at).unwrap();
            let when = crate::cmd::bug::at(1_795_311_937).unwrap();
            f.set_modified(when).unwrap();
        }
    }

    /// Whose the file `at` is, seen by the home's entry that it is in.
    fn is_doze(&self, at: &str) -> bool {
        let top = self.0.join(at.split('/').next().unwrap());
        let of = sort(&self.0, &top);
        let at = self.0.join(at);
        let theirs = of.theirs.iter().any(|t| at.starts_with(t));
        assert_ne!(
            theirs,
            of.doze.contains(&at),
            "{} is one of the two",
            at.display()
        );
        !theirs
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const INDEX: &str = "schema: 1\nmodule: kafka\nnamespace: doze\n";
const SHA: &str = "sha256:9780ab30701678e69780ab30701678e69780ab30701678e69780ab30701678e6\n";

/// What doze writes, as it writes it.
const DOZE: [(&str, &str); 53] = [
    ("locks/backup.lock", ""),
    (
        "names.json",
        r#"{"_format": {"ip": "", "pid": 0, "format": 2}, "shop.doze": {"ip": "198.19.0.4", "pid": 12, "owner": "doze"}}"#,
    ),
    ("names.json.lock", ""),
    ("names.json.tmp", r#"{"_form"#),
    (
        "names.ports.json",
        r#"{"shop.doze": {"pid": 12, "ip": "198.19.0.4", "ports": {"80": 62681}}}"#,
    ),
    ("names.ports.json.tmp", ""),
    ("names-users/doze-kafka", "/usr/bin/doze-kafka"),
    (
        "routes.json",
        r#"{"dev.acme.com": ["/w/shop"], "old.acme.com": []}"#,
    ),
    ("routes.json.lock", ""),
    ("routes.tmp.4711.1795311937000", "{"),
    ("domains.json", "{}"),
    ("loopback.json", "{}"),
    (
        "aws-ingress.json",
        r#"{"aws.shop.doze": {"target": "127.0.0.10:4566", "pid": 53374}}"#,
    ),
    ("netd.pid", "84724"),
    ("netd.resolver", "84724 1798221532 127.0.0.1:5323\n"),
    ("netd.tmp", "847"),
    (
        "fixed.json",
        r#"[{"when": 1, "what": "a", "how": "b", "evidence": "c"}]"#,
    ),
    ("homes", "/w/other-home\n\n"),
    (
        "update.json",
        r#"{"checked_at": 1, "attempted_at": 1, "latest": null, "shown_at": 0}"#,
    ),
    ("update.json.tmp4711", "{"),
    ("settings.json", r#"{"after_restart": false}"#),
    (
        "after-restart.json",
        r#"{"boot": "1798221532", "program": "/a/doze", "version": "0.4.0"}"#,
    ),
    ("bin/doze", "\u{7f}ELF program"),
    ("bin/dzc", ""),
    ("reports/doze-bug-1795311937.md", "# doze bug report\n"),
    ("locks/lock-212e2ce395173265.lock", ""),
    ("locks/registry-seen.lock", ""),
    (
        "registry-seen",
        "# The newest index\n20261226143005 doze/kafka registry.doze-dev.com\n",
    ),
    ("registry-seen.tmp4711", "2026"),
    ("downloads/9780ab30701678e6.lock", ""),
    ("downloads/9780ab30701678e6/root/bin/mailpit", "a program"),
    ("downloads/9780ab30701678e6/.doze-archive-sha", SHA),
    ("cache/9780ab30701678e6/tool", "a program"),
    ("cache/9780ab30701678e6/.doze-archive-sha", SHA),
    ("registry/doze/kafka/index.yaml", INDEX),
    ("registry/doze/kafka/meta.tmp4711", "sche"),
    (
        "modules/doze/kafka/0.2.1-aarch64-apple-darwin/bin/doze-kafka",
        "x",
    ),
    (
        "modules/doze/kafka/0.2.1-aarch64-apple-darwin/.doze-archive-sha",
        SHA,
    ),
    (
        "modules/doze/kafka/0.2.1-aarch64-apple-darwin/.doze-module-protocol",
        "2",
    ),
    ("modules/doze/kafka/0.2.1-aarch64-apple-darwin.lock", ""),
    (
        "modules/doze/kafka/0.2.2-x86_64-unknown-linux-gnu.tmp4711/bin/kafka-plugin",
        "x",
    ),
    ("held/post-mail.json", r#"{"project": "/w/shop"}"#),
    (
        "resets/shop-db.json",
        r#"{"project": "/w/shop", "block": "db", "folders": [], "containers": [], "volumes": [], "stacks": [], "empty": true}"#,
    ),
    ("shared/names-off", ""),
    ("desk/prefs.json", r#"{"theme": "dark"}"#),
    ("desk/app.log", "a line"),
    (
        "containers/default-socket.json",
        r#"{"socket": "/var/run/docker.sock", "was": null, "ours": "/h/run/docker.sock"}"#,
    ),
    ("containers/run/vm-size.json", "{}"),
    ("containers/run/daemon.lock", ""),
    ("desk/app.lock", ""),
    (".DS_Store", "\u{0}Bud1"),
    ("reports/.DS_Store", "\u{0}Bud1"),
    ("ca/.lock", ""),
];

/// A person's own, in the same places and with names like doze's.
const THEIRS: [&str; 63] = [
    "registry-seen",
    "locks/backup.lock",
    "letters/l",
    "letter.txt.tmp",
    "routes.json",
    "domains.json",
    "loopback.json",
    "aws-ingress.json",
    "names.json",
    "names.json.lock",
    "names.ports.json",
    "fixed.json",
    "update.json",
    "netd.pid",
    "netd.resolver",
    "homes",
    "bin/tool",
    "bin/backup.sh",
    "bin/doze",
    "bin/doze-notes.sh",
    "bin/deep/doze",
    "cache/x",
    "cache/thesis.pdf",
    "cache/9780ab30701678e6",
    "reports/2026.pdf",
    "reports/doze-bug-2/thesis.pdf",
    "reports/doze-bug-2.md",
    "reports/doze-bug-18446744073709551615.md",
    "backups/letter.txt",
    "backups/shop/photos.tar",
    "backups/shop/film.tar.part",
    "backups/shop/restoring.lock",
    "backups/shop/old/letter.txt",
    "restores/people.json",
    "restores/2026-01-01-000000-7.json",
    "restores/letter.lock",
    "reports/doze-bug-notes.md",
    "downloads/a",
    "downloads/9780ab30701678e7/film.mp4",
    "registry/r",
    "registry/people.json",
    "registry/doze/kafka/people.yaml",
    "registry/doze/kafka/index.yaml",
    "modules/m",
    "modules/vpc/main.tf",
    "modules/aws/vpc/main.tf",
    "modules/doze/kafka/0.2.1-aarch64-apple-darwin/notes.txt",
    "modules/doze/kafka/0.2.1-aarch64-apple-darwin/bin/notes",
    "shared/s",
    "shared/names-off",
    "held/h",
    "held/people.json",
    "resets/passwords.json",
    "locks/l",
    "locks/lock-photos/a.jpg",
    "locks/lock-212e2ce395173265.lock",
    "desk/plan.txt",
    "containers/web/Dockerfile",
    "containers/logs/mine.txt",
    "containers/run/people.json",
    "containers/engine/notes.txt",
    "ca/my-company.key",
    "ca/previous/letter.txt",
];

#[test]
fn every_file_doze_writes_is_told_to_be_dozes() {
    let h = Home::new("doze");
    for (at, text) in DOZE {
        h.file(at, text);
    }
    for (at, _) in DOZE {
        assert!(h.is_doze(at), "{at}");
    }
}

/// Each by itself, beside all that doze wrote and in place of it.
#[test]
fn a_file_of_the_persons_own_is_never_dozes() {
    for theirs in THEIRS {
        for beside in [true, false] {
            let h = Home::new("theirs");
            for (at, text) in DOZE.iter().filter(|_| beside) {
                h.file(at, text);
            }
            // A folder of theirs where doze has a file, and the other way round, are not two things at once.
            let clash = DOZE
                .iter()
                .any(|(at, _)| at.starts_with(&format!("{theirs}/")));
            if beside && clash {
                continue;
            }
            h.file(theirs, "mine: 12 Oak Street");
            assert!(!h.is_doze(theirs), "{theirs}");
            let top = h.0.join(theirs.split('/').next().unwrap());
            let went = remove(&h.0, &top);
            assert!(went.left.is_empty(), "{theirs}: {went:?}");
            let text = std::fs::read_to_string(h.0.join(theirs));
            assert_eq!(
                text.ok().as_deref(),
                Some("mine: 12 Oak Street"),
                "{theirs}"
            );
            // What is doze's beside it went.
            let left = sort(&h.0, &top);
            assert!(left.doze.is_empty(), "{theirs}: {left:?}");
        }
    }
}

/// A record of the person's own by the name of one of doze's, which reads as one but for what is in it.
#[test]
fn a_record_that_reads_but_is_not_dozes_is_theirs() {
    for name in RECORDS {
        let h = Home::new("records");
        h.file(name, r#"{"anna": {"street": "12 Oak Street"}}"#);
        assert!(!h.is_doze(name), "{name}");
    }
}

/// Doze notes the checksum of what it unpacked last of all: what comes after is not of it.
#[cfg(unix)] // WHY: Windows does not say when a file was moved
#[test]
fn a_file_that_came_into_a_download_later_is_not_dozes() {
    let h = Home::new("later");
    let letter = h.0.join("letter.txt");
    h.file("letter.txt", "mine");
    for (at, text) in DOZE.iter().filter(|(at, _)| at.starts_with("downloads")) {
        h.file(at, text);
    }
    std::thread::sleep(std::time::Duration::from_millis(20));
    // Moved, so it is older than all of doze's by the day it was written.
    let at = "downloads/9780ab30701678e6/root/letter.txt";
    std::fs::rename(letter, h.0.join(at)).unwrap();
    assert!(!h.is_doze(at));
    assert!(h.is_doze("downloads/9780ab30701678e6/root/bin/mailpit"));
}

/// A file that goes changes the ones it is a hard link of. They were doze's before the first went, so they are after it.
#[cfg(unix)]
#[test]
fn hard_links_in_a_download_all_go() {
    let h = Home::new("hard");
    for (at, text) in DOZE.iter().filter(|(at, _)| at.starts_with("downloads")) {
        h.file(at, text);
    }
    let dir = h.0.join("downloads/9780ab30701678e6");
    let root = dir.join("root/bin");
    for name in ["a", "z"] {
        std::fs::hard_link(root.join("mailpit"), root.join(name)).unwrap();
    }
    let mark = dir.join(doze_fetch::archive::SHA_FILE);
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&mark, SHA).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    let went = remove(&h.0, &h.0.join("downloads"));
    assert!(went.theirs.is_empty(), "{went:?}");
    assert!(!h.0.join("downloads").exists());
}

/// Of a download with something of a person's in it the hard links go too, but not one that somebody wrote to meanwhile.
#[cfg(unix)]
#[test]
fn a_hard_link_that_is_written_to_meanwhile_stays() {
    for written in [false, true] {
        let h = Home::new("meanwhile");
        let key = "downloads/9780ab30701678e6";
        h.file(&format!("{key}/a"), "a program");
        for name in ["b", "z"] {
            std::fs::hard_link(h.0.join(key).join("a"), h.0.join(key).join(name)).unwrap();
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        h.file(&format!("{key}/.doze-archive-sha"), SHA);
        std::thread::sleep(std::time::Duration::from_millis(20));
        h.file(&format!("{key}/letter.txt"), "mine");
        let before = before(&h.0, &h.0.join("downloads"));
        if written {
            h.file(&format!("{key}/a"), "a program, and what I wrote in it");
        }
        std::fs::remove_file(h.0.join(key).join("z")).unwrap();
        for name in ["a", "b"] {
            let at = h.0.join(key).join(name);
            assert_eq!(whose(&h.0, &at), Whose::Theirs, "it changed");
            assert_eq!(as_before(&before, &at), !written, "{name}");
        }
        let went = doze_os::fs::remove(&h.0.join("downloads"), &judge(&h.0, &before));
        assert_eq!(h.0.join(key).join("a").exists(), written, "{went:?}");
        assert!(h.0.join(key).join("letter.txt").is_file());
    }
}

/// A run that was killed among them is finished by the next, though each that is left has changed since.
#[cfg(unix)]
#[test]
fn a_download_that_was_going_is_finished() {
    let h = Home::new("going");
    let key = h.0.join("downloads/9780ab30701678e6");
    h.file("downloads/9780ab30701678e6/a", "a program");
    for name in ["b", "z"] {
        std::fs::hard_link(key.join("a"), key.join(name)).unwrap();
    }
    std::thread::sleep(std::time::Duration::from_millis(20));
    h.file("downloads/9780ab30701678e6/.doze-archive-sha", SHA);
    std::thread::sleep(std::time::Duration::from_millis(20));
    renamed(&h.0, &h.0.join("downloads"));
    // Killed after the first.
    let going = h.0.join("downloads/.going-9780ab30701678e6");
    std::fs::remove_file(going.join("z")).unwrap();
    assert!(sort(&h.0, &h.0.join("downloads")).theirs.is_empty());
    assert!(remove(&h.0, &h.0.join("downloads")).theirs.is_empty());
    assert!(!h.0.join("downloads").exists());
    // Only a name that doze gives says so.
    h.file("downloads/.going-to-spain/plan.txt", "mine");
    assert!(!h.is_doze("downloads/.going-to-spain/plan.txt"));
}

/// Where somebody's backups are is said by a link of theirs alone.
#[cfg(unix)]
#[test]
fn a_link_to_backups_is_not_dozes() {
    let (h, other) = (Home::new("shelf"), Home::new("shelf-to"));
    other.file("shop/letter", "mine");
    std::fs::create_dir_all(h.0.join("backups")).unwrap();
    std::os::unix::fs::symlink(&other.0, h.0.join("backups/shop")).unwrap();
    assert!(!h.is_doze("backups/shop"));
    std::fs::remove_dir_all(h.0.join("backups")).unwrap();
    std::os::unix::fs::symlink(&other.0, h.0.join("backups")).unwrap();
    assert!(!h.is_doze("backups"));
}

/// A link in the home goes as a link: what it leads to is not looked through.
#[cfg(unix)]
#[test]
fn a_folder_that_is_a_link_goes_as_one() {
    let (h, other) = (Home::new("link"), Home::new("link-to"));
    other.file("precious", "mine");
    for top in ["modules", "ca"] {
        std::os::unix::fs::symlink(&other.0, h.0.join(top)).unwrap();
        assert!(remove(&h.0, &h.0.join(top)).theirs.is_empty());
        assert!(std::fs::symlink_metadata(h.0.join(top)).is_err(), "{top}");
    }
    assert!(other.0.join("precious").is_file());
}
