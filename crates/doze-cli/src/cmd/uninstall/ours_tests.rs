//! A folder is a doze home for what doze wrote in it, and for nothing else.
#![allow(clippy::unwrap_used)]

use super::*;

struct Home(std::path::PathBuf);

impl Home {
    fn new(tag: &str) -> Home {
        let at = std::env::temp_dir().join(format!("dz-ours-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(&at).unwrap();
        Home(at)
    }
    fn file(&self, at: &str, text: &str) {
        let at = self.0.join(at);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const RECORD: &str = r#"{"schema": 1, "config": "/w/shop/doze.hcl"}"#;
const REGISTRY_OF_DOZE: &str = r#"{"_format": {"ip": "", "format": 2}}"#;

#[test]
fn each_mark_of_doze_is_read_and_a_name_is_none() {
    let rows = [
        ("projects/shop-1/project.json", RECORD, true),
        ("names.json", REGISTRY_OF_DOZE, true),
        ("containers/engine/state.json", r#"{"in_use": "x"}"#, true),
        ("projects/shop-1/project.json", "{}", false),
        ("names.json", r#"{"anna": "a friend"}"#, false),
        ("names.json", "", false),
        ("containers/engine/state.json", "{}", false),
        (
            "modules/doze/kafka/0.2.1-aarch64-apple-darwin/bin/x",
            "",
            false,
        ),
        ("desk/prefs.json", "", false),
    ];
    for (i, (at, text, ours)) in rows.into_iter().enumerate() {
        let h = Home::new(&format!("mark-{i}"));
        assert_eq!(doubt(&h.0, false), None, "an empty folder is nobody's");
        h.file(at, text);
        assert_eq!(doubt(&h.0, false).is_none(), ours, "{at} {text}");
        // A project's folder without doze's record is no project of doze's, whenever it is seen.
        let fits = ours || !at.starts_with("projects");
        assert_eq!(
            doubt(&h.0, true).is_none(),
            fits,
            "{at} {text}: seen before"
        );
    }
    let h = Home::new("authority");
    doze_names::ca::Ca::load_or_create(&h.0.join("ca")).unwrap();
    assert_eq!(doubt(&h.0, false), None);
}

/// One thing of somebody else's keeps all of a home that doze did make.
#[test]
fn what_doze_does_not_put_there_keeps_the_whole_home() {
    for theirs in [
        "letters/l",
        "bin/tool",
        "cache/x",
        "reports/2026.pdf",
        "downloads/a",
        "registry/r",
        "modules/m",
        "shared/s",
        "held/h",
        "locks/l",
        "projects/novel/draft",
        "projects/novel/run/draft.txt",
        "modules/vpc/main.tf",
        "containers/web/Dockerfile",
        "containers/logs/mine.txt",
        "registry/people.json",
        "desk/plan.txt",
        "letter.txt.tmp",
        "names-users/people.txt",
        "ca/key",
    ] {
        let h = Home::new("theirs");
        for (at, text) in [
            ("projects/shop-1/project.json", RECORD),
            ("projects/new-1/run/doze.daemon.lock", ""),
            ("projects/old-1/run/doze.pid", ""),
            ("names.json", REGISTRY_OF_DOZE),
            ("names.json.tmp", ""),
            ("names.ports.json.tmp", ""),
            ("netd.tmp", ""),
            ("update.json.tmp4711", ""),
            ("bin/doze", ""),
            ("cache/9780ab30701678e6", ""),
            ("containers/default-socket.json", ""),
            ("containers/engine/state.json", ""),
            ("containers/engine/0.1.11-7691fba26caf/doze-containerd", ""),
            ("containers/logs/engine.log", ""),
            ("containers/run/daemon.lock", ""),
            ("containers/data/FORMAT", ""),
            ("names-users/doze-kafka", "/usr/bin/doze-kafka"),
            ("reports/doze-bug-1.md", ""),
            ("downloads/9780ab30701678e6.lock", ""),
            ("registry/doze/kafka/index.yaml", ""),
            ("registry/doze/kafka/meta.tmp4711", ""),
            ("modules/doze/kafka/0.2.1-aarch64-apple-darwin.lock", ""),
            (
                "modules/doze/kafka/0.2.1-aarch64-apple-darwin/bin/doze-kafka",
                "",
            ),
            (
                "modules/doze/kafka/0.2.2-x86_64-unknown-linux-gnu.tmp4711/bin/x",
                "",
            ),
            ("locks/lock-212e2ce395173265.lock", ""),
            ("held/post-mail.json", ""),
            ("shared/names-off", ""),
            ("desk/prefs.json", ""),
            (".DS_Store", ""),
        ] {
            h.file(at, text);
        }
        assert_eq!(doubt(&h.0, false), None, "doze's alone");
        h.file(theirs, "mine");
        let said = doubt(&h.0, true).unwrap();
        let top = theirs.split('/').next().unwrap();
        assert_eq!(said, format!("{top} in it is not doze's"), "{theirs}");
    }
}
