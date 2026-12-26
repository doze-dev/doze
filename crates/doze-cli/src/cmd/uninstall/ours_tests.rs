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
        ("modules/kafka/doze-kafka", "", false),
        ("desk/notes.txt", "", false),
    ];
    for (i, (at, text, ours)) in rows.into_iter().enumerate() {
        let h = Home::new(&format!("mark-{i}"));
        assert_eq!(doubt(&h.0, false), None, "an empty folder is nobody's");
        h.file(at, text);
        assert_eq!(doubt(&h.0, false).is_none(), ours, "{at} {text}");
        assert_eq!(doubt(&h.0, true), None, "{at} {text}: seen before");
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
        "ca/key",
    ] {
        let h = Home::new("theirs");
        for (at, text) in [
            ("projects/shop-1/project.json", RECORD),
            ("projects/new-1/run/doze.log", ""),
            ("names.json", REGISTRY_OF_DOZE),
            ("reports/doze-bug-1.md", ""),
            ("downloads/9780ab30701678e6.lock", ""),
            ("registry/doze/kafka/index.yaml", ""),
            ("modules/doze/kafka/x", ""),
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
